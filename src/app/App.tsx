import { useEffect, useMemo, useState } from 'react';
import { getAppInfo } from '../api/backend';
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

export function App() {
  const [lang, setLang] = useState<Lang>('de');
  const [page, setPage] = useState<Page>('devices');
  const [version, setVersion] = useState<string>('');

  const i18n = useMemo<I18n>(
    () => ({ lang, setLang, t: (key, params) => translate(lang, key, params) }),
    [lang],
  );
  const { t } = i18n;

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  useEffect(() => {
    getAppInfo()
      .then((info) => {
        setVersion(info.version);
      })
      .catch(() => {
        // Running outside Tauri (plain browser preview): no version available.
      });
  }, []);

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
        <main className="content" tabIndex={-1}>
          <h2>{t(PAGES.find((p) => p.id === page)?.label ?? 'nav.devices')}</h2>
          <p className="muted">{t('page.placeholder')}</p>
        </main>
      </div>
    </I18nContext.Provider>
  );
}
