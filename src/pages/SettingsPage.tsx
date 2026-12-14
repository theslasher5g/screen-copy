import { useCallback, useEffect, useId, useState } from 'react';
import {
  auditRecent,
  deleteProfile,
  isAppError,
  revokePathBinaries,
  setCloseToTray,
  setHotkey,
  setLanguage,
  setLimits,
  setStartup,
  type AppError,
  type AuditView,
  type BackendStatus,
  type HotkeyStatus,
  type KeystoreStatus,
  type Language,
  type Os,
  type SettingsNotice,
  type SettingsView,
} from '../api/backend';
import { errorMessage } from '../app/messages';
import { useI18n, type MessageKey } from '../i18n';

interface Props {
  view: SettingsView | null;
  onView: (v: SettingsView) => void;
  keystore: KeystoreStatus;
  status: BackendStatus;
  os: Os;
  hotkeyStatus: HotkeyStatus;
  onHotkeyStatus: (s: HotkeyStatus) => void;
}

const SESSION_CHOICES = [15, 30, 60, 120, 240, 480];
const IDLE_CHOICES = [5, 10, 15, 30, 60, 120, 240];
const MODS = ['Ctrl', 'Alt', 'Shift', 'Super'] as const;
type Mod = (typeof MODS)[number];
const KEYS = [
  ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'.split(''),
  ...Array.from({ length: 12 }, (_, i) => `F${String(i + 1)}`),
];

function withCurrent(choices: number[], current: number): number[] {
  return choices.includes(current) ? choices : [...choices, current].sort((a, b) => a - b);
}

/** Splits a stored hotkey ("Ctrl+Alt+M") into modifiers and key. */
function splitHotkey(h: string | null): { mods: Mod[]; key: string } {
  if (!h) return { mods: ['Ctrl', 'Alt'], key: 'M' };
  const parts = h.split('+');
  const key = parts[parts.length - 1] ?? 'M';
  return { mods: MODS.filter((m) => parts.includes(m)), key };
}

function hotkeyText(mods: Mod[], key: string): string | null {
  // Same rule as the backend: at least Ctrl, Alt or Super.
  if (!mods.some((m) => m !== 'Shift')) return null;
  return [...MODS.filter((m) => mods.includes(m)), key].join('+');
}

type Params = Record<string, string | number>;

function noticeText(n: SettingsNotice): [MessageKey, Params] {
  switch (n.kind) {
    case 'corrupt':
      return [n.backedUp ? 'settings.notice.corrupt' : 'settings.notice.corrupt_kept', {}];
    case 'too_new':
      return ['settings.notice.too_new', {}];
    case 'invalid_fields':
      return ['settings.notice.invalid_fields', { fields: n.fields.join(', ') }];
    case 'migrated':
      return ['settings.notice.migrated', { from: n.from }];
  }
}

function keystoreText(k: KeystoreStatus, os: Os): MessageKey {
  if (k === 'checking') return 'settings.keystore.checking';
  if (k === 'available') return 'settings.keystore.available';
  return os === 'windows'
    ? 'settings.keystore.unavailable_windows'
    : 'settings.keystore.unavailable_linux';
}

