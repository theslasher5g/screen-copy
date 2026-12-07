// Client-side checks for the pairing/connect forms. They mirror the backend
// rules (src-tauri/src/domain/validate.rs); the backend validates again.

const IPV4 = /^(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)(\.(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)){3}$/;

export function isLocalIpv4(ip: string): boolean {
  const s = ip.trim();
  if (!IPV4.test(s)) return false;
  const [a = 0, b = 0] = s.split('.').map(Number);
  return (
    a === 10 ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168) ||
    (a === 169 && b === 254) ||
    (a === 100 && b >= 64 && b <= 127)
  );
}

export function isLocalIpv6(ip: string): boolean {
  const s = ip
    .trim()
    .replace(/^\[|\]$/g, '')
    .toLowerCase();
  if (!/^[0-9a-f:]+$/.test(s) || !s.includes(':')) return false;
  return /^f[cd]/.test(s) || /^fe[89ab]/.test(s);
}

export function isValidHost(ip: string): boolean {
  return isLocalIpv4(ip) || isLocalIpv6(ip);
}

export function parsePort(text: string): number | null {
  const s = text.trim();
  if (!/^\d{1,5}$/.test(s)) return null;
  const n = Number(s);
  return n >= 1024 && n <= 65535 ? n : null;
}

export function isValidCode(text: string): boolean {
  return /^\d{6}$/.test(text.trim());
}

/** Splits "192.168.1.20:37123" or "[fe80::1]:37123" as copied from the phone. */
export function splitHostPort(text: string): { host: string; port: string } | null {
  const s = text.trim();
  const v6 = /^\[([^\]]+)\]:(\d+)$/.exec(s);
  if (v6?.[1] && v6[2]) return { host: v6[1], port: v6[2] };
  const v4 = /^([\d.]+):(\d+)$/.exec(s);
  if (v4?.[1] && v4[2]) return { host: v4[1], port: v4[2] };
  return null;
}
