import { describe, expect, it } from 'vitest';

import {
  byAddress, inAddressOrder, parseSweepQuery, sortSweep, SWEEP_DEFAULTS, sweepOptionsFromSetting, sweepOptionsToSetting,
  sweepRowMatches, sweepSubnetsFromSetting, sweepSubnetsToSetting, type SweepCells,
} from './sweepForm';

describe('the ping sweep form, kept with the project', () => {
  it('keeps the subnets as typed, and nothing for none', () => {
    expect(sweepSubnetsToSetting([' 192.0.2.0/24 ', '', '198.51.100.0/25'])).toBe('192.0.2.0/24,198.51.100.0/25');
    expect(sweepSubnetsFromSetting('192.0.2.0/24,198.51.100.0/25')).toEqual(['192.0.2.0/24', '198.51.100.0/25']);
    expect(sweepSubnetsToSetting([])).toBeNull();
    expect(sweepSubnetsFromSetting(undefined)).toBeNull();
    expect(sweepSubnetsFromSetting(' , ')).toBeNull();
  });

  it('keeps nothing for the default options, and comes back as it was left otherwise', () => {
    expect(sweepOptionsToSetting(SWEEP_DEFAULTS)).toBeNull();
    const chosen = { timeoutMs: 4000, concurrency: 16, identify: true, scanPorts: false, ports: '22, 443' };
    expect(sweepOptionsFromSetting(sweepOptionsToSetting(chosen))).toEqual(chosen);
  });

  it('takes only choices the form offers, and the defaults from a setting it cannot read', () => {
    expect(sweepOptionsFromSetting('{"timeoutMs":3,"concurrency":10000,"identify":"yes"}')).toEqual(SWEEP_DEFAULTS);
    expect(sweepOptionsFromSetting('not json')).toEqual(SWEEP_DEFAULTS);
    expect(sweepOptionsFromSetting(null)).toEqual(SWEEP_DEFAULTS);
  });

  it('holds the five options and nothing else', () => {
    const kept = sweepOptionsToSetting({ ...SWEEP_DEFAULTS, ports: '22', ...({ password: 'not-a-real-password' } as object) });
    expect(Object.keys(JSON.parse(kept ?? '{}')).sort()).toEqual(['concurrency', 'identify', 'ports', 'scanPorts', 'timeoutMs']);
    expect(kept).not.toContain('not-a-real-password');
  });
});

const cells = (address: string, over: Partial<SweepCells> = {}): SweepCells => ({
  address, name: '', mac: '', maker: '', model: '', switchPort: '', ports: [], rtt: null, ...over,
});

describe('the sweep table in order', () => {
  it('puts IPv4 addresses in number order, not text order, and anything else after', () => {
    const rows = ['192.0.2.10', '192.0.2.9', 'fe80::1', '192.0.2.100', '10.0.0.1'].map((ip) => ({ ip }));
    expect(inAddressOrder(rows).map((r) => r.ip)).toEqual(['10.0.0.1', '192.0.2.9', '192.0.2.10', '192.0.2.100', 'fe80::1']);
    expect(byAddress('192.0.2.2', '192.0.2.2')).toBe(0);
  });

  it('sorts by a column either way, an empty cell last, ties by address', () => {
    const rows = [
      { ip: '192.0.2.3', c: cells('192.0.2.3', { name: 'beta', rtt: 3, ports: [22] }) },
      { ip: '192.0.2.1', c: cells('192.0.2.1', { name: '', rtt: null, ports: [] }) },
      { ip: '192.0.2.2', c: cells('192.0.2.2', { name: 'alpha', rtt: 0.5, ports: [22, 443] }) },
      { ip: '192.0.2.4', c: cells('192.0.2.4', { name: 'alpha', rtt: 1, ports: [80] }) },
    ];
    const by = (key: Parameters<typeof sortSweep>[1], dir: 1 | -1) => sortSweep(rows, key, dir, (r) => r.c).map((r) => r.ip);
    expect(by('name', 1)).toEqual(['192.0.2.2', '192.0.2.4', '192.0.2.3', '192.0.2.1']);
    expect(by('name', -1)).toEqual(['192.0.2.3', '192.0.2.2', '192.0.2.4', '192.0.2.1']);
    expect(by('rtt', 1)).toEqual(['192.0.2.2', '192.0.2.4', '192.0.2.3', '192.0.2.1']);
    expect(by('ports', -1)).toEqual(['192.0.2.2', '192.0.2.4', '192.0.2.3', '192.0.2.1']);
    expect(by('address', -1)).toEqual(['192.0.2.4', '192.0.2.3', '192.0.2.2', '192.0.2.1']);
  });
});

describe('the sweep table filtered', () => {
  const row = cells('192.0.2.7', { name: 'LAB-SW-01', mac: '00:00:5e:00:53:01', maker: 'Example Networks', ports: [22, 443] });

  it('matches words anywhere and fields by part of their text', () => {
    expect(sweepRowMatches(row, parseSweepQuery('lab-sw'))).toBe(true);
    expect(sweepRowMatches(row, parseSweepQuery('maker:example'))).toBe(true);
    expect(sweepRowMatches(row, parseSweepQuery('vendor:other'))).toBe(false);
    expect(sweepRowMatches(row, parseSweepQuery('address:192.0.2'))).toBe(true);
  });

  it('matches an open port exactly, and excludes with a minus', () => {
    expect(sweepRowMatches(row, parseSweepQuery('port:22'))).toBe(true);
    expect(sweepRowMatches(row, parseSweepQuery('port:2'))).toBe(false);
    expect(sweepRowMatches(row, parseSweepQuery('-port:443'))).toBe(false);
    expect(sweepRowMatches(row, parseSweepQuery(''))).toBe(true);
  });
});