export function SettingsPage({
  view,
  onView,
  keystore,
  status,
  os,
  hotkeyStatus,
  onHotkeyStatus,
}: Props) {
  const { t } = useI18n();
  const ids = useId();
  const [error, setError] = useState<AppError | null>(null);
  const [info, setInfo] = useState<MessageKey | null>(null);

  const call = (p: Promise<SettingsView>, ok?: MessageKey) => {
    setError(null);
    setInfo(null);
    p.then((v) => {
      onView(v);
      if (ok) setInfo(ok);
    }).catch((e: unknown) => {
      setError(isAppError(e) ? e : { code: 'internal' });
    });
  };

  const settings = view?.settings;
  const notice = view?.notice ? noticeText(view.notice) : null;

  const minutesLabel = (n: number) =>
    n >= 60 && n % 60 === 0 ? t('settings.hours', { n: n / 60 }) : t('settings.minutes', { n });

  // Hotkey editor: local draft, applied as soon as it is valid.
  const initial = splitHotkey(settings?.hotkey ?? null);
  const [hkOn, setHkOn] = useState(settings?.hotkey != null);
  const [hkMods, setHkMods] = useState<Mod[]>(initial.mods);
  const [hkKey, setHkKey] = useState(initial.key);
  const applyHotkey = (on: boolean, mods: Mod[], key: string) => {
    setHkOn(on);
    setHkMods(mods);
    setHkKey(key);
    setError(null);
    setInfo(null);
    const text = on ? hotkeyText(mods, key) : null;
    if (on && text === null) return; // not valid yet: wait for a modifier
    setHotkey(text)
      .then((r) => {
        onView(r.view);
        onHotkeyStatus(r.status);
      })
      .catch((e: unknown) => {
        setError(isAppError(e) ? e : { code: 'internal' });
      });
  };

  return (
    <section aria-labelledby={`${ids}-h`} className="stack">
      <h2 id={`${ids}-h`}>{t('nav.settings')}</h2>

      {notice && <p className="notice notice-warn">{t(notice[0], notice[1])}</p>}
      {view && !view.persistent && (
        <p className="notice notice-warn">{t('settings.not_persistent')}</p>
      )}
      <div aria-live="polite">
        {info && <p className="notice notice-ok">{t(info)}</p>}
        {error && (
          <p className="notice notice-danger" role="alert">
            {errorMessage(t, error)}
          </p>
        )}
      </div>

      <section className="card" aria-labelledby={`${ids}-lang`}>
        <h3 id={`${ids}-lang`}>{t('settings.language')}</h3>
        <select
          aria-labelledby={`${ids}-lang`}
          value={settings?.language ?? 'system'}
          onChange={(e) => {
            const v = e.target.value;
            const lang: Language | null = v === 'de' || v === 'en' ? v : null;
            call(setLanguage(lang));
          }}
        >
          <option value="system">{t('settings.language.system')}</option>
          <option value="de">Deutsch</option>
          <option value="en">English</option>
        </select>
      </section>

      <section className="card" aria-labelledby={`${ids}-prof`}>
        <h3 id={`${ids}-prof`}>{t('settings.profiles')}</h3>
        {!settings || settings.profiles.length === 0 ? (
          <p className="muted">{t('settings.profiles.none')}</p>
        ) : (
          <ul className="list">
            {settings.profiles.map((p) => (
              <li key={p.id}>
                <span>{p.name}</span>
                <button
                  type="button"
                  className="btn btn-small btn-ghost"
                  onClick={() => {
                    call(deleteProfile(p.id));
                  }}
                >
                  {t('profile.delete')}
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="card" aria-labelledby={`${ids}-sess`}>
        <h3 id={`${ids}-sess`}>{t('settings.sessions')}</h3>
        <p className="muted small">{t('settings.sessions.intro')}</p>
        {settings && (
          <div className="row">
            <label className="field">
              <span>{t('settings.session_limit')}</span>
              <select
                value={settings.sessionLimitMinutes}
                onChange={(e) => {
                  call(setLimits(Number(e.target.value), settings.idleMinutes));
                }}
              >
                {withCurrent(SESSION_CHOICES, settings.sessionLimitMinutes).map((n) => (
                  <option key={n} value={n}>
                    {minutesLabel(n)}
                  </option>
                ))}
              </select>
              <small className="muted">{t('settings.session_limit.help')}</small>
            </label>
            <label className="field">
              <span>{t('settings.idle')}</span>
              <select
                value={settings.idleMinutes}
                onChange={(e) => {
                  call(setLimits(settings.sessionLimitMinutes, Number(e.target.value)));
                }}
              >
                {withCurrent(IDLE_CHOICES, settings.idleMinutes).map((n) => (
                  <option key={n} value={n}>
                    {minutesLabel(n)}
                  </option>
                ))}
              </select>
              <small className="muted">{t('settings.idle.help')}</small>
            </label>
          </div>
        )}
      </section>

      <section className="card" aria-labelledby={`${ids}-tray`}>
        <h3 id={`${ids}-tray`}>{t('settings.tray')}</h3>
        {settings && (
          <label className="check">
            <input
              type="checkbox"
              checked={settings.closeToTray}
              onChange={(e) => {
                call(setCloseToTray(e.target.checked));
              }}
            />
            <span>
              {t('settings.close_to_tray')}
              <small className="muted block">{t('settings.close_to_tray.help')}</small>
            </span>
          </label>
        )}
        {settings && (
          <>
            <label className="check">
              <input
                type="checkbox"
                checked={settings.startInTray}
                onChange={(e) => {
                  call(setStartup(e.target.checked, settings.mirrorOnStart));
                }}
              />
              <span>
                {t('settings.start_in_tray')}
                <small className="muted block">{t('settings.start_in_tray.help')}</small>
              </span>
            </label>
            <label className="check">
              <input
                type="checkbox"
                checked={settings.mirrorOnStart}
                onChange={(e) => {
                  call(setStartup(settings.startInTray, e.target.checked));
                }}
              />
              <span>
                {t('settings.mirror_on_start')}
                <small className="muted block">{t('settings.mirror_on_start.help')}</small>
              </span>
            </label>
          </>
        )}
        <fieldset className="radio-group">
          <legend>{t('settings.hotkey')}</legend>
          <label className="check">
            <input
              type="checkbox"
              checked={hkOn}
              onChange={(e) => {
                applyHotkey(e.target.checked, hkMods, hkKey);
              }}
            />
            <span>{t('settings.hotkey.enable')}</span>
          </label>
          {hkOn && (
            <div className="row">
              {MODS.map((m) => (
                <label key={m} className="check">
                  <input
                    type="checkbox"
                    checked={hkMods.includes(m)}
                    onChange={(e) => {
                      applyHotkey(
                        true,
                        e.target.checked ? [...hkMods, m] : hkMods.filter((x) => x !== m),
                        hkKey,
                      );
                    }}
                  />
                  <span>{m}</span>
                </label>
              ))}
              <label className="field">
                <span>{t('settings.hotkey.key')}</span>
                <select
                  value={hkKey}
                  onChange={(e) => {
                    applyHotkey(true, hkMods, e.target.value);
                  }}
                >
                  {KEYS.map((k) => (
                    <option key={k} value={k}>
                      {k}
                    </option>
                  ))}
                </select>
              </label>
            </div>
          )}
          <p className="muted small">{t('settings.hotkey.help')}</p>
          <p role="status" className={hotkeyStatus === 'failed' ? 'error-text' : 'muted small'}>
            {hotkeyStatus === 'active'
              ? t('settings.hotkey.status.active', { hotkey: settings?.hotkey ?? '' })
              : hotkeyStatus === 'failed'
                ? t('settings.hotkey.status.failed')
                : t('settings.hotkey.status.off')}
          </p>
        </fieldset>
      </section>

      <section className="card" aria-labelledby={`${ids}-ks`}>
        <h3 id={`${ids}-ks`}>{t('settings.keystore')}</h3>
        <p>{t(keystoreText(keystore, os))}</p>
      </section>

      <AuditCard />

      <section className="card" aria-labelledby={`${ids}-bin`}>
        <h3 id={`${ids}-bin`}>{t('settings.binaries')}</h3>
        {status.state === 'ready' && (
          <p>
            {status.source === 'path'
              ? t('settings.binaries.path', { scrcpy: status.scrcpyVersion })
              : t('settings.binaries.bundled', { scrcpy: status.scrcpyVersion })}
          </p>
        )}
        {settings?.pathBinaries && (
          <>
            <p className="muted small">{t('settings.binaries.trusted')}</p>
            <dl className="hashes">
              <dt>adb</dt>
              <dd>
                <code>{settings.pathBinaries.adb.path}</code>
              </dd>
              <dt>scrcpy</dt>
              <dd>
                <code>{settings.pathBinaries.scrcpy.path}</code>
              </dd>
            </dl>
            <button
              type="button"
              className="btn btn-small btn-ghost"
              onClick={() => {
                call(revokePathBinaries(), 'settings.binaries.revoked');
              }}
            >
              {t('settings.binaries.revoke')}
            </button>
          </>
        )}
      </section>
    </section>
  );
}

function AuditCard() {
  const { t } = useI18n();
  const id = useId();
  const [audit, setAudit] = useState<AuditView | null>(null);

  const load = useCallback(() => {
    auditRecent(30)
      .then(setAudit)
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  return (
    <section className="card" aria-labelledby={`${id}-h`}>
      <div className="page-header">
        <h3 id={`${id}-h`}>{t('settings.audit')}</h3>
        <button type="button" className="btn btn-small btn-ghost" onClick={load}>
          {t('settings.audit.refresh')}
        </button>
      </div>
      <p className="muted small">{t('settings.audit.intro')}</p>
      {audit && !audit.enabled && <p className="error-text">{t('settings.audit.disabled')}</p>}
      {audit?.enabled && !audit.stableIds && (
        <p className="muted small">{t('settings.audit.unstable')}</p>
      )}
      {audit?.dir && <p className="muted small">{t('settings.audit.dir', { dir: audit.dir })}</p>}
      {audit && audit.entries.length === 0 && audit.enabled && (
        <p className="muted">{t('settings.audit.empty')}</p>
      )}
      {audit && audit.entries.length > 0 && (
        <table className="table">
          <thead>
            <tr>
              <th>{t('settings.audit.col_time')}</th>
              <th>{t('settings.audit.col_event')}</th>
              <th>{t('settings.audit.col_device')}</th>
            </tr>
          </thead>
          <tbody>
            {audit.entries.map((e, i) => (
              <tr key={`${e.ts}-${String(i)}`}>
                <td>
                  <code>{e.ts.replace('T', ' ').replace('Z', '')}</code>
                </td>
                <td>{t(`audit.${e.event}`)}</td>
                <td>
                  {e.device ? <code>{e.device.slice(0, 8)}</code> : '–'}
                  {e.model ? ` ${e.model}` : ''}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}
