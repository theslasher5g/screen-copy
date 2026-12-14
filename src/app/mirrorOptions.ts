import type { MirrorOptions } from '../api/backend';

// Same ranges as the backend (src-tauri/src/domain/scrcpy_args.rs). The UI
// checks for convenience; the backend validates again and is authoritative.
export const MAX_SIZE_CHOICES = [1024, 1280, 1600, 1920, 2560] as const;
export const FPS_CHOICES = [30, 60, 90, 120] as const;
export const BIT_RATE_MBPS = { min: 0.5, max: 100 } as const;

export const FALLBACK_OPTIONS: MirrorOptions = {
  maxSize: 1920,
  videoBitRateKbps: 8000,
  maxFps: 60,
  turnScreenOff: false,
  stayAwake: true,
  audio: true,
  inputMode: 'sdk',
  clipboardSync: false,
  alwaysOnTop: false,
  borderless: false,
};

/** Parses a user-entered Mbit/s value (comma or dot) to kbit/s, or null if invalid. */
export function parseBitRateMbps(input: string): number | null {
  const normalized = input.trim().replace(',', '.');
  if (!/^\d{1,3}(\.\d{1,2})?$/.test(normalized)) return null;
  const mbps = Number(normalized);
  if (mbps < BIT_RATE_MBPS.min || mbps > BIT_RATE_MBPS.max) return null;
  return Math.round(mbps * 1000);
}

export function formatBitRate(kbps: number, lang: 'de' | 'en'): string {
  const mbps = kbps / 1000;
  const s = Number.isInteger(mbps) ? String(mbps) : mbps.toFixed(1);
  return lang === 'de' ? s.replace('.', ',') : s;
}
