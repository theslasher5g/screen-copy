import { describe, expect, it } from 'vitest';
import { translate, type MessageKey } from '../i18n';
import { errorMessage, stateHint, binaryErrorMessage } from './messages';
import type { AppError, BinaryError, DeviceState } from '../api/backend';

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
    ];
    for (const e of errors) expect(binaryErrorMessage(t, e)).not.toContain('{');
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
});
