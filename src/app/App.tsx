import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  getAppInfo,
  getKeystoreStatus,
  getSettings,
  getBackendStatus,
  getSessions,
  listDevices,
  onBackendStatus,
  onDevicesChanged,
  onKeystoreStatus,
  onMirrorEnded,
  onReconnect,
  onSessionsChanged,
  setLanguage,
  type AppError,
  type BackendStatus,
  type DeviceView,
  type KeystoreStatus,
  type MirrorEndedEvent,
  type ReconnectEvent,
  type MirrorOptions,
  type Os,
  type SessionView,
  type SettingsView,
} from '../api/backend';
import { FALLBACK_OPTIONS } from './mirrorOptions';
import { mirrorEndMessage } from './messages';
import { MirrorPage } from '../pages/MirrorPage';
import { PairingPage } from '../pages/PairingPage';
import { SettingsPage } from '../pages/SettingsPage';
import { BackendBanner } from '../components/BackendBanner';
import { DevicesPage } from '../pages/DevicesPage';
import { I18nContext, translate, type I18n, type Lang, type MessageKey } from '../i18n';

type Page = 'devices' | 'mirror' | 'pairing' | 'settings' | 'diagnostics' | 'help';

const PAGES: { id: Page; label: MessageKey }[] = [
  { id: 'devices', label: 'nav.devices' },
  { id: 'mirror', label: 'nav.mirror' },
  { id: 'pairing', label: 'nav.pairing' },
  { id: 'settings', label: 'nav.settings' },
  { id: 'diagnostics', label: 'nav.diagnostics' },
  { id: 'help', label: 'nav.help' },
];

function systemLang(): Lang {
  return navigator.language.toLowerCase().startsWith('de') ? 'de' : 'en';
}

