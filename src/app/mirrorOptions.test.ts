import { describe, expect, it } from 'vitest';
import { formatBitRate, parseBitRateMbps } from './mirrorOptions';

describe('bit rate input', () => {
  it('accepts valid values with dot or comma', () => {
    expect(parseBitRateMbps('8')).toBe(8000);
    expect(parseBitRateMbps('0,5')).toBe(500);
    expect(parseBitRateMbps('12.25')).toBe(12250);
    expect(parseBitRateMbps(' 100 ')).toBe(100000);
  });

  it('rejects out-of-range and malformed values', () => {
    for (const v of ['', '0', '0.4', '101', '-1', 'abc', '1e3', '8 M', '1.234', '08;rm']) {
      expect(parseBitRateMbps(v), v).toBeNull();
    }
  });

  it('formats per language', () => {
    expect(formatBitRate(8000, 'de')).toBe('8');
    expect(formatBitRate(2500, 'de')).toBe('2,5');
    expect(formatBitRate(2500, 'en')).toBe('2.5');
  });
});
