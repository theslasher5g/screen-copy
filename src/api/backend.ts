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
  | { kind: 'io'; file: string }
  | { kind: 'path_too_old'; program: string; found: string; required: string };

export type Triple = [number, number, number];

export type BinarySource = 'bundled' | 'path';

export interface PathConfirmation {
  state: 'needs_path_confirmation';
  adbPath: string;
  adbSha256: string;
  scrcpyPath: string;
  scrcpySha256: string;
  /** Different files had been confirmed before (e.g. after an update). */
  changed: boolean;
}

export type BackendStatus =
  | { state: 'initializing' }
  | { state: 'unavailable'; error: BinaryError }
  | PathConfirmation
  | {
      state: 'ready';
      scrcpyVersion: string;
      adbVersion: { protocol: Triple; platformTools: Triple | null } | null;
      source: BinarySource;
    };

export type KeystoreStatus = 'checking' | 'available' | 'unavailable';
export type Language = 'de' | 'en';
export type BuiltinProfileId = 'fast' | 'best' | 'battery';

export interface CustomProfile {
  id: string;
  name: string;
  options: MirrorOptions;
}

export interface Settings {
  version: number;
  language: Language | null;
  activeProfile: string | null;
  lastOptions: MirrorOptions;
  profiles: CustomProfile[];
  pathBinaries: {
    adb: { path: string; sha256: string };
    scrcpy: { path: string; sha256: string };
  } | null;
  sessionLimitMinutes: number;
  idleMinutes: number;
  hotkey: string | null;
  closeToTray: boolean;
  startInTray: boolean;
  mirrorOnStart: boolean;
}

export type HotkeyStatus = 'off' | 'active' | 'failed';

export type SessionNotice =
  | { kind: 'warning'; deviceId: string; secondsLeft: number }
  | { kind: 'limit_reached'; deviceId: string }
  | { kind: 'idle_disconnected' };

export type AuditEvent =
  | 'app_start'
  | 'app_exit'
  | 'pair_ok'
  | 'pair_failed'
  | 'connected'
  | 'connect_failed'
  | 'disconnected'
  | 'mirror_start'
  | 'mirror_stop'
  | 'mirror_window_closed'
  | 'device_lost'
  | 'mirror_failed'
  | 'reconnect_ok'
  | 'reconnect_gave_up'
  | 'session_limit'
  | 'session_extended'
  | 'idle_disconnect'
  | 'keystore_unavailable'
  | 'path_binaries_trusted'
  | 'path_binaries_revoked';

export interface AuditEntry {
  ts: string;
  event: AuditEvent;
  device?: string;
  model?: string;
}

export interface AuditView {
  entries: AuditEntry[];
  enabled: boolean;
  dir: string | null;
  stableIds: boolean;
  sessionLimits: { sessionMinutes: [number, number]; idleMinutes: [number, number] };
}

export type SettingsNotice =
  | { kind: 'corrupt'; backedUp: boolean }
  | { kind: 'too_new' }
  | { kind: 'invalid_fields'; fields: string[] }
  | { kind: 'migrated'; from: number };

export interface SettingsView {
  settings: Settings;
  builtins: { id: BuiltinProfileId; options: MirrorOptions }[];
  persistent: boolean;
  notice: SettingsNotice | null;
}

export type InputMode = 'sdk' | 'uhid';

