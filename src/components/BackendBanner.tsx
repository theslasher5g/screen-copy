import type { BackendStatus } from '../api/backend';
import { binaryErrorMessage } from '../app/messages';
import { useI18n } from '../i18n';

export function BackendBanner({ status }: { status: BackendStatus }) {
  const { t } = useI18n();
  switch (status.state) {
    case 'initializing':
      return (
        <p className="notice" role="status">
          {t('binaries.checking')}
        </p>
      );
    case 'unavailable':
      return (
        <p className="notice notice-danger" role="alert">
          {binaryErrorMessage(t, status.error)}
        </p>
      );
    case 'ready': {
      const pt = status.adbVersion?.platformTools;
      return (
        <p className="muted small" role="status">
          {t('binaries.ready', { scrcpy: status.scrcpyVersion, adb: pt ? pt.join('.') : '?' })}
        </p>
      );
    }
  }
}