export function App() {
  const [view, setView] = useState<SettingsView | null>(null);
  const [lang, setLangState] = useState<Lang>(systemLang);
  const [page, setPage] = useState<Page>('devices');
  const [version, setVersion] = useState('');
  const [os, setOs] = useState<Os>('linux');
  const [status, setStatus] = useState<BackendStatus>({ state: 'initializing' });
  const [devices, setDevices] = useState<DeviceView[]>([]);
  const [devicesError, setDevicesError] = useState<AppError | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [sessions, setSessions] = useState<SessionView[]>([]);
  const [options, setOptions] = useState<MirrorOptions>(FALLBACK_OPTIONS);
  const [ended, setEnded] = useState<MirrorEndedEvent | null>(null);
  const [reconnect, setReconnect] = useState<ReconnectEvent | null>(null);
  const [profile, setProfile] = useState<string | null>(null);
  const [keystore, setKeystore] = useState<KeystoreStatus>('checking');

  // Applies settings from the backend (initial load or after a change).
  const applyView = useCallback((v: SettingsView) => {
    setView(v);
    setLangState(v.settings.language ?? systemLang());
  }, []);

  const setLang = useCallback(
    (l: Lang) => {
      setLangState(l);
      setLanguage(l)
        .then(applyView)
        .catch(() => undefined);
    },
    [applyView],
  );

  const i18n = useMemo<I18n>(
    () => ({ lang, setLang, t: (key, params) => translate(lang, key, params) }),
    [lang, setLang],
  );
  const { t } = i18n;

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  useEffect(() => {
    let disposed = false;
    const unlisteners: (() => void)[] = [];
    const keep = (p: Promise<() => void>) => {
      p.then((u) => {
        if (disposed) u();
        else unlisteners.push(u);
      }).catch(() => {
        // Not running inside Tauri (plain browser preview).
      });
    };

    keep(
      onDevicesChanged((ev) => {
        setDevices(ev.devices);
        setDevicesError(ev.error);
      }),
    );
    keep(onBackendStatus(setStatus));
    keep(onSessionsChanged(setSessions));
    keep(onMirrorEnded(setEnded));
    keep(onReconnect(setReconnect));
    keep(onKeystoreStatus(setKeystore));

    getAppInfo()
      .then((info) => {
        setVersion(info.version);
        setOs(info.os);
      })
      .catch(() => undefined);
    getBackendStatus()
      .then(setStatus)
      .catch(() => undefined);
    listDevices()
      .then(setDevices)
      .catch(() => undefined);
    getSessions()
      .then(setSessions)
      .catch(() => undefined);
    getSettings()
      .then((v) => {
        applyView(v);
        setOptions(v.settings.lastOptions);
        setProfile(v.settings.activeProfile);
      })
      .catch(() => undefined);
    getKeystoreStatus()
      .then(setKeystore)
      .catch(() => undefined);

    return () => {
      disposed = true;
      unlisteners.forEach((u) => {
        u();
      });
    };
  }, [applyView]);

  // The selection only counts while the device is present and usable.
  const activeId = devices.some((d) => d.id === selectedId && d.state === 'connected')
    ? selectedId
    : null;

  return (
    <I18nContext.Provider value={i18n}>
      <div className="layout">
        <nav className="sidebar" aria-label={t('nav.label')}>
          <h1 className="brand">{t('app.title')}</h1>
          <ul>
            {PAGES.map((p) => (
              <li key={p.id}>
                <button
                  type="button"
                  className="nav-item"
                  aria-current={page === p.id ? 'page' : undefined}
                  onClick={() => {
                    setPage(p.id);
                  }}
                >
                  {t(p.label)}
                </button>
              </li>
            ))}
          </ul>
          <div className="sidebar-footer">
            <label>
              {t('lang.label')}{' '}
              <select
                value={lang}
                onChange={(e) => {
                  setLang(e.target.value === 'en' ? 'en' : 'de');
                }}
              >
                <option value="de">Deutsch</option>
                <option value="en">English</option>
              </select>
            </label>
            {version && <p className="muted">{t('about.version', { version })}</p>}
          </div>
        </nav>
        <main className="content">
          <BackendBanner status={status} />
          {page === 'devices' ? (
            <DevicesPage
              devices={devices}
              sessions={sessions}
              error={devicesError}
              os={os}
              ready={status.state === 'ready'}
              selectedId={activeId}
              onSelect={setSelectedId}
            />
          ) : page === 'mirror' ? (
            <MirrorPage
              key={lang}
              devices={devices}
              sessions={sessions}
              selectedId={activeId}
              onSelect={setSelectedId}
              options={options}
              onOptionsChange={setOptions}
              profile={profile}
              onProfileChange={setProfile}
              view={view}
              onView={applyView}
              ready={status.state === 'ready'}
            />
          ) : page === 'pairing' ? (
            <PairingPage ready={status.state === 'ready'} keystore={keystore} />
          ) : page === 'settings' ? (
            <SettingsPage
              view={view}
              onView={applyView}
              keystore={keystore}
              status={status}
              os={os}
            />
          ) : (
            <section>
              <h2>{t(PAGES.find((p) => p.id === page)?.label ?? 'nav.devices')}</h2>
              <p className="muted">{t('page.placeholder')}</p>
            </section>
          )}
        </main>
      </div>
      {reconnect && !ended && (
        <div
          className={`toast ${reconnect.kind === 'exhausted' ? 'toast-danger' : ''}`}
          role={reconnect.kind === 'exhausted' ? 'alert' : 'status'}
        >
          {reconnect.kind === 'retrying'
            ? t('reconnect.retrying', { attempt: reconnect.nextAttempt })
            : reconnect.kind === 'reconnected'
              ? t('reconnect.ok')
              : t('reconnect.exhausted')}
          <button
            type="button"
            className="btn btn-small"
            onClick={() => {
              setReconnect(null);
            }}
          >
            OK
          </button>
        </div>
      )}
      {ended && (
        <div
          className={`toast ${ended.end.reason === 'failed' ? 'toast-danger' : ''}`}
          role={ended.end.reason === 'failed' ? 'alert' : 'status'}
        >
          {mirrorEndMessage(t, ended.end)}
          <button
            type="button"
            className="btn btn-small"
            onClick={() => {
              setEnded(null);
            }}
          >
            OK
          </button>
        </div>
      )}
    </I18nContext.Provider>
  );
}
