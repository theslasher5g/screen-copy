import type { DeviceState } from '../api/backend';
import { useI18n } from '../i18n';
import { stateLabel } from '../app/messages';

const TONE: Record<DeviceState, 'ok' | 'warn' | 'danger' | 'muted'> = {
  connected: 'ok',
  unauthorized: 'warn',
  authorizing: 'warn',
  connecting: 'muted',
  offline: 'danger',
  no_permissions: 'danger',
  other: 'muted',
};

// Status is conveyed by text, not colour alone (accessibility).
export function StatusBadge({ state }: { state: DeviceState }) {
  const { t } = useI18n();
  return <span className={`badge badge-${TONE[state]}`}>{stateLabel(t, state)}</span>;
}
