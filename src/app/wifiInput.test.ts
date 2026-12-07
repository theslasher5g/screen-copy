import { describe, expect, it } from 'vitest';
import { isValidCode, isValidHost, parsePort, splitHostPort } from './wifiInput';

describe('wifi input validation', () => {
  it('accepts local network addresses', () => {
    for (const ip of [
      '192.168.1.20',
      '10.0.0.5',
      '172.16.0.1',
      '169.254.1.1',
      '100.64.0.1',
      'fe80::1',
      '[fd00::2]',
    ]) {
      expect(isValidHost(ip), ip).toBe(true);
    }
  });

  it('rejects public, loopback and malformed addresses', () => {
    for (const ip of [
      '8.8.8.8',
      '127.0.0.1',
      '172.32.0.1',
      '192.168.1',
      '192.168.1.256',
      '2001:db8::1',
      'phone.local',
      '1.2.3.4;id',
      '',
    ]) {
      expect(isValidHost(ip), ip).toBe(false);
    }
  });

  it('validates ports and codes', () => {
    expect(parsePort('37123')).toBe(37123);
    expect(parsePort('80')).toBeNull();
    expect(parsePort('70000')).toBeNull();
    expect(parsePort('12a')).toBeNull();
    expect(isValidCode('123456')).toBe(true);
    expect(isValidCode('12345')).toBe(false);
    expect(isValidCode('12345a')).toBe(false);
  });

  it('splits host:port as shown on the phone', () => {
    expect(splitHostPort('192.168.1.20:37123')).toEqual({ host: '192.168.1.20', port: '37123' });
    expect(splitHostPort('[fe80::1]:40000')).toEqual({ host: 'fe80::1', port: '40000' });
    expect(splitHostPort('nonsense')).toBeNull();
  });
});
