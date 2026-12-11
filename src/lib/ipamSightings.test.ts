import { describe, expect, it } from 'vitest';

import type { IpamEntry } from './ipam';
import type { IngestCandidate } from './ipamIngest';
import { reconcile, sameMac, type ObservedRun } from './ipamSightings';

/** Documentation addresses and invented MACs only. */
const DAY = 86_400_000;

const seen = (address: string, mac?: string, seenOn = 'LAB-SW1 Gi0/1'): IngestCandidate => ({
  address, label: address, seenOn, isDeviceItself: false, ...(mac ? { mac } : {}),
});

const run = (id: string, at: number, sightings: IngestCandidate[], more: Partial<ObservedRun> = {}): ObservedRun => ({
  id, at, kind: 'crawl', complete: true, sightings, ...more,
});

const entry = (address: string, more: Partial<IpamEntry> = {}): IpamEntry =>
  ({ id: `e-${address}`, address, label: `typed ${address}`, kind: 'in-use', ...more }) as IpamEntry;

describe('when each address was last seen', () => {
  it('is the newest kept run that heard it, worked out from the runs and never stored', () => {
    const r = reconcile([], [
      run('old', 1 * DAY, [seen('192.0.2.10'), seen('192.0.2.11')]),
      run('new', 5 * DAY, [seen('192.0.2.10', '00:00:5e:00:53:10', 'LAB-SW2 Gi0/2')], { kind: 'sweep', subnets: ['192.0.2.0/24'] }),
    ]);
    expect(r.lastSeen.get('192.0.2.10')).toMatchObject({ runId: 'new', at: 5 * DAY, kind: 'sweep', mac: '00:00:5e:00:53:10' });
    expect(r.lastSeen.get('192.0.2.11')).toMatchObject({ runId: 'old', at: 1 * DAY });
    expect(r.lastSeen.has('192.0.2.12')).toBe(false);
    expect(r.runsRead).toBe(2);
  });

  it('skips what the register cannot hold', () => {
    const r = reconcile([], [run('a', 1, [seen('2001:db8::1'), seen('not an address')])]);
    expect(r.lastSeen.size).toBe(0);
  });
});

describe('a held address seen with a different MAC', () => {
  it('is reported against the newest run that saw a MAC on it', () => {
    const r = reconcile(
      [entry('192.0.2.20', { mac: '00-00-5E-00-53-20', kind: 'reserved' })],
      [
        run('old', 1, [seen('192.0.2.20', '00:00:5e:00:53:20')]),
        run('new', 2, [seen('192.0.2.20', '00:00:5e:00:53:99', 'LAB-SW1 Gi0/20')]),
      ],
    );
    expect(r.macMismatches).toEqual([
      expect.objectContaining({
        address: '192.0.2.20', entryId: 'e-192.0.2.20', expected: '00-00-5E-00-53-20',
        seen: '00:00:5e:00:53:99', runId: 'new', seenOn: 'LAB-SW1 Gi0/20',
      }),
    ]);
  });

  it('is not reported when the MAC is the same written another way', () => {
    const r = reconcile(
      [entry('192.0.2.21', { mac: '0000.5e00.5321' })],
      [run('a', 1, [seen('192.0.2.21', '00:00:5E:00:53:21')])],
    );
    expect(r.macMismatches).toEqual([]);
    expect(sameMac('0000.5e00.5321', '00-00-5e-00-53-21')).toBe(true);
    expect(sameMac('0000.5e00.5321', '00-00-5e-00-53-22')).toBe(false);
  });

  it('is not reported for a sighting that carried no MAC, or an entry that names none', () => {
    const r = reconcile(
      [entry('192.0.2.22', { mac: '00:00:5e:00:53:22' }), entry('192.0.2.23')],
      [run('a', 1, [seen('192.0.2.22'), seen('192.0.2.23', '00:00:5e:00:53:77')])],
    );
    expect(r.macMismatches).toEqual([]);
  });
});

