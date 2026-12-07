import { useId, useState } from 'react';
import {
  deleteProfile,
  isAppError,
  revokePathBinaries,
  setLanguage,
  type AppError,
  type BackendStatus,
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

export function SettingsPage({ view, onView, keystore, status, os }: Props) {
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

      <section className="card" aria-labelledby={`${ids}-ks`}>
        <h3 id={`${ids}-ks`}>{t('settings.keystore')}</h3>
        <p>{t(keystoreText(keystore, os))}</p>
      </section>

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
