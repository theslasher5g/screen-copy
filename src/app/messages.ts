import type { AppError, BinaryError, DeviceState, Os } from '../api/backend';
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
      return t('error.invalid_input');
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
