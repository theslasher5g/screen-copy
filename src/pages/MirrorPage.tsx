import { useId, useState } from 'react';
import {
  deleteProfile,
  isAppError,
  saveProfile,
  setMirrorSelection,
  startMirror,
  stopMirror,
  type AppError,
  type DeviceView,
  type MirrorOptions,
  type SessionView,
  type SettingsView,
} from '../api/backend';
import { connStateLabel, errorMessage } from '../app/messages';
import {
  FPS_CHOICES,
  MAX_SIZE_CHOICES,
  formatBitRate,
  parseBitRateMbps,
} from '../app/mirrorOptions';
import { useI18n, type MessageKey } from '../i18n';

// scrcpy window shortcuts (MOD = left Alt or left Super).
const SHORTCUTS: [string, MessageKey][] = [
  ['Alt+B', 'shortcuts.back'],
  ['Alt+H', 'shortcuts.home'],
  ['Alt+S', 'shortcuts.recents'],
  ['Alt+P', 'shortcuts.power'],
  ['Alt+N', 'shortcuts.notifications'],
  ['Alt+↑ / Alt+↓', 'shortcuts.volume'],
  ['Alt+O', 'shortcuts.screen_off'],
  ['Alt+Shift+V', 'shortcuts.paste'],
  ['Alt+F', 'shortcuts.fullscreen'],
  ['Alt+Q', 'shortcuts.quit'],
];