describe('two MACs on one address in one run', () => {
  it('is reported once, for the newest run it happened in', () => {
    const r = reconcile([], [
      run('old', 1, [seen('192.0.2.30', '00:00:5e:00:53:30', 'LAB-SW1 Gi0/3'), seen('192.0.2.30', '00:00:5e:00:53:31', 'LAB-SW2 Gi0/4')]),
      run('new', 2, [seen('192.0.2.30', '00:00:5e:00:53:30', 'LAB-SW1 Gi0/3'), seen('192.0.2.30', '00:00:5e:00:53:32', 'LAB-SW3 Gi0/5')]),
    ]);
    expect(r.twoMacs).toEqual([
      {
        address: '192.0.2.30', runId: 'new', at: 2,
        macs: ['00:00:5e:00:53:30', '00:00:5e:00:53:32'],
        seenOn: ['LAB-SW1 Gi0/3', 'LAB-SW3 Gi0/5'],
      },
    ]);
  });

  it('is not two MACs when one MAC is seen twice in different spellings', () => {
    const r = reconcile([], [run('a', 1, [seen('192.0.2.31', '00:00:5e:00:53:31'), seen('192.0.2.31', '00-00-5E-00-53-31')])]);
    expect(r.twoMacs).toEqual([]);
  });

  it('a held MAC that is one of the two is the two-MAC fault, not a mismatch', () => {
    const r = reconcile(
      [entry('192.0.2.32', { mac: '00:00:5e:00:53:32' })],
      [run('a', 1, [seen('192.0.2.32', '00:00:5e:00:53:32'), seen('192.0.2.32', '00:00:5e:00:53:33')])],
    );
    expect(r.twoMacs).toHaveLength(1);
    expect(r.macMismatches).toEqual([]);
  });
});

describe('held addresses not seen in the last runs', () => {
  const sweep = (id: string, at: number, hosts: string[], more: Partial<ObservedRun> = {}) =>
    run(id, at, hosts.map((h) => seen(h)), { kind: 'sweep', subnets: ['192.0.2.0/24'], ...more });

  it('reports an address no one of the newest N runs that covered it heard', () => {
    const r = reconcile([entry('192.0.2.50'), entry('192.0.2.51')], [
      sweep('s1', 1, ['192.0.2.50', '192.0.2.51']),
      sweep('s2', 2, ['192.0.2.51']),
      sweep('s3', 3, ['192.0.2.51']),
      sweep('s4', 4, ['192.0.2.51']),
    ], { quietAfter: 3 });
    expect(r.quiet).toEqual([
      expect.objectContaining({ address: '192.0.2.50', entryId: 'e-192.0.2.50', runs: 3, lastSeen: expect.objectContaining({ runId: 's1' }) }),
    ]);
  });

  it('says nothing until there are N runs that covered the address', () => {
    const r = reconcile([entry('192.0.2.50')], [sweep('s1', 1, []), sweep('s2', 2, [])], { quietAfter: 3 });
    expect(r.quiet).toEqual([]);
  });

  it('does not count a run that could not have heard it', () => {
    const elsewhere = { subnets: ['198.51.100.0/24'] };
    const r = reconcile([entry('192.0.2.50')], [
      sweep('s1', 1, []), sweep('s2', 2, [], elsewhere), sweep('s3', 3, [], elsewhere), sweep('s4', 4, [], elsewhere),
    ], { quietAfter: 3 });
    expect(r.quiet).toEqual([]);
  });

  it('does not count a stopped run, which says what it heard but not what was silent', () => {
    const r = reconcile([entry('192.0.2.50')], [
      sweep('s1', 1, []), sweep('s2', 2, [], { complete: false }), sweep('s3', 3, []),
    ], { quietAfter: 3 });
    expect(r.quiet).toEqual([]);
  });

  it('counts a crawl as covering a subnet it heard something in, and only then', () => {
    const subnets = ['192.0.2.0/24', '198.51.100.0/24'];
    const heardInSubnet = [run('c1', 1, [seen('192.0.2.1')]), run('c2', 2, [seen('192.0.2.1')])];
    expect(reconcile([entry('192.0.2.50')], heardInSubnet, { quietAfter: 2, subnets }).quiet).toHaveLength(1);
    const heardElsewhere = [run('c1', 1, [seen('198.51.100.1')]), run('c2', 2, [seen('198.51.100.1')])];
    expect(reconcile([entry('192.0.2.50')], heardElsewhere, { quietAfter: 2, subnets }).quiet).toEqual([]);
  });

  it('never judges an excluded address, and is a report that changes nothing', () => {
    const entries = [entry('192.0.2.50', { kind: 'excluded' }), entry('192.0.2.52', { kind: 'reserved' })];
    const before = JSON.stringify(entries);
    const r = reconcile(entries, [sweep('s1', 1, []), sweep('s2', 2, [])], { quietAfter: 2 });
    expect(r.quiet.map((q) => q.address)).toEqual(['192.0.2.52']);
    expect(r.quiet[0]!.lastSeen).toBeNull();
    expect(JSON.stringify(entries)).toBe(before);
  });
});
