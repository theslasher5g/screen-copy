#!/usr/bin/env node
// Downloads the pinned scrcpy release (which ships adb) for the current
// platform, verifies it against src-tauri/binaries.lock.json and extracts it to
// src-tauri/resources/binaries/<platform>/.
//
// Trust chain:
//   1. The archive SHA-256 in the lock file is copied from the official scrcpy
//      documentation (doc/windows.md, doc/linux.md) of the pinned tag.
//   2. Every extracted file is hashed. If the lock file lists per-file hashes,
//      they must match exactly (no missing, no extra executables).
//   3. A manifest with the per-file hashes is written next to the binaries;
//      the Rust build embeds it, and the app re-verifies the files at startup.
//
// Usage:
//   node scripts/fetch-binaries.mjs                 # current platform
//   node scripts/fetch-binaries.mjs --platform linux-x86_64
//   node scripts/fetch-binaries.mjs --update-lock   # record per-file hashes
//                                                   # (only after the archive hash matched)
//
// No shell is used: child processes get argument arrays.

import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { mkdir, readdir, readFile, rm, stat, writeFile, rename } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const lockPath = path.join(root, 'src-tauri', 'binaries.lock.json');
const cacheDir = path.join(root, '.cache', 'binaries');
const outRoot = path.join(root, 'src-tauri', 'resources', 'binaries');

function fail(message) {
  console.error(`fetch-binaries: ${message}`);
  process.exit(1);
}

function currentPlatform() {
  if (process.arch !== 'x64') fail(`unsupported architecture ${process.arch} (only x86_64)`);
  if (process.platform === 'win32') return 'windows-x86_64';
  if (process.platform === 'linux') return 'linux-x86_64';
  return fail(`unsupported platform ${process.platform}`);
}

function parseArgs(argv) {
  const args = { platform: currentPlatform(), updateLock: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--update-lock') args.updateLock = true;
    else if (a === '--platform') args.platform = argv[++i];
    else fail(`unknown argument ${a}`);
  }
  return args;
}

function sha256(buffer) {
  return createHash('sha256').update(buffer).digest('hex');
}

async function download(url, dest) {
  if (!url.startsWith('https://github.com/Genymobile/scrcpy/releases/download/')) {
    fail('refusing to download from a non-allowlisted URL');
  }
  console.log(`downloading ${url}`);
  const res = await fetch(url, { redirect: 'follow' });
  if (!res.ok) fail(`download failed: HTTP ${res.status}`);
  const buf = Buffer.from(await res.arrayBuffer());
  await mkdir(path.dirname(dest), { recursive: true });
  await writeFile(`${dest}.part`, buf);
  await rename(`${dest}.part`, dest);
  return buf;
}

function run(cmd, args) {
  const r = spawnSync(cmd, args, { encoding: 'utf8', shell: false });
  if (r.error) fail(`${cmd} failed: ${r.error.message}`);
  if (r.status !== 0) fail(`${cmd} exited with ${r.status}: ${r.stderr}`);
  return r.stdout;
}

function assertSafeEntries(listing, rootDir) {
  for (const raw of listing.split(/\r?\n/)) {
    const entry = raw.trim();
    if (!entry) continue;
    const norm = path.posix.normalize(entry.replaceAll('\\', '/'));
    if (path.posix.isAbsolute(norm) || /^[a-zA-Z]:/.test(norm) || norm.split('/').includes('..')) {
      fail(`unsafe archive entry: ${entry}`);
    }
    if (norm !== rootDir && !norm.startsWith(`${rootDir}/`)) {
      fail(`archive entry outside of expected root dir: ${entry}`);
    }
  }
}

async function walk(dir, base = dir) {
  const out = [];
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isSymbolicLink()) fail(`symlink in archive: ${entry.name}`);
    if (entry.isDirectory()) out.push(...(await walk(full, base)));
    else out.push(path.relative(base, full).split(path.sep).join('/'));
  }
  return out.sort();
}

async function main() {
  const args = parseArgs(process.argv.slice(2));
  const lock = JSON.parse(await readFile(lockPath, 'utf8'));
  if (lock.schemaVersion !== 1) fail('unsupported lock schema');
  const artifact = lock.scrcpy.artifacts[args.platform];
  if (!artifact) fail(`no artifact for ${args.platform}`);

  const archiveName = artifact.url.split('/').pop();
  const archivePath = path.join(cacheDir, archiveName);
  const buf = existsSync(archivePath)
    ? await readFile(archivePath)
    : await download(artifact.url, archivePath);

  const actual = sha256(buf);
  if (actual !== artifact.sha256) {
    await rm(archivePath, { force: true });
    fail(`archive hash mismatch: expected ${artifact.sha256}, got ${actual}`);
  }
  console.log(`archive hash ok (${actual})`);

  // bsdtar (Windows 10+ ships it as tar.exe) handles .zip; on Linux, use
  // bsdtar explicitly for the Windows archive (cross-platform lock updates).
  const tar = archiveName.endsWith('.zip') && process.platform !== 'win32' ? 'bsdtar' : 'tar';
  assertSafeEntries(run(tar, ['-tf', archivePath]), artifact.rootDir);

  const staging = path.join(cacheDir, `extract-${args.platform}`);
  await rm(staging, { recursive: true, force: true });
  await mkdir(staging, { recursive: true });
  run(tar, ['-xf', archivePath, '-C', staging]);

  const extracted = path.join(staging, artifact.rootDir);
  const files = {};
  for (const rel of await walk(extracted)) {
    files[rel] = sha256(await readFile(path.join(extracted, rel)));
  }

  const locked = artifact.files ?? {};
  if (Object.keys(locked).length > 0) {
    const want = Object.keys(locked).sort().join('\n');
    const got = Object.keys(files).sort().join('\n');
    if (want !== got) fail('file list differs from lock file');
    for (const [rel, hash] of Object.entries(files)) {
      if (locked[rel] !== hash) fail(`file hash mismatch for ${rel}`);
    }
    console.log('per-file hashes ok');
  } else if (args.updateLock) {
    artifact.files = files;
    await writeFile(lockPath, `${JSON.stringify(lock, null, 2)}\n`);
    console.log('recorded per-file hashes in binaries.lock.json, review and commit them');
  } else {
    console.warn('warning: lock file has no per-file hashes yet; run with --update-lock');
  }

  const outDir = path.join(outRoot, args.platform);
  await rm(outDir, { recursive: true, force: true });
  await mkdir(path.dirname(outDir), { recursive: true });
  await rename(extracted, outDir);
  if (args.platform.startsWith('linux-')) {
    for (const exe of ['scrcpy', 'adb']) {
      const p = path.join(outDir, exe);
      if (existsSync(p) && ((await stat(p)).mode & 0o111) === 0) fail(`${exe} is not executable`);
    }
  }

  const manifest = {
    schemaVersion: 1,
    scrcpyVersion: lock.scrcpy.version,
    platform: args.platform,
    files,
  };
  await writeFile(
    path.join(outRoot, `${args.platform}.manifest.json`),
    `${JSON.stringify(manifest, null, 2)}\n`,
  );
  await rm(staging, { recursive: true, force: true });
  console.log(`extracted to ${path.relative(root, outDir)}`);
}

await main();
