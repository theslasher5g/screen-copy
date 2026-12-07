import type {
  AppError,
  BinaryError,
  ConnState,
  DeviceState,
  DiagCheck,
  DiagSeverity,
  Finding,
  MirrorEnd,
  Os,
} from '../api/backend';
import type { MessageKey } from '../i18n';

type T = (key: MessageKey, params?: Record<string, string | number>) => string;

/** Translated message (with next step) for an error code from the backend. */
export function errorMessage(t: T, err: AppError): string {
  switch (err.code) {
    case 'binaries_unavailable':
      return t('error.binaries_unavailable');
    case 'adb_not_startable':
      return t('error.adb_not_startable');
    case 'adb_timeout':
      return t('error.adb_timeout');
    case 'adb_failed':
      // `detail` is already scrubbed of IPs/serials/codes by the backend.
      return t('error.adb_failed', { detail: err.detail || '-' });
    case 'unknown_device':
      return t('error.unknown_device');
    case 'invalid_input':
      return fieldMessage(t, err.field);
    case 'device_not_ready':
      return t('error.device_not_ready');
    case 'mirror_already_running':
      return t('error.mirror_already_running');
    case 'mirror_not_running':
      return t('error.mirror_not_running');
    case 'scrcpy_not_startable':
      return t('error.scrcpy_not_startable');
    case 'pairing_failed':
      return t(`error.pairing_failed.${err.kind}`);
    case 'connect_failed':
      return t(`error.connect_failed.${err.kind}`);
    case 'not_wireless':
      return t('error.not_wireless');
    case 'settings_not_saved':
      return t('error.settings_not_saved');
    case 'path_binary_changed':
      return t('error.path_binary_changed');
    case 'path_binary_too_old':
      return t('error.path_binary_too_old', {
        program: err.program,
        found: err.found,
        required: err.required,
      });
    case 'nothing_to_confirm':
      return t('error.nothing_to_confirm');
    case 'internal':
      return t('error.internal');
  }
}

export function binaryErrorMessage(t: T, err: BinaryError): string {
  switch (err.kind) {
    case 'not_found':
      return t('binaries.not_found');
    case 'no_lock':
      return t('binaries.no_lock');
    case 'missing':
      return t('binaries.missing', { file: err.file });
    case 'hash_mismatch':
      return t('binaries.hash_mismatch', { file: err.file });
    case 'path_escape':
      return t('binaries.hash_mismatch', { file: err.file });
    case 'io':
      return t('binaries.io', { file: err.file });
    case 'path_too_old':
      return t('error.path_binary_too_old', {
        program: err.program,
        found: err.found,
        required: err.required,
      });
  }
}

export function stateLabel(t: T, state: DeviceState): string {
  return t(`device.state.${state}`);
}

/** Concrete next step for a device state, or null if none is needed. */
export function stateHint(t: T, state: DeviceState, os: Os): string | null {
  switch (state) {
    case 'connected':
      return null;
    case 'no_permissions':
      return os === 'windows'
        ? t('device.hint.no_permissions_windows')
        : t('device.hint.no_permissions_linux');
    default:
      return t(`device.hint.${state}`);
  }
}

/** Message for how a mirroring session ended, with a next step on failure. */
export function mirrorEndMessage(t: T, end: MirrorEnd): string {
  switch (end.reason) {
    case 'stopped':
      return t('mirror.end.stopped');
    case 'window_closed':
      return t('mirror.end.window_closed');
    case 'device_disconnected':
      return t('mirror.end.device_disconnected');
    case 'failed':
      return `${t(`mirror.fail.${end.kind}`)}${end.detail ? ` (${end.detail})` : ''}`;
  }
}

export function connStateLabel(t: T, s: ConnState): string {
  switch (s.state) {
    case 'reconnecting':
      return t('conn.reconnecting', { attempt: s.attempt, max: 5 });
    case 'error':
      return t(`conn.error.${s.reason}`);
    default:
      return t(`conn.${s.state}`);
  }
}

function fieldMessage(t: T, field: string): string {
  switch (field) {
    case 'ip':
      return t('error.field.ip');
    case 'port':
      return t('error.field.port');
    case 'pairingCode':
      return t('error.field.pairing_code');
    case 'hotkey':
      return t('error.field.hotkey');
    case 'sessionLimitMinutes':
      return t('error.field.session_limit');
    case 'idleMinutes':
      return t('error.field.idle');
    case 'profileName':
      return t('error.field.profile_name');
    case 'profiles':
      return t('error.field.profiles');
    default:
      return t('error.invalid_input');
  }
}

/** Translated text (with next step) for a diagnostics finding. */
export function findingMessage(t: T, f: Finding): string {
  return t(`diag.${f.code}`, {
    version: f.version ?? '',
    found: f.found ?? '',
    required: f.required ?? '',
    count: f.count ?? 0,
  });
}

/** Findings whose fix is explained on the "Handy einrichten" page. */
export function findingNeedsHelp(f: Finding): boolean {
  switch (f.code) {
    case 'no_device':
    case 'no_device_windows_driver':
    case 'device_unauthorized':
    case 'device_offline':
    case 'device_no_permissions':
    case 'udev_missing':
    case 'udev_not_detected':
      return true;
    default:
      return false;
  }
}

export function worstSeverity(checks: DiagCheck[]): DiagSeverity {
  if (checks.some((c) => c.severity === 'fail')) return 'fail';
  if (checks.some((c) => c.severity === 'warn')) return 'warn';
  return 'ok';
}
