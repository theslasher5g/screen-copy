import { invoke } from '@tauri-apps/api/core';

// Every backend call goes through typed wrappers here. The frontend never
// passes binary paths or raw command lines; the Rust side validates all input
// again regardless of what the UI checked.

export interface AppInfo {
  version: string;
}

export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>('app_info');
}
