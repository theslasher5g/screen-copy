import type { ReactNode } from 'react';
import type { Os } from '../api/backend';
import { useI18n, type MessageKey } from '../i18n';

interface Props {
  os: Os;
  onOpenDiagnostics: () => void;
}

const UDEV_PACKAGE = 'sudo apt install android-sdk-platform-tools-common';
// uaccess grants the logged-in user access without making the device
// world-writable. 2b0e is Nothing's USB vendor ID; verify it with lsusb.
const UDEV_RULE = `echo 'SUBSYSTEM=="usb", ATTR{idVendor}=="2b0e", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/51-android-nothing.rules`;
const UDEV_RELOAD = 'sudo udevadm control --reload-rules && sudo udevadm trigger';

function Steps({ keys }: { keys: MessageKey[] }) {
  const { t } = useI18n();
  return (
    <ol>
      {keys.map((k) => (
        <li key={k}>{t(k)}</li>
      ))}
    </ol>
  );
}

function Command({ children }: { children: string }) {
  const { t } = useI18n();
  return (
    <pre className="command" tabIndex={0} aria-label={t('help.copy_hint')}>
      <code>{children}</code>
    </pre>
  );
}

function Card({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section className="card" aria-labelledby={id}>
      <h3 id={id}>{title}</h3>
      {children}
    </section>
  );
}

export function HelpPage({ os, onOpenDiagnostics }: Props) {
  const { t } = useI18n();
  return (
    <section aria-labelledby="help-heading">
      <div className="page-header">
        <h2 id="help-heading">{t('help.title')}</h2>
        <button type="button" className="btn" onClick={onOpenDiagnostics}>
          {t('help.diag_link')}
        </button>
      </div>
      <p className="muted">{t('help.intro')}</p>

      <div className="stack">
        <Card id="help-s1" title={t('help.s1.title')}>
          <Steps keys={['help.s1.step1', 'help.s1.step2']} />
        </Card>
        <Card id="help-s2" title={t('help.s2.title')}>
          <Steps keys={['help.s2.step1', 'help.s2.step2', 'help.s2.step3']} />
        </Card>
        <Card id="help-s3" title={t('help.s3.title')}>
          <Steps keys={['help.s3.step1', 'help.s3.step2', 'help.s3.step3', 'help.s3.step4']} />
        </Card>
        <Card id="help-s4" title={t('help.s4.title')}>
          <p>{t('help.s4.p1')}</p>
          <ul>
            <li>{t('help.s4.opt1')}</li>
            <li>{t('help.s4.opt2')}</li>
          </ul>
        </Card>

        {os !== 'windows' && (
          <Card id="help-linux" title={t('help.linux.title')}>
            <p>{t('help.linux.p1')}</p>
            <p>{t('help.linux.opt1')}</p>
            <Command>{UDEV_PACKAGE}</Command>
            <p>{t('help.linux.opt2')}</p>
            <Command>{UDEV_RULE}</Command>
            <p>{t('help.linux.p2')}</p>
            <Command>{UDEV_RELOAD}</Command>
          </Card>
        )}
        {os === 'windows' && (
          <Card id="help-windows" title={t('help.windows.title')}>
            <Steps keys={['help.windows.step1', 'help.windows.step2', 'help.windows.step3']} />
          </Card>
        )}

        <Card id="help-s5" title={t('help.s5.title')}>
          <p>{t('help.s5.p1')}</p>
        </Card>
      </div>
    </section>
  );
}