export interface MirrorOptions {
  maxSize: number | null;
  videoBitRateKbps: number;
  maxFps: number | null;
  turnScreenOff: boolean;
  stayAwake: boolean;
  audio: boolean;
  inputMode: InputMode;
  clipboardSync: boolean;
  alwaysOnTop: boolean;
  borderless: boolean;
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
  | { code: 'pairing_failed'; kind: PairFailure }
  | { code: 'connect_failed'; kind: ConnectFailure }
  | { code: 'not_wireless' }
  | { code: 'settings_not_saved' }
  | { code: 'path_binary_changed' }
  | { code: 'path_binary_too_old'; program: string; found: string; required: string }
  | { code: 'nothing_to_confirm' }
  | { code: 'internal' };

export type PairFailure = 'wrong_code' | 'unreachable' | 'unknown';
export type ConnectFailure = 'refused' | 'unreachable' | 'not_paired' | 'unknown';

export interface PairResult {
  connected: boolean;
}

export interface DiscoveredView {
  id: string;
  kind: 'pairing' | 'connect';
  hint: string;
}

export interface RecentView {
  id: string;
  name: string | null;
  hint: string;
  lastUsed: number;
}

export type ReconnectEvent =
  | { kind: 'retrying'; deviceId: string; nextAttempt: number }
  | { kind: 'reconnected'; deviceId: string }
  | { kind: 'exhausted'; deviceId: string };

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

export function startMirror(
  deviceId: string,
  options: MirrorOptions,
  profile: string | null,
): Promise<void> {
  return invoke('start_mirror', { deviceId, options, profile });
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

// Wireless debugging. The pairing code is sent once and never stored by the UI.
export function pairDevice(host: string, port: number, code: string): Promise<PairResult> {
  return invoke<PairResult>('pair_device', { host, port, code });
}

export function pairDiscovered(serviceId: string, code: string): Promise<PairResult> {
  return invoke<PairResult>('pair_discovered', { serviceId, code });
}

export function connectDevice(host: string, port: number): Promise<void> {
  return invoke('connect_device', { host, port });
}

export function connectDiscovered(serviceId: string): Promise<void> {
  return invoke('connect_discovered', { serviceId });
}

export function discoverDevices(): Promise<DiscoveredView[]> {
  return invoke<DiscoveredView[]>('discover_devices');
}

export function disconnectDevice(deviceId: string): Promise<void> {
  return invoke('disconnect_device', { deviceId });
}

export function recentDevices(): Promise<RecentView[]> {
  return invoke<RecentView[]>('recent_devices');
}

export function connectRecent(recentId: string): Promise<void> {
  return invoke('connect_recent', { recentId });
}

export function forgetRecent(recentId: string): Promise<void> {
  return invoke('forget_recent', { recentId });
}

export function onReconnect(cb: (e: ReconnectEvent) => void): Promise<UnlistenFn> {
  return listen<ReconnectEvent>('reconnect', (e) => {
    cb(e.payload);
  });
}

// Settings and profiles. The backend validates and stores them; the UI only
// displays the returned state.
export function getSettings(): Promise<SettingsView> {
  return invoke<SettingsView>('get_settings');
}

export function setLanguage(language: Language | null): Promise<SettingsView> {
  return invoke<SettingsView>('set_language', { language });
}

export function setMirrorSelection(
  profile: string | null,
  options: MirrorOptions,
): Promise<SettingsView> {
  return invoke<SettingsView>('set_mirror_selection', { profile, options });
}

export function saveProfile(
  name: string,
  options: MirrorOptions,
): Promise<{ view: SettingsView; profile: CustomProfile }> {
  return invoke('save_profile', { name, options });
}

export function deleteProfile(profileId: string): Promise<SettingsView> {
  return invoke<SettingsView>('delete_profile', { profileId });
}

export function getKeystoreStatus(): Promise<KeystoreStatus> {
  return invoke<KeystoreStatus>('keystore_status');
}

export function onKeystoreStatus(cb: (s: KeystoreStatus) => void): Promise<UnlistenFn> {
  return listen<KeystoreStatus>('keystore-status', (e) => {
    cb(e.payload);
  });
}

/** Sends back the hashes that were shown, so only those exact files are trusted. */
export function confirmPathBinaries(adbSha256: string, scrcpySha256: string): Promise<void> {
  return invoke('confirm_path_binaries', { adbSha256, scrcpySha256 });
}

export function revokePathBinaries(): Promise<SettingsView> {
  return invoke<SettingsView>('revoke_path_binaries');
}

// Sessions, hotkey, tray, audit log.
export function touchActivity(): Promise<void> {
  return invoke('touch_activity');
}

export function extendSession(deviceId: string): Promise<void> {
  return invoke('extend_session', { deviceId });
}

export function setLimits(sessionMinutes: number, idleMinutes: number): Promise<SettingsView> {
  return invoke<SettingsView>('set_limits', { sessionMinutes, idleMinutes });
}

export function setCloseToTray(enabled: boolean): Promise<SettingsView> {
  return invoke<SettingsView>('set_close_to_tray', { enabled });
}

export function setStartup(startInTray: boolean, mirrorOnStart: boolean): Promise<SettingsView> {
  return invoke<SettingsView>('set_startup', { startInTray, mirrorOnStart });
}

export function setHotkey(
  hotkey: string | null,
): Promise<{ view: SettingsView; status: HotkeyStatus }> {
  return invoke('set_hotkey', { hotkey });
}

export function getHotkeyStatus(): Promise<HotkeyStatus> {
  return invoke<HotkeyStatus>('hotkey_status');
}

export function onHotkeyStatus(cb: (s: HotkeyStatus) => void): Promise<UnlistenFn> {
  return listen<HotkeyStatus>('hotkey-status', (e) => {
    cb(e.payload);
  });
}

export function onSessionNotice(cb: (n: SessionNotice) => void): Promise<UnlistenFn> {
  return listen<SessionNotice>('session-notice', (e) => {
    cb(e.payload);
  });
}

/** Tells the backend which language the UI shows (for the tray menu). */
export function setUiLanguage(language: Language): Promise<void> {
  return invoke('set_ui_language', { language });
}

export function auditRecent(limit?: number): Promise<AuditView> {
  return invoke<AuditView>('audit_recent', { limit });
}

// Diagnostics.
export type DiagSeverity = 'ok' | 'warn' | 'fail';

export type FindingCode =
  | 'binaries_initializing'
  | 'binaries_unavailable'
  | 'binaries_need_confirmation'
  | 'binaries_bundled'
  | 'binaries_path'
  | 'adb_version_ok'
  | 'adb_version_too_old'
  | 'adb_version_unknown'
  | 'no_device'
  | 'no_device_windows_driver'
  | 'device_ready'
  | 'device_unauthorized'
  | 'device_offline'
  | 'device_no_permissions'
  | 'device_other'
  | 'udev_ok'
  | 'udev_missing'
  | 'udev_not_detected'
  | 'keystore_ok'
  | 'keystore_checking'
  | 'keystore_unavailable'
  | 'hotkey_failed';

export interface Finding {
  code: FindingCode;
  version?: string;
  found?: string;
  required?: string;
  count?: number;
}

export interface DiagCheck {
  severity: DiagSeverity;
  finding: Finding;
}

export interface DiagnosticsReport {
  checks: DiagCheck[];
}

export function runDiagnostics(): Promise<DiagnosticsReport> {
  return invoke<DiagnosticsReport>('run_diagnostics');
}
