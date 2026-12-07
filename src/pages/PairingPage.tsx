import { useCallback, useEffect, useId, useState } from 'react';
import {
  connectDevice,
  connectDiscovered,
  connectRecent,
  discoverDevices,
  forgetRecent,
  isAppError,
  pairDevice,
  pairDiscovered,
  recentDevices,
  type AppError,
  type DiscoveredView,
  type KeystoreStatus,
  type RecentView,
} from '../api/backend';
import { errorMessage } from '../app/messages';
import { isValidCode, isValidHost, parsePort, splitHostPort } from '../app/wifiInput';
import { useI18n, type MessageKey } from '../i18n';

// 'search' | 'pair' | 'connect' or the id of a discovered/recent entry.
type Busy = null | string;
type Result = { kind: 'ok'; key: MessageKey } | { kind: 'error'; error: AppError };

function toError(e: unknown): AppError {
  return isAppError(e) ? e : { code: 'internal' };
}

export function PairingPage({ ready, keystore }: { ready: boolean; keystore: KeystoreStatus }) {
  const { t } = useI18n();
  const ids = useId();
  const [busy, setBusy] = useState<Busy>(null);
  const [result, setResult] = useState<Result | null>(null);
  const [found, setFound] = useState<DiscoveredView[] | null>(null);
  const [recent, setRecent] = useState<RecentView[]>([]);

  const [ip, setIp] = useState('');
  const [pairPort, setPairPort] = useState('');
  const [code, setCode] = useState('');
  const [foundCode, setFoundCode] = useState<Record<string, string>>({});
  const [connectIp, setConnectIp] = useState('');
  const [connectPort, setConnectPort] = useState('');

  const loadRecent = useCallback(() => {
    recentDevices()
      .then(setRecent)
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    loadRecent();
  }, [loadRecent]);

  const run = (key: Busy, action: () => Promise<Result | null>) => {
    setBusy(key);
    setResult(null);
    action()
      .then((r) => {
        setResult(r);
        loadRecent();
      })
      .catch((e: unknown) => {
        setResult({ kind: 'error', error: toError(e) });
      })
      .finally(() => {
        setBusy(null);
      });
  };

  const search = () => {
    run('search', async () => {
      setFound(await discoverDevices());
      return null;
    });
  };

  // Pasting "192.168.1.20:37123" into the IP field fills both fields.
  const onIpChange = (
    value: string,
    setHost: (v: string) => void,
    setPort: (v: string) => void,
  ) => {
    const split = splitHostPort(value);
    if (split) {
      setHost(split.host);
      setPort(split.port);
    } else {
      setHost(value);
    }
  };

  const pairValid = isValidHost(ip) && parsePort(pairPort) !== null && isValidCode(code);
  const connectValid = isValidHost(connectIp) && parsePort(connectPort) !== null;

  const pair = () => {
    const port = parsePort(pairPort);
    if (port === null) return;
    const c = code;
    // The code is cleared from the form right away; it is single-use.
    setCode('');
    run('pair', async () => {
      const r = await pairDevice(ip.trim(), port, c);
      if (!r.connected) setConnectIp(ip.trim());
      return {
        kind: 'ok',
        key: r.connected ? 'wifi.pair.ok_connected' : 'wifi.pair.ok_connect_now',
      };
    });
  };

  const connect = () => {
    const port = parsePort(connectPort);
    if (port === null) return;
    run('connect', async () => {
      await connectDevice(connectIp.trim(), port);
      return { kind: 'ok', key: 'wifi.connect.ok' };
    });
  };

  const disabled = !ready || busy !== null;

  return (
    <section aria-labelledby={`${ids}-h`} className="stack">
      <h2 id={`${ids}-h`}>{t('nav.pairing')}</h2>
      <p className="muted">{t('wifi.intro')}</p>

      <div aria-live="polite">
        {result?.kind === 'ok' && <p className="notice notice-ok">{t(result.key)}</p>}
        {result?.kind === 'error' && (
          <p className="notice notice-danger" role="alert">
            {errorMessage(t, result.error)}
          </p>
        )}
      </div>

      <section className="card" aria-labelledby={`${ids}-found`}>
        <div className="page-header">
          <h3 id={`${ids}-found`}>{t('wifi.found')}</h3>
          <button type="button" className="btn btn-small" disabled={disabled} onClick={search}>
            {busy === 'search' ? t('wifi.searching') : t('wifi.search')}
          </button>
        </div>
        <p className="muted small">{t('wifi.found.help')}</p>
        {found?.length === 0 && <p>{t('wifi.found.none')}</p>}
        {found && found.length > 0 && (
          <ul className="list">
            {found.map((f) => (
              <li key={f.id}>
                <span>
                  <code>{f.hint}</code> · {t(`wifi.kind.${f.kind}`)}
                </span>
                {f.kind === 'connect' ? (
                  <button
                    type="button"
                    className="btn btn-small"
                    disabled={disabled}
                    onClick={() => {
                      run(f.id, async () => {
                        await connectDiscovered(f.id);
                        return { kind: 'ok', key: 'wifi.connect.ok' };
                      });
                    }}
                  >
                    {busy === f.id ? t('wifi.connect.busy') : t('wifi.connect.button')}
                  </button>
                ) : (
                  <span className="inline-form">
                    <input
                      aria-label={t('wifi.code')}
                      inputMode="numeric"
                      autoComplete="off"
                      maxLength={6}
                      size={8}
                      value={foundCode[f.id] ?? ''}
                      onChange={(e) => {
                        setFoundCode({ ...foundCode, [f.id]: e.target.value });
                      }}
                    />
                    <button
                      type="button"
                      className="btn btn-small"
                      disabled={disabled || !isValidCode(foundCode[f.id] ?? '')}
                      onClick={() => {
                        const c = foundCode[f.id] ?? '';
                        setFoundCode({});
                        run(f.id, async () => {
                          const r = await pairDiscovered(f.id, c);
                          return {
                            kind: 'ok',
                            key: r.connected
                              ? 'wifi.pair.ok_connected'
                              : 'wifi.pair.ok_connect_now',
                          };
                        });
                      }}
                    >
                      {busy === f.id ? t('wifi.pair.busy') : t('wifi.pair.with')}
                    </button>
                  </span>
                )}
              </li>
            ))}
          </ul>
        )}
      </section>

      <form
        className="card"
        aria-labelledby={`${ids}-pair`}
        onSubmit={(e) => {
          e.preventDefault();
          if (pairValid) pair();
        }}
      >
        <h3 id={`${ids}-pair`}>{t('wifi.pair')}</h3>
        <p className="muted small">{t('wifi.pair.steps')}</p>
        <div className="row">
          <label className="field">
            <span>{t('wifi.ip')}</span>
            <input
              value={ip}
              autoComplete="off"
              placeholder="192.168.1.20"
              aria-invalid={ip !== '' && !isValidHost(ip)}
              onChange={(e) => {
                onIpChange(e.target.value, setIp, setPairPort);
              }}
            />
          </label>
          <label className="field">
            <span>{t('wifi.pair_port')}</span>
            <input
              value={pairPort}
              inputMode="numeric"
              autoComplete="off"
              size={7}
              placeholder="37123"
              aria-invalid={pairPort !== '' && parsePort(pairPort) === null}
              onChange={(e) => {
                setPairPort(e.target.value);
              }}
            />
          </label>
          <label className="field">
            <span>{t('wifi.code')}</span>
            <input
              value={code}
              inputMode="numeric"
              autoComplete="off"
              maxLength={6}
              size={8}
              aria-describedby={`${ids}-code-help`}
              aria-invalid={code !== '' && !isValidCode(code)}
              onChange={(e) => {
                setCode(e.target.value);
              }}
            />
          </label>
        </div>
        <p id={`${ids}-code-help`} className="muted small">
          {t('wifi.code.help')}
        </p>
        <button type="submit" className="btn" disabled={disabled || !pairValid}>
          {busy === 'pair' ? t('wifi.pair.busy') : t('wifi.pair.button')}
        </button>
      </form>

      <form
        className="card"
        aria-labelledby={`${ids}-connect`}
        onSubmit={(e) => {
          e.preventDefault();
          if (connectValid) connect();
        }}
      >
        <h3 id={`${ids}-connect`}>{t('wifi.connect')}</h3>
        <p className="muted small">{t('wifi.connect.steps')}</p>
        <div className="row">
          <label className="field">
            <span>{t('wifi.ip')}</span>
            <input
              value={connectIp}
              autoComplete="off"
              placeholder="192.168.1.20"
              aria-invalid={connectIp !== '' && !isValidHost(connectIp)}
              onChange={(e) => {
                onIpChange(e.target.value, setConnectIp, setConnectPort);
              }}
            />
          </label>
          <label className="field">
            <span>{t('wifi.port')}</span>
            <input
              value={connectPort}
              inputMode="numeric"
              autoComplete="off"
              size={7}
              placeholder="41234"
              aria-invalid={connectPort !== '' && parsePort(connectPort) === null}
              onChange={(e) => {
                setConnectPort(e.target.value);
              }}
            />
          </label>
        </div>
        <button type="submit" className="btn" disabled={disabled || !connectValid}>
          {busy === 'connect' ? t('wifi.connect.busy') : t('wifi.connect.button')}
        </button>
      </form>

      <section className="card" aria-labelledby={`${ids}-recent`}>
        <h3 id={`${ids}-recent`}>{t('wifi.recent')}</h3>
        <p className="muted small">
          {keystore === 'available'
            ? t('wifi.recent.keystore')
            : keystore === 'checking'
              ? t('wifi.recent.checking')
              : t('wifi.recent.memory_only')}
        </p>
        {recent.length === 0 ? (
          <p className="muted">{t('wifi.recent.none')}</p>
        ) : (
          <ul className="list">
            {recent.map((r) => (
              <li key={r.id}>
                <span>
                  <strong>{r.name ?? t('page.devices.unknown_name')}</strong> <code>{r.hint}</code>
                </span>
                <span className="inline-form">
                  <button
                    type="button"
                    className="btn btn-small"
                    disabled={disabled}
                    onClick={() => {
                      run(r.id, async () => {
                        await connectRecent(r.id);
                        return { kind: 'ok', key: 'wifi.connect.ok' };
                      });
                    }}
                  >
                    {busy === r.id ? t('wifi.connect.busy') : t('wifi.connect.button')}
                  </button>
                  <button
                    type="button"
                    className="btn btn-small btn-ghost"
                    disabled={disabled}
                    onClick={() => {
                      forgetRecent(r.id)
                        .then(loadRecent)
                        .catch((e: unknown) => {
                          setResult({ kind: 'error', error: toError(e) });
                        });
                    }}
                  >
                    {t('wifi.recent.forget')}
                  </button>
                </span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </section>
  );
}
