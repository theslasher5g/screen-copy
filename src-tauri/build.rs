//! Build script: besides Tauri's own codegen, embeds the expected SHA-256 hashes
//! of the pinned scrcpy/adb files for the target platform from
//! `binaries.lock.json` (checked into the repository). The running app never
//! reads expected hashes from disk, so they cannot be swapped at runtime.

use std::{env, fmt::Write as _, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=binaries.lock.json");
    if let Err(err) = embed_lock() {
        panic!("failed to embed binaries.lock.json: {err}");
    }
    tauri_build::build();
}

fn embed_lock() -> Result<(), Box<dyn std::error::Error>> {
    let target_os = env::var("CARGO_CFG_TARGET_OS")?;
    let platform = match target_os.as_str() {
        "windows" => "windows-x86_64",
        "linux" => "linux-x86_64",
        _ => "unsupported",
    };
    let lock: serde_json::Value = serde_json::from_str(&fs::read_to_string("binaries.lock.json")?)?;
    let version = lock["scrcpy"]["version"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let mut code = String::new();
    writeln!(code, "pub const SCRCPY_VERSION: &str = {version:?};")?;
    writeln!(code, "pub const PLATFORM: &str = {platform:?};")?;
    writeln!(code, "pub const EXPECTED_FILES: &[(&str, &str)] = &[")?;
    if let Some(files) = lock["scrcpy"]["artifacts"][platform]["files"].as_object() {
        for (name, hash) in files {
            let hash = hash.as_str().ok_or("hash must be a string")?;
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("invalid sha256 for {name}").into());
            }
            writeln!(code, "    ({name:?}, {hash:?}),")?;
        }
    }
    writeln!(code, "];")?;
    let out = PathBuf::from(env::var("OUT_DIR")?).join("binaries_lock.rs");
    fs::write(out, code)?;
    Ok(())
}
