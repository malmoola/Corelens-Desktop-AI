import { describe, expect, it } from 'vitest';

import { releaseAsk, releaseSaid } from './releaseCheck';
import type { ReleaseChecked } from './ipc';

const device = (vendor: string, model: string, software = '') => ({ label: 'FW1', address: '192.0.2.1', vendor, model, software });

describe('a firewall asked for its newest release', () => {
  it('asks FortiGates and Palo Alto firewalls, and nothing else', () => {
    expect(releaseAsk(device('Fortinet', 'FortiGate-60F', 'v7.6.8'))).toEqual({ target: '192.0.2.1', vendor: 'fortios' });
    expect(releaseAsk(device('Fortinet', 'FG100F'))?.vendor).toBe('fortios');
    expect(releaseAsk(device('Fortinet', ''))?.vendor).toBe('fortios');
    expect(releaseAsk(device('Palo Alto Networks', 'PA-220'))?.vendor).toBe('panos');
    for (const d of [device('Fortinet', 'FortiSwitch-224E'), device('Fortinet', 'FAP231F'), device('Cisco', 'C9300')]) expect(releaseAsk(d)).toBeNull();
  });

  it('says what the device answered, and that there was no answer', () => {
    const c: ReleaseChecked = { device: 'FW1', address: '192.0.2.1', vendor: 'fortios', running: '7.6.8', standing: { kind: 'behind', listed: { maturity: 'mature' } }, newest: '7.6.9', next: null, listAgeS: 10, checkedMs: 1 };
    expect(releaseSaid(c, 'today')).toMatchObject({ text: '7.6.9 (Mature) available', behind: true });
    expect(releaseSaid({ ...c, standing: { kind: 'noAnswer' }, newest: null }, 'today')).toMatchObject({ text: 'No answer', behind: false });
  });
});
