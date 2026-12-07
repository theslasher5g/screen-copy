import { describe, expect, it } from 'vitest';
import { translate, type MessageKey } from '../i18n';
import {
  binaryErrorMessage,
  connStateLabel,
  errorMessage,
  findingMessage,
  findingNeedsHelp,
  mirrorEndMessage,
  stateHint,
  worstSeverity,
} from './messages';
import type { AppError, BinaryError, ConnState, DeviceState, FailureKind } from '../api/backend';

const t = (key: MessageKey, params?: Record<string, string | number>) =>
  translate('de', key, params);

describe('messages', () => {
  it('has a message for every error code', () => {
    const errors: AppError[] = [
      { code: 'binaries_unavailable', reason: 'x' },
      { code: 'adb_not_startable' },
      { code: 'adb_timeout' },
      { code: 'adb_failed', detail: 'boom' },
      { code: 'unknown_device' },
      { code: 'invalid_input', field: 'ip' },
      { code: 'device_not_ready' },
      { code: 'mirror_already_running' },
      { code: 'mirror_not_running' },
      { code: 'scrcpy_not_startable' },
      { code: 'pairing_failed', kind: 'wrong_code' },
      { code: 'pairing_failed', kind: 'unreachable' },
      { code: 'pairing_failed', kind: 'unknown' },
      { code: 'connect_failed', kind: 'refused' },
      { code: 'connect_failed', kind: 'unreachable' },
      { code: 'connect_failed', kind: 'not_paired' },
      { code: 'connect_failed', kind: 'unknown' },
      { code: 'not_wireless' },
      { code: 'invalid_input', field: 'port' },
      { code: 'invalid_input', field: 'pairingCode' },
      { code: 'invalid_input', field: 'profileName' },
      { code: 'invalid_input', field: 'profiles' },
      { code: 'invalid_input', field: 'hotkey' },
      { code: 'invalid_input', field: 'sessionLimitMinutes' },
      { code: 'invalid_input', field: 'idleMinutes' },
      { code: 'settings_not_saved' },
      { code: 'path_binary_changed' },
      { code: 'path_binary_too_old', program: 'adb', found: '30.0.0', required: '31.0.0' },
      { code: 'nothing_to_confirm' },
      { code: 'internal' },
    ];
    for (const e of errors) {
      const msg = errorMessage(t, e);
      expect(msg.length).toBeGreaterThan(5);
      expect(msg).not.toContain('{');
    }
  });

  it('has a binary error message for every kind', () => {
    const errors: BinaryError[] = [
      { kind: 'not_found' },
      { kind: 'no_lock' },
      { kind: 'missing', file: 'adb' },
      { kind: 'hash_mismatch', file: 'adb' },
      { kind: 'path_escape', file: 'adb' },
      { kind: 'io', file: 'adb' },
      { kind: 'path_too_old', program: 'scrcpy', found: '1.25.0', required: '2.4.0' },
    ];
    for (const e of errors) expect(binaryErrorMessage(t, e)).not.toContain('{');
  });

  it('names program and versions for outdated PATH binaries', () => {
    const msg = errorMessage(t, {
      code: 'path_binary_too_old',
      program: 'scrcpy',
      found: '1.25.0',
      required: '2.4.0',
    });
    expect(msg).toContain('scrcpy');
    expect(msg).toContain('1.25.0');
    expect(msg).toContain('2.4.0');
  });

  it('gives a next step for every non-connected state', () => {
    const states: DeviceState[] = [
      'unauthorized',
      'authorizing',
      'offline',
      'connecting',
      'no_permissions',
      'other',
    ];
    for (const s of states) expect(stateHint(t, s, 'linux')).toBeTruthy();
    expect(stateHint(t, 'connected', 'linux')).toBeNull();
  });

  it('uses platform-specific USB permission hints', () => {
    expect(stateHint(t, 'no_permissions', 'linux')).toContain('udev');
    expect(stateHint(t, 'no_permissions', 'windows')).toContain('Treiber');
  });

  it('explains every mirror end', () => {
    const kinds: FailureKind[] = [
      'unauthorized',
      'device_not_found',
      'uhid_unsupported',
      'audio_unsupported',
      'encoder_failed',
      'no_display',
      'unknown',
    ];
    for (const kind of kinds) {
      const msg = mirrorEndMessage(t, { reason: 'failed', kind, detail: '' });
      expect(msg.length).toBeGreaterThan(10);
    }
    expect(mirrorEndMessage(t, { reason: 'stopped' })).toContain('Wireless Debugging');
    expect(mirrorEndMessage(t, { reason: 'failed', kind: 'unknown', detail: 'x' })).toContain(
      '(x)',
    );
  });

  it('labels every connection state', () => {
    const states: ConnState[] = [
      { state: 'disconnected' },
      { state: 'searching' },
      { state: 'pairing' },
      { state: 'connected' },
      { state: 'mirroring' },
      { state: 'reconnecting', attempt: 2 },
      { state: 'error', reason: 'reconnect_exhausted' },
    ];
    for (const s of states) expect(connStateLabel(t, s)).not.toContain('{');
    expect(connStateLabel(t, { state: 'reconnecting', attempt: 2 })).toContain('2/5');
  });
});

describe('diagnostics messages', () => {
  it('passes version and count parameters', () => {
    const old = findingMessage(t, {
      code: 'adb_version_too_old',
      found: '28.0.1',
      required: '31.0.0',
    });
    expect(old).toContain('28.0.1');
    expect(old).toContain('31.0.0');
    expect(findingMessage(t, { code: 'device_unauthorized', count: 2 })).toContain('2');
  });

  it('offers the help page only where it explains the fix', () => {
    expect(findingNeedsHelp({ code: 'udev_missing' })).toBe(true);
    expect(findingNeedsHelp({ code: 'device_unauthorized', count: 1 })).toBe(true);
    expect(findingNeedsHelp({ code: 'keystore_unavailable' })).toBe(false);
  });

  it('picks the worst severity', () => {
    const c = (severity: 'ok' | 'warn' | 'fail') => ({
      severity,
      finding: { code: 'udev_ok' as const },
    });
    expect(worstSeverity([c('ok')])).toBe('ok');
    expect(worstSeverity([c('ok'), c('warn')])).toBe('warn');
    expect(worstSeverity([c('warn'), c('fail')])).toBe('fail');
  });
});
