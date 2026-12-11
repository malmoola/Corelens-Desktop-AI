import { describe, expect, it } from 'vitest';

import { compareSweeps, previousSweep, sameSubnets, sweepChangesCsv } from './sweepCompare';

/** Documentation addresses and invented MACs only. */
const host = (ip: string, mac: string | null = null, hostname: string | null = null) => ({ ip, mac, hostname, vendor: null });

describe('comparing a sweep with the one before it', () => {
  it('lists what is new, what is gone and what answers with another MAC, in address order', () => {
    const rows = compareSweeps(
      [host('192.0.2.10', '00:00:5e:00:53:10'), host('192.0.2.9', null, 'GONE-PC'), host('192.0.2.30', '00:00:5e:00:53:30')],
      [host('192.0.2.10', '00-00-5E-00-53-10'), host('192.0.2.30', '00:00:5e:00:53:99', 'SWAPPED'), host('192.0.2.100', null, 'NEW-PC')],
    );
    expect(rows).toEqual([
      { ip: '192.0.2.9', change: 'gone', hostname: 'GONE-PC' },
      { ip: '192.0.2.30', change: 'mac-changed', macBefore: '00:00:5e:00:53:30', macAfter: '00:00:5e:00:53:99', hostname: 'SWAPPED' },
      { ip: '192.0.2.100', change: 'new', hostname: 'NEW-PC' },
    ]);
  });

  it('does not call a MAC changed when one side could not see it', () => {
    expect(compareSweeps([host('192.0.2.10', '00:00:5e:00:53:10')], [host('192.0.2.10', null)])).toEqual([]);
  });

  it('writes the rows as CSV', () => {
    const csv = sweepChangesCsv([
      { ip: '192.0.2.30', change: 'mac-changed', macBefore: '00:00:5e:00:53:30', macAfter: '00:00:5e:00:53:99', hostname: 'A, B' },
    ]);
    const lines = csv.trim().split(/\r?\n/);
    expect(lines[0]).toBe('Address,Change,MAC before,MAC after,Name');
    expect(lines[1]).toBe('192.0.2.30,MAC changed,00:00:5e:00:53:30,00:00:5e:00:53:99,"A, B"');
  });
});

describe('which sweep came before', () => {
  const runs = [
    { id: 's4', takenAt: 4, subnets: ['192.0.2.0/24'], complete: true },
    { id: 's3', takenAt: 3, subnets: ['198.51.100.0/24'], complete: true },
    { id: 's2', takenAt: 2, subnets: ['192.0.2.7/24'], complete: false },
    { id: 's1', takenAt: 1, subnets: ['192.0.2.0/24'], complete: true },
  ];

  it('is the newest earlier complete sweep of the same subnets', () => {
    expect(previousSweep(runs, runs[0]!)?.id).toBe('s1');
    expect(previousSweep(runs, runs[3]!)).toBeNull();
    expect(previousSweep(runs, runs[1]!)).toBeNull();
  });

  it('matches subnets as a set, however they were typed', () => {
    expect(sameSubnets(['192.0.2.0/24', '198.51.100.0/24'], ['198.51.100.9/24', '192.0.2.0/24'])).toBe(true);
    expect(sameSubnets(['192.0.2.0/24'], ['192.0.2.0/24', '198.51.100.0/24'])).toBe(false);
    expect(sameSubnets(['192.0.2.0/24'], ['192.0.2.0/25'])).toBe(false);
  });
});
