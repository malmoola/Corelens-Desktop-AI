import { describe, expect, it } from 'vitest';

import type { Row } from './crawlRun';
import { howLabel, nextResultSort, resultCell, resultMatches, sortResultRows } from './resultRows';

const row = (name: string, patch: Partial<Row> = {}): Row => ({
  key: name, name, address: '192.0.2.1', probeTarget: '192.0.2.1', klass: 'switch', platform: null, reached: true, via: 'ssh', picked: true, ...patch,
});
const names = (rows: readonly Row[]) => rows.map((r) => r.name);

describe('the order of the results table', () => {
  // The order the run met them in: the seed, then what it named.
  const met = [
    row('edge-b', { probeTarget: '192.0.2.10', klass: 'router', platform: 'Model 20', via: 'ssh' }),
    row('Access-a', { probeTarget: '192.0.2.9', klass: 'switch', platform: 'model 3', via: null, reached: false }),
    row('core-c', { probeTarget: '', klass: 'firewall', platform: null, via: 'snmp' }),
    row('access-d', { probeTarget: '192.0.2.100', klass: 'switch', platform: 'Model 3', via: 'reported' }),
  ];

  it('is the run\'s own until a heading is pressed', () => {
    expect(sortResultRows(met, null)).toBe(met);
  });

  it('is by name without regard to case, either way', () => {
    expect(names(sortResultRows(met, { key: 'name', dir: 1 }))).toEqual(['Access-a', 'access-d', 'core-c', 'edge-b']);
    expect(names(sortResultRows(met, { key: 'name', dir: -1 }))).toEqual(['edge-b', 'core-c', 'access-d', 'Access-a']);
  });

  it('is by address as an address, not as text', () => {
    // As text 192.0.2.10 and 192.0.2.100 would come before 192.0.2.9.
    expect(names(sortResultRows(met, { key: 'address', dir: 1 }))).toEqual(['Access-a', 'edge-b', 'access-d', 'core-c']);
  });

  it('keeps a row with nothing in the column last, whichever way it is sorted', () => {
    expect(names(sortResultRows(met, { key: 'address', dir: -1 })).at(-1)).toBe('core-c');
    expect(names(sortResultRows(met, { key: 'platform', dir: 1 })).at(-1)).toBe('core-c');
    expect(names(sortResultRows(met, { key: 'platform', dir: -1 })).at(-1)).toBe('core-c');
  });

  it('keeps rows that tie in the run\'s order', () => {
    // Both switches, and both "Model 3" without regard to case.
    expect(names(sortResultRows(met, { key: 'platform', dir: 1 }))).toEqual(['Access-a', 'access-d', 'edge-b', 'core-c']);
    expect(names(sortResultRows(met, { key: 'kind', dir: 1 }))).toEqual(['core-c', 'edge-b', 'Access-a', 'access-d']);
    expect(names(sortResultRows(met, { key: 'kind', dir: -1 }))).toEqual(['Access-a', 'access-d', 'edge-b', 'core-c']);
  });

  it('is by what the How column says, which is what is read', () => {
    const sorted = sortResultRows(met, { key: 'how', dir: 1 });
    expect(sorted.map(howLabel)).toEqual([...met.map(howLabel)].sort((a, b) => a.localeCompare(b)));
  });

  it('does not reorder the list it was given', () => {
    const before = names(met);
    sortResultRows(met, { key: 'name', dir: 1 });
    expect(names(met)).toEqual(before);
  });

  it('reads an address that is not four numbers as text', () => {
    const rows = [row('b', { probeTarget: 'host-b.example.net' }), row('a', { probeTarget: '192.0.2.5' }), row('c', { probeTarget: 'host-a.example.net' })];
    expect(names(sortResultRows(rows, { key: 'address', dir: 1 }))).toEqual(['a', 'c', 'b']);
  });
});

describe('a press on a heading', () => {
  it('sorts by that column ascending, then descending, then gives the run\'s order back', () => {
    const first = nextResultSort(null, 'name');
    expect(first).toEqual({ key: 'name', dir: 1 });
    const second = nextResultSort(first, 'name');
    expect(second).toEqual({ key: 'name', dir: -1 });
    expect(nextResultSort(second, 'name')).toBeNull();
  });

  it('on another heading starts that column ascending', () => {
    expect(nextResultSort({ key: 'name', dir: -1 }, 'address')).toEqual({ key: 'address', dir: 1 });
  });
});

describe('what a cell says', () => {
  it('is the probe address under Probe address, and nothing where there is none', () => {
    expect(resultCell(row('a', { address: '192.0.2.7', probeTarget: '192.0.2.8' }), 'address')).toBe('192.0.2.8');
    expect(resultCell(row('a', { probeTarget: '' }), 'address')).toBe('');
  });

  it('is the platform as the Platform column names it, which is what its heading sorts by', () => {
    expect(resultCell(row('a', { platform: 'cisco_ios' }), 'platform')).toBe('Cisco IOS / IOS-XE');
    expect(resultCell(row('a', { platform: 'Model 20' }), 'platform')).toBe('Model 20');
    expect(resultCell(row('a', { platform: null }), 'platform')).toBe('');
    // As they are read: Cisco IOS / IOS-XE, Juniper Junos, Linux and
    // Proxmox. By what they are kept as it would be cisco_ios, hosts,
    // juniper_junos, and the column would look out of order.
    const met = [row('one', { platform: 'hosts' }), row('two', { platform: 'juniper_junos' }), row('three', { platform: 'cisco_ios' })];
    expect(names(sortResultRows(met, { key: 'platform', dir: 1 }))).toEqual(['three', 'two', 'one']);
    expect(names(sortResultRows(met, { key: 'platform', dir: -1 }))).toEqual(['one', 'two', 'three']);
  });

  it('says how the device answered, one wording a way', () => {
    const said = (['ssh', 'snmp', 'reported', 'route', null] as const).map((via) => howLabel({ via }));
    expect(said[0]).toBe('Logged in');
    expect(said[4]).toBe('Seen by a neighbour');
    expect(new Set(said).size).toBe(5);
  });
});

describe('the filter over the results', () => {
  const sw = row('core-example-1', { address: '192.0.2.7', probeTarget: '192.0.2.8', platform: 'cisco_ios' });
  it('finds a row by its name, its address or its platform as the column shows it', () => {
    expect(resultMatches(sw, 'CORE-ex')).toBe(true);
    expect(resultMatches(sw, '192.0.2.7')).toBe(true);
    // What the Platform column says, and what is read there is what is typed.
    expect(resultMatches(sw, 'Cisco IOS')).toBe(true);
    expect(resultMatches(sw, 'ios-xe')).toBe(true);
    // The id still finds it, for whoever knows it.
    expect(resultMatches(sw, 'cisco_ios')).toBe(true);
    expect(resultMatches(sw, 'juniper')).toBe(false);
  });
  it('lets every row through while nothing is typed, and reads a platform that has no name of its own as it came', () => {
    expect(resultMatches(sw, '  ')).toBe(true);
    expect(resultMatches(row('a', { platform: 'Model 20' }), 'model 2')).toBe(true);
    expect(resultMatches(row('a', { platform: null }), 'model')).toBe(false);
  });
});
