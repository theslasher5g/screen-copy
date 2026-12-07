import { useState } from 'react';
import {
  disconnectDevice,
  isAppError,
  refreshDevices,
  type AppError,
  type DeviceView,
  type Os,
  type SessionView,
} from '../api/backend';
import { StatusBadge } from '../components/StatusBadge';
import { errorMessage, stateHint } from '../app/messages';
import { useI18n } from '../i18n';

interface Props {
  devices: DeviceView[];
  sessions: SessionView[];
  error: AppError | null;
  os: Os;
  ready: boolean;
  selectedId: string | null;
  onSelect: (id: string) => void;
  onNavigate: (page: 'help' | 'diagnostics') => void;
}

export function DevicesPage({
  devices,
  sessions,
  error,
  os,
  ready,
  selectedId,
  onSelect,
  onNavigate,
}: Props) {
  const { t } = useI18n();
  const [busy, setBusy] = useState(false);
  const [refreshError, setRefreshError] = useState<AppError | null>(null);
  const [info, setInfo] = useState<string | null>(null);

  const disconnect = (id: string) => {
    setRefreshError(null);
    disconnectDevice(id)
      .then(() => {
        setInfo(t('wifi.disconnected'));
      })
      .catch((e: unknown) => {
        setRefreshError(isAppError(e) ? e : { code: 'internal' });
      });
  };

  const refresh = () => {
    setBusy(true);
    setRefreshError(null);
    refreshDevices()
      .catch((e: unknown) => {
        setRefreshError(isAppError(e) ? e : { code: 'internal' });
      })
      .finally(() => {
        setBusy(false);
      });
  };

  const shownError = refreshError ?? error;

  return (
    <section aria-labelledby="devices-heading">
      <div className="page-header">
        <h2 id="devices-heading">{t('nav.devices')}</h2>
        <button type="button" className="btn" onClick={refresh} disabled={busy || !ready}>
          {busy ? t('page.devices.refreshing') : t('page.devices.refresh')}
        </button>
      </div>

      {info && (
        <p role="status" className="notice notice-ok">
          {info}
        </p>
      )}
      {shownError && (
        <p role="alert" className="notice notice-danger">
          {errorMessage(t, shownError)}
        </p>
      )}

      <p className="muted" aria-live="polite">
        {devices.length === 0
          ? t('page.devices.empty')
          : t('page.devices.count', { count: devices.length })}
      </p>

      {devices.length === 0 && (
        <section className="card" aria-labelledby="first-heading">
          <h3 id="first-heading">{t('page.devices.first.title')}</h3>
          <p>{t('page.devices.first.text')}</p>
          <button
            type="button"
            className="btn"
            onClick={() => {
              onNavigate('help');
            }}
          >
            {t('page.devices.first.help')}
          </button>
          <button
            type="button"
            className="btn btn-ghost btn-gap"
            onClick={() => {
              onNavigate('diagnostics');
            }}
          >
            {t('page.devices.first.diag')}
          </button>
        </section>
      )}

      {devices.length > 0 && (
        <table className="table">
          <thead>
            <tr>
              <th scope="col">{t('page.devices.col.device')}</th>
              <th scope="col">{t('page.devices.col.connection')}</th>
              <th scope="col">{t('page.devices.col.status')}</th>
              <th scope="col">{t('page.devices.col.serial')}</th>
              <th scope="col">{t('page.devices.col.action')}</th>
            </tr>
          </thead>
          <tbody>
            {devices.map((d) => {
              const hint = stateHint(t, d.state, os);
              const selected = d.id === selectedId;
              return (
                <tr key={d.id} className={selected ? 'row-selected' : undefined}>
                  <td>
                    <strong>{d.name ?? t('page.devices.unknown_name')}</strong>
                    {hint && <p className="hint">{hint}</p>}
                  </td>
                  <td>{t(`connection.${d.connection}`)}</td>
                  <td>
                    <StatusBadge state={d.state} />
                    {sessions.some((s) => s.deviceId === d.id && s.state.state === 'mirroring') && (
                      <span className="badge badge-ok badge-gap">{t('conn.mirroring')}</span>
                    )}
                  </td>
                  <td>
                    <code>{d.serialHint}</code>
                  </td>
                  <td>
                    <button
                      type="button"
                      className="btn btn-small"
                      aria-pressed={selected}
                      disabled={d.state !== 'connected'}
                      onClick={() => {
                        onSelect(d.id);
                      }}
                    >
                      {selected ? t('page.devices.selected') : t('page.devices.select')}
                    </button>
                    {d.connection === 'wifi' && (
                      <button
                        type="button"
                        className="btn btn-small btn-ghost btn-gap"
                        onClick={() => {
                          disconnect(d.id);
                        }}
                      >
                        {t('wifi.disconnect')}
                      </button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </section>
  );
}
