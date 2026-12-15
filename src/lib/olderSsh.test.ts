import { describe, expect, it } from 'vitest';

import { forbidOlderSshFromSetting, forbidOlderSshToSetting, olderSshForRun } from './olderSsh';

describe('what a collector run is told about the older SSH algorithms', () => {
  it('names the addresses offered them at once, each once, however they were separated', () => {
    expect(olderSshForRun({ addresses: ' 192.0.2.12, 192.0.2.13\n192.0.2.12 ; sw-old.example.test ', forbidOthers: false })).toEqual({
      legacySshHosts: ['192.0.2.12', '192.0.2.13', 'sw-old.example.test'],
      forbidOlderSsh: false,
    });
  });

  it('allows the second connection unless the tick forbids it', () => {
    expect(olderSshForRun({ addresses: '', forbidOthers: false })).toEqual({ legacySshHosts: [], forbidOlderSsh: false });
    expect(olderSshForRun({ addresses: '', forbidOthers: true })).toEqual({ legacySshHosts: [], forbidOlderSsh: true });
  });

  it('keeps what an earlier run forbade or named when the page adds to it', () => {
    const earlier = { legacySshHosts: ['192.0.2.12'], forbidOlderSsh: true };
    expect(olderSshForRun({ addresses: '192.0.2.13', forbidOthers: false }, earlier)).toEqual({
      legacySshHosts: ['192.0.2.12', '192.0.2.13'],
      forbidOlderSsh: true,
    });
    expect(olderSshForRun({ addresses: '', forbidOthers: true }, { legacySshHosts: [] })).toEqual({ legacySshHosts: [], forbidOlderSsh: true });
  });

  it('is remembered as a setting only when ticked, and off when nothing was kept', () => {
    expect(forbidOlderSshToSetting(true)).toBe('true');
    expect(forbidOlderSshToSetting(false)).toBeNull();
    expect(forbidOlderSshFromSetting('true')).toBe(true);
    expect(forbidOlderSshFromSetting(undefined)).toBe(false);
    expect(forbidOlderSshFromSetting('')).toBe(false);
    expect(forbidOlderSshFromSetting('yes')).toBe(false);
  });
});