interface Props {
  devices: DeviceView[];
  sessions: SessionView[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  options: MirrorOptions;
  onOptionsChange: (o: MirrorOptions) => void;
  profile: string | null;
  onProfileChange: (id: string | null) => void;
  view: SettingsView | null;
  onView: (v: SettingsView) => void;
  ready: boolean;
  onNavigate: (page: 'help' | 'diagnostics') => void;
}

export function MirrorPage({
  devices,
  sessions,
  selectedId,
  onSelect,
  options,
  onOptionsChange,
  profile,
  onProfileChange,
  view,
  onView,
  ready,
  onNavigate,
}: Props) {
  const { t, lang } = useI18n();
  const ids = useId();
  const [bitRateText, setBitRateText] = useState(() =>
    formatBitRate(options.videoBitRateKbps, lang),
  );
  const [busy, setBusy] = useState<'start' | 'stop' | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [info, setInfo] = useState<string | null>(null);
  const [saveName, setSaveName] = useState('');

  const profiles = [
    ...(view?.builtins ?? []).map((b) => ({
      id: b.id,
      label: t(`profile.${b.id}`),
      options: b.options,
      custom: false,
    })),
    ...(view?.settings.profiles ?? []).map((p) => ({
      id: p.id,
      label: p.name,
      options: p.options,
      custom: true,
    })),
  ];
  const active = profiles.find((p) => p.id === profile) ?? null;

  const fail = (e: unknown) => {
    setError(isAppError(e) ? e : { code: 'internal' });
  };

  const selectProfile = (id: string) => {
    setError(null);
    setInfo(null);
    const p = profiles.find((x) => x.id === id);
    if (!p) {
      onProfileChange(null);
      return;
    }
    onOptionsChange(p.options);
    onProfileChange(p.id);
    setBitRateText(formatBitRate(p.options.videoBitRateKbps, lang));
    setMirrorSelection(p.id, p.options).then(onView).catch(fail);
  };

  const saveAsProfile = () => {
    setError(null);
    setInfo(null);
    saveProfile(saveName, options)
      .then((r) => {
        onView(r.view);
        onProfileChange(r.profile.id);
        setInfo(t('profile.saved', { name: r.profile.name }));
        setSaveName('');
      })
      .catch(fail);
  };

  const deleteActive = () => {
    if (!active?.custom) return;
    setError(null);
    setInfo(null);
    deleteProfile(active.id)
      .then((v) => {
        onView(v);
        onProfileChange(null);
      })
      .catch(fail);
  };

  const usable = devices.filter((d) => d.state === 'connected');
  const device = usable.find((d) => d.id === selectedId) ?? usable[0] ?? null;
  const session = sessions.find((s) => s.deviceId === device?.id);
  const mirroring = session?.state.state === 'mirroring';
  const bitRateValid = parseBitRateMbps(bitRateText) !== null;

  // Any manual change turns the selection into "custom settings".
  const set = (patch: Partial<MirrorOptions>) => {
    onOptionsChange({ ...options, ...patch });
    onProfileChange(null);
  };

  const run = (kind: 'start' | 'stop') => {
    if (!device) return;
    setBusy(kind);
    setError(null);
    const call =
      kind === 'start' ? startMirror(device.id, options, profile) : stopMirror(device.id);
    call
      .catch((e: unknown) => {
        setError(isAppError(e) ? e : { code: 'internal' });
      })
      .finally(() => {
        setBusy(null);
      });
  };

  return (
    <section aria-labelledby={`${ids}-h`}>
      <h2 id={`${ids}-h`}>{t('nav.mirror')}</h2>

      {error && (
        <p role="alert" className="notice notice-danger">
          {errorMessage(t, error)}
        </p>
      )}
      {info && (
        <p role="status" className="notice notice-ok">
          {info}
        </p>
      )}

      {!device ? (
        <div className="notice">
          <p>{t('mirror.no_device')}</p>
          <button
            type="button"
            className="btn btn-small"
            onClick={() => {
              onNavigate('help');
            }}
          >
            {t('page.devices.first.help')}
          </button>
          <button
            type="button"
            className="btn btn-small btn-ghost btn-gap"
            onClick={() => {
              onNavigate('diagnostics');
            }}
          >
            {t('page.devices.first.diag')}
          </button>
        </div>
      ) : (
        <div className="mirror-head">
          <label className="field">
            <span>{t('mirror.device')}</span>
            <select
              value={device.id}
              onChange={(e) => {
                onSelect(e.target.value);
              }}
            >
              {usable.map((d) => (
                <option key={d.id} value={d.id}>
                  {(d.name ?? t('page.devices.unknown_name')) +
                    ' · ' +
                    t(`connection.${d.connection}`) +
                    ' · ' +
                    d.serialHint}
                </option>
              ))}
            </select>
          </label>
          <p className="field" aria-live="polite">
            <span>{t('mirror.state')}</span>
            <strong>{session ? connStateLabel(t, session.state) : t('conn.connected')}</strong>
          </p>
          {mirroring ? (
            <button
              type="button"
              className="btn btn-danger"
              disabled={busy !== null}
              onClick={() => {
                run('stop');
              }}
            >
              {busy === 'stop' ? t('mirror.stopping') : t('mirror.stop')}
            </button>
          ) : (
            <button
              type="button"
              className="btn btn-hero"
              disabled={busy !== null || !ready || !bitRateValid}
              onClick={() => {
                run('start');
              }}
            >
              {busy === 'start' ? t('mirror.starting') : t('mirror.start')}
            </button>
          )}
        </div>
      )}

      <fieldset className="options" disabled={mirroring}>
        <legend>{t('mirror.options')}</legend>

        <div className="profile-row">
          <label className="field">
            <span>{t('profile.label')}</span>
            <select
              value={active?.id ?? ''}
              onChange={(e) => {
                selectProfile(e.target.value);
              }}
            >
              <option value="">{t('profile.custom')}</option>
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.label}
                </option>
              ))}
            </select>
          </label>
          {active?.custom && (
            <button type="button" className="btn btn-small btn-ghost" onClick={deleteActive}>
              {t('profile.delete')}
            </button>
          )}
          <form
            className="inline-form"
            onSubmit={(e) => {
              e.preventDefault();
              if (saveName.trim() !== '' && bitRateValid) saveAsProfile();
            }}
          >
            <input
              aria-label={t('profile.name')}
              placeholder={t('profile.name')}
              maxLength={40}
              value={saveName}
              onChange={(e) => {
                setSaveName(e.target.value);
              }}
            />
            <button
              type="submit"
              className="btn btn-small"
              disabled={saveName.trim() === '' || !bitRateValid}
            >
              {t('profile.save')}
            </button>
          </form>
        </div>

        <details className="advanced">
          <summary>{t('mirror.more_options')}</summary>
          <label className="field">
            <span>{t('mirror.max_size')}</span>
            <select
              value={options.maxSize ?? 'original'}
              onChange={(e) => {
                set({ maxSize: e.target.value === 'original' ? null : Number(e.target.value) });
              }}
            >
              <option value="original">{t('mirror.max_size.original')}</option>
              {MAX_SIZE_CHOICES.map((s) => (
                <option key={s} value={s}>
                  {s} px
                </option>
              ))}
            </select>
          </label>

          <label className="field">
            <span>{t('mirror.bit_rate')}</span>
            <input
              type="text"
              inputMode="decimal"
              value={bitRateText}
              aria-invalid={!bitRateValid}
              aria-describedby={`${ids}-br`}
              onChange={(e) => {
                setBitRateText(e.target.value);
                const kbps = parseBitRateMbps(e.target.value);
                if (kbps !== null) set({ videoBitRateKbps: kbps });
              }}
            />
            <small id={`${ids}-br`} className={bitRateValid ? 'muted' : 'error-text'}>
              {bitRateValid ? t('mirror.bit_rate.help') : t('mirror.invalid')}
            </small>
          </label>

          <label className="field">
            <span>{t('mirror.fps')}</span>
            <select
              value={options.maxFps ?? 'unlimited'}
              onChange={(e) => {
                set({ maxFps: e.target.value === 'unlimited' ? null : Number(e.target.value) });
              }}
            >
              <option value="unlimited">{t('mirror.fps.unlimited')}</option>
              {FPS_CHOICES.map((f) => (
                <option key={f} value={f}>
                  {f} fps
                </option>
              ))}
            </select>
          </label>

          <label className="check">
            <input
              type="checkbox"
              checked={options.turnScreenOff}
              onChange={(e) => {
                set({ turnScreenOff: e.target.checked });
              }}
            />
            <span>
              {t('mirror.turn_screen_off')}
              <small className="muted block">{t('mirror.turn_screen_off.help')}</small>
            </span>
          </label>

          <label className="check">
            <input
              type="checkbox"
              checked={options.stayAwake}
              onChange={(e) => {
                set({ stayAwake: e.target.checked });
              }}
            />
            <span>{t('mirror.stay_awake')}</span>
          </label>

          <label className="check">
            <input
              type="checkbox"
              checked={options.audio}
              onChange={(e) => {
                set({ audio: e.target.checked });
              }}
            />
            <span>{t('mirror.audio')}</span>
          </label>

          <fieldset className="radio-group">
            <legend>{t('mirror.input_mode')}</legend>
            {(['sdk', 'uhid'] as const).map((mode) => (
              <label key={mode} className="check">
                <input
                  type="radio"
                  name={`${ids}-input`}
                  value={mode}
                  checked={options.inputMode === mode}
                  onChange={() => {
                    set({ inputMode: mode });
                  }}
                />
                <span>
                  {t(`mirror.input.${mode}`)}
                  <small className="muted block">{t(`mirror.input.${mode}.help`)}</small>
                </span>
              </label>
            ))}
          </fieldset>

          <fieldset className="radio-group">
            <legend>{t('mirror.window_clipboard')}</legend>
            <label className="check">
              <input
                type="checkbox"
                checked={options.clipboardSync}
                onChange={(e) => {
                  set({ clipboardSync: e.target.checked });
                }}
              />
              <span>
                {t('mirror.clipboard')}
                <small className="muted block">{t('mirror.clipboard.help')}</small>
              </span>
            </label>
            <label className="check">
              <input
                type="checkbox"
                checked={options.alwaysOnTop}
                onChange={(e) => {
                  set({ alwaysOnTop: e.target.checked });
                }}
              />
              <span>{t('mirror.always_on_top')}</span>
            </label>
            <label className="check">
              <input
                type="checkbox"
                checked={options.borderless}
                onChange={(e) => {
                  set({ borderless: e.target.checked });
                }}
              />
              <span>
                {t('mirror.borderless')}
                <small className="muted block">{t('mirror.borderless.help')}</small>
              </span>
            </label>
          </fieldset>
        </details>
      </fieldset>

      <section className="card shortcuts" aria-labelledby={`${ids}-sc`}>
        <h3 id={`${ids}-sc`}>{t('shortcuts.title')}</h3>
        <p className="muted">{t('shortcuts.intro')}</p>
        <dl className="shortcut-list">
          {SHORTCUTS.map(([keys, label]) => (
            <div key={keys}>
              <dt>
                <kbd>{keys}</kbd>
              </dt>
              <dd>{t(label)}</dd>
            </div>
          ))}
        </dl>
      </section>
    </section>
  );
}
