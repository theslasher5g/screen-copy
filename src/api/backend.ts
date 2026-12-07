import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

// Every backend call goes through typed wrappers here. The frontend never
// passes binary paths, serials or raw command lines; devices are referenced by
// opaque ids and the Rust side validates all input again.

export type Os = 'linux' | 'windows' | (string & {});

export interface AppInfo {
  version: string;
  os: Os;
}

export type ConnectionKind = 'usb' | 'wifi' | 'emulator' | 'unknown';

export type DeviceState =
  | 'connected'
  | 'unauthorized'
  | 'authorizing'
  | 'offline'
  | 'connecting'
  | 'no_permissions'
  | 'other';

export interface DeviceView {
  id: string;
  name: string | null;
  model: string | null;
  serialHint: string;
  connection: ConnectionKind;
  state: DeviceState;
}

export type BinaryError =
  | { kind: 'not_found' }
  | { kind: 'no_lock' }
  | { kind: 'missing'; file: string }
  | { kind: 'hash_mismatch'; file: string }
  | { kind: 'path_escape'; file: string }
  | { kind: 'io'; file: string };

export type Triple = [number, number, number];

export type BackendStatus =
  | { state: 'initializing' }
  | { state: 'unavailable'; error: BinaryError }
  | {
      state: 'ready';
      scrcpyVersion: string;
      adbVersion: { protocol: Triple; platformTools: Triple | null } | null;
    };

export type InputMode = 'sdk' | 'uhid';

export interface MirrorOptions {
  maxSize: number | null;
  videoBitRateKbps: number;
  maxFps: number | null;
  turnScreenOff: boolean;
  stayAwake: boolean;
  audio: boolean;
  inputMode: InputMode;
}

export type FailReason =
  'unauthorized' | 'not_found' | 'pairing_failed' | 'mirror_failed' | 'reconnect_exhausted';

export type ConnState =
  | { state: 'disconnected' }
  | { state: 'searching' }
  | { state: 'pairing' }
  | { state: 'connected' }
  | { state: 'mirroring' }
  | { state: 'reconnecting'; attempt: number }
  | { state: 'error'; reason: FailReason };

export interface SessionView {
  deviceId: string;
  state: ConnState;
}

export type FailureKind =
  | 'unauthorized'
  | 'device_not_found'
  | 'uhid_unsupported'
  | 'audio_unsupported'
  | 'encoder_failed'
  | 'no_display'
  | 'unknown';

export type MirrorEnd =
  | { reason: 'stopped' }
  | { reason: 'window_closed' }
  | { reason: 'device_disconnected' }
  | { reason: 'failed'; kind: FailureKind; detail: string };

export interface MirrorEndedEvent {
  deviceId: string;
  end: MirrorEnd;
}

export type AppError =
  | { code: 'binaries_unavailable'; reason: string }
  | { code: 'adb_not_startable' }
  | { code: 'adb_timeout' }
  | { code: 'adb_failed'; detail: string }
  | { code: 'unknown_device' }
  | { code: 'invalid_input'; field: string }
  | { code: 'device_not_ready' }
  | { code: 'mirror_already_running' }
  | { code: 'mirror_not_running' }
  | { code: 'scrcpy_not_startable' }
  | { code: 'internal' };

export interface DevicesEvent {
  devices: DeviceView[];
  error: AppError | null;
}

export function isAppError(value: unknown): value is AppError {
  return (
    typeof value === 'object' && value !== null && 'code' in value && typeof value.code === 'string'
  );
}

export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>('app_info');
}

export function getBackendStatus(): Promise<BackendStatus> {
  return invoke<BackendStatus>('backend_status');
}

export function listDevices(): Promise<DeviceView[]> {
  return invoke<DeviceView[]>('list_devices');
}

export function refreshDevices(): Promise<DeviceView[]> {
  return invoke<DeviceView[]>('refresh_devices');
}

export function onDevicesChanged(cb: (ev: DevicesEvent) => void): Promise<UnlistenFn> {
  return listen<DevicesEvent>('devices-changed', (e) => {
    cb(e.payload);
  });
}

export function onBackendStatus(cb: (s: BackendStatus) => void): Promise<UnlistenFn> {
  return listen<BackendStatus>('backend-status', (e) => {
    cb(e.payload);
  });
}

export function defaultMirrorOptions(): Promise<MirrorOptions> {
  return invoke<MirrorOptions>('default_mirror_options');
}

export function startMirror(deviceId: string, options: MirrorOptions): Promise<void> {
  return invoke('start_mirror', { deviceId, options });
}

export function stopMirror(deviceId: string): Promise<void> {
  return invoke('stop_mirror', { deviceId });
}

export function getSessions(): Promise<SessionView[]> {
  return invoke<SessionView[]>('sessions');
}

export function onSessionsChanged(cb: (s: SessionView[]) => void): Promise<UnlistenFn> {
  return listen<SessionView[]>('sessions-changed', (e) => {
    cb(e.payload);
  });
}

export function onMirrorEnded(cb: (e: MirrorEndedEvent) => void): Promise<UnlistenFn> {
  return listen<MirrorEndedEvent>('mirror-ended', (e) => {
    cb(e.payload);
  });
}
