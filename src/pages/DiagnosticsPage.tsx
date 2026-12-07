import { useCallback, useEffect, useState } from 'react';
import {
  isAppError,
  runDiagnostics,
  type AppError,
  type DiagCheck,
  type DiagSeverity,
} from '../api/backend';
import { errorMessage, findingMessage, findingNeedsHelp, worstSeverity } from '../app/messages';
import { useI18n } from '../i18n';

const TONE: Record<DiagSeverity, 'ok' | 'warn' | 'danger'> = {
  ok: 'ok',
  warn: 'warn',
  fail: 'danger',
};

interface Props {
  onOpenHelp: () => void;
}

export function DiagnosticsPage({ onOpenHelp }: Props) {
  const { t } = useI18n();
  const [checks, setChecks] = useState<DiagCheck[] | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  // Starts as busy: the first check runs as soon as the page opens.
  const [busy, setBusy] = useState(true);

  // Sets state only in the promise callbacks, never synchronously.
  const fetchReport = useCallback(() => {
    runDiagnostics()
      .then((r) => {
        setChecks(r.checks);
        setError(null);
      })
      .catch((e: unknown) => {
        setError(isAppError(e) ? e : { code: 'internal' });
      })
      .finally(() => {
        setBusy(false);
      });
  }, []);

  const run = () => {
    setBusy(true);
    fetchReport();
  };

  useEffect(() => {
    fetchReport();
  }, [fetchReport]);

  const worst = checks ? worstSeverity(checks) : null;

  return (
    <section aria-labelledby="diag-heading">
      <div className="page-header">
        <h2 id="diag-heading">{t('diag.title')}</h2>
        <button type="button" className="btn" onClick={run} disabled={busy}>
          {busy ? t('diag.running') : t('diag.run')}
        </button>
      </div>
      <p className="muted">{t('diag.intro')}</p>

      {error && (
        <p role="alert" className="notice notice-danger">
          {errorMessage(t, error)}
        </p>
      )}

      {worst && (
        <p
          role="status"
          className={`notice notice-${worst === 'ok' ? 'ok' : worst === 'warn' ? 'warn' : 'danger'}`}
        >
          {t(`diag.summary.${worst}`)}
        </p>
      )}

      {checks && (
        <ul className="checks" aria-label={t('diag.list_label')}>
          {checks.map((c) => (
            <li key={c.finding.code} className="check">
              <span className={`badge badge-${TONE[c.severity]}`}>
                {t(`diag.severity.${c.severity}`)}
              </span>
              <div>
                <p>{findingMessage(t, c.finding)}</p>
                {c.severity !== 'ok' && findingNeedsHelp(c.finding) && (
                  <button type="button" className="btn btn-small btn-ghost" onClick={onOpenHelp}>
                    {t('diag.help_link')}
                  </button>
                )}
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
