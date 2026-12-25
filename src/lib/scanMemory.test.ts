import { describe, expect, it } from 'vitest';

import {
  DEVICE_LIMIT_DEFAULT,
  DEVICE_LIMITS,
  deviceLimitFromSetting,
  deviceLimitToSetting,
  jumpServerFromSetting,
  jumpServerToSetting,
  loginKindsFromSetting,
  loginKindsToSetting,
  oneOf,
} from './scanMemory';

const OFFERED = ['router', 'switch', 'firewall', 'wireless-controller', 'server'] as const;

describe('what a run may log in to, kept as a setting', () => {
  it('comes back as it was left', () => {
    const kept = loginKindsToSetting(['switch', 'wireless-controller']);
    expect(loginKindsFromSetting(kept, OFFERED)).toEqual(['switch', 'wireless-controller']);
  });

  it('tells none at all from nothing kept', () => {
    expect(loginKindsFromSetting(loginKindsToSetting([]), OFFERED)).toEqual([]);
    expect(loginKindsFromSetting(undefined, OFFERED)).toBeNull();
    expect(loginKindsFromSetting('', OFFERED)).toBeNull();
  });

  it('keeps only kinds the form offers, and nothing from a setting it cannot read', () => {
    expect(loginKindsFromSetting('["switch","toaster"]', OFFERED)).toEqual(['switch']);
    expect(loginKindsFromSetting('not json', OFFERED)).toBeNull();
    expect(loginKindsFromSetting('{"switch":true}', OFFERED)).toBeNull();
  });

  it('takes a kept choice only if it is one of those there are', () => {
    expect(oneOf('classic', ['collector', 'classic'])).toBe('classic');
    expect(oneOf('telnet', ['ssh', 'telnet', 'sshThenTelnet'])).toBe('telnet');
    expect(oneOf('rsh', ['ssh', 'telnet', 'sshThenTelnet'])).toBeNull();
    expect(oneOf(undefined, ['collector', 'classic'])).toBeNull();
  });
});

describe('the most devices one run may visit, kept as a setting', () => {
  it('offers 100 to 5,000 and starts at 500', () => {
    expect([...DEVICE_LIMITS]).toEqual([100, 250, 500, 1000, 2000, 5000]);
    expect(DEVICE_LIMIT_DEFAULT).toBe(500);
  });

  it('keeps nothing for the default and the number otherwise', () => {
    expect(deviceLimitToSetting(500)).toBeNull();
    expect(deviceLimitToSetting(2000)).toBe('2000');
    expect(deviceLimitFromSetting('2000')).toBe(2000);
  });

  it('comes back as the default from nothing kept or a number not offered', () => {
    expect(deviceLimitFromSetting(undefined)).toBe(500);
    expect(deviceLimitFromSetting('')).toBe(500);
    expect(deviceLimitFromSetting('750')).toBe(500);
    expect(deviceLimitFromSetting('50000')).toBe(500);
    expect(deviceLimitFromSetting('many')).toBe(500);
  });
});

describe('the jump server, kept as a setting', () => {
  const chosen = { on: true, host: ' 192.0.2.10 ', port: 2222, credentialId: 'cred-jump', reach: '198.51.100.0/24' };

  it('comes back as it was left, trimmed', () => {
    expect(jumpServerFromSetting(jumpServerToSetting(chosen))).toEqual({ ...chosen, host: '192.0.2.10' });
  });

  it('keeps nothing while nothing about it was given', () => {
    expect(jumpServerToSetting({ on: false, host: ' ', port: 22, reach: '' })).toBeNull();
    expect(jumpServerFromSetting(null)).toBeNull();
  });

  it('keeps an address and a login typed in while it is unticked', () => {
    const kept = jumpServerFromSetting(jumpServerToSetting({ on: false, host: '192.0.2.10', port: 22, credentialId: 'cred-jump', reach: '' }));
    expect(kept).toEqual({ on: false, host: '192.0.2.10', port: 22, credentialId: 'cred-jump', reach: '' });
  });

  it('holds the five fields and nothing else, never a user name or a password', () => {
    const kept = jumpServerToSetting({ ...chosen, ...({ username: 'fake-user', password: 'not-a-real-password' } as object) });
    expect(kept).not.toContain('fake-user');
    expect(kept).not.toContain('not-a-real-password');
    expect(Object.keys(JSON.parse(kept ?? '{}')).sort()).toEqual(['credentialId', 'host', 'on', 'port', 'reach']);
    expect(jumpServerFromSetting('{"on":true,"host":"192.0.2.10","password":"not-a-real-password"}')).toEqual({ on: true, host: '192.0.2.10', port: 22, credentialId: undefined, reach: '' });
  });

  it('reads nothing from a setting it cannot read, and a port out of range as 22', () => {
    expect(jumpServerFromSetting('not json')).toBeNull();
    expect(jumpServerFromSetting('[1,2]')).toBeNull();
    expect(jumpServerFromSetting('{"on":true,"host":"192.0.2.10","port":70000}')?.port).toBe(22);
  });
});
