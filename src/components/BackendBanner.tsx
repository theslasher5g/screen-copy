import { useState } from 'react';
import {
  confirmPathBinaries,
  isAppError,
  type AppError,
  type BackendStatus,
  type PathConfirmation,
} from '../api/backend';
import { binaryErrorMessage, errorMessage } from '../app/messages';
import { useI18n } from '../i18n';

function PathConfirmPanel({ status }: { status: PathConfirmation }) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);

  const confirm = () => {
    setBusy(true);
    setError(null);
    // The exact hashes shown here are sent back; the backend only trusts
    // the files if they still match.
    confirmPathBinaries(status.adbSha256, status.scrcpySha256)
      .catch((e: unknown) => {
        setError(isAppError(e) ? e : { code: 'internal' });
      })
      .finally(() => {
        setBusy(false);
      });
  };

  return (
    <section className="notice notice-warn" aria-labelledby="pathconfirm-h">
      <h2 id="pathconfirm-h" className="notice-title">
        {t('pathconfirm.title')}
      </h2>
      <p>{t('pathconfirm.intro')}</p>
      <dl className="hashes">
        <dt>adb</dt>
        <dd>
          <code>{status.adbPath}</code>
          <br />
          <span className="muted small">SHA-256 </span>
          <code className="hash">{status.adbSha256}</code>
        </dd>
        <dt>scrcpy</dt>
        <dd>
          <code>{status.scrcpyPath}</code>
          <br />
          <span className="muted small">SHA-256 </span>
          <code className="hash">{status.scrcpySha256}</code>
        </dd>
      </dl>
      {status.changed && <p className="error-text">{t('pathconfirm.changed')}</p>}
      <p>
        <strong>{t('pathconfirm.warning')}</strong>
      </p>
      <p className="muted small">{t('pathconfirm.min')}</p>
      {error && (
        <p role="alert" className="error-text">
          {errorMessage(t, error)}
        </p>
      )}
      <button type="button" className="btn" disabled={busy} onClick={confirm}>
        {busy ? t('pathconfirm.busy') : t('pathconfirm.confirm')}
      </button>
      <p className="muted small">{t('pathconfirm.alternative')}</p>
    </section>
  );
}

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
    case 'needs_path_confirmation':
      return <PathConfirmPanel status={status} />;
    case 'ready': {
      const pt = status.adbVersion?.platformTools;
      const params = { scrcpy: status.scrcpyVersion, adb: pt ? pt.join('.') : '?' };
      return (
        <p className="muted small" role="status">
          {status.source === 'path'
            ? t('binaries.ready_path', params)
            : t('binaries.ready', params)}
        </p>
      );
    }
  }
}
