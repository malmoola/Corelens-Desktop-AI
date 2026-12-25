import { describe, expect, it } from 'vitest';

import { groupPicked, leftOutGroups, leftOutLine, limitAddresses, notVisited, seedable, SEEDS_MOST, unreachedGroups, withGroupPicked, withSeeds, withSeedsCounted } from './leftOut';
import { readText } from './sourceText.fixture';
import type { LeftOut } from './ipc';

// A run that stopped at its device limit read as an ordinary "Collected
// 500 devices": the reason kept for every address it did not go to was
// shown nowhere.
const left = (over: Partial<LeftOut> = {}): LeftOut => ({
  deviceLimit: 500,
  notFollowed: [
    { address: '192.0.2.201', reason: 'the limit of 500 devices was reached' },
    { address: '192.0.2.202', reason: 'the limit of 500 devices was reached' },
    { address: '192.0.2.40', reason: 'more than 4 hop(s) from a seed' },
    { address: 'PRINTER-EXAMPLE', reason: 'no address to reach it on' },
  ],
  ...over,
});

describe('what a run says about what it did not visit', () => {
  it('says so in one line when the device limit cut it short', () => {
    expect(leftOutLine(left())).toBe('Stopped at the limit of 500 devices: 2 addresses were waiting and were not visited.');
    expect(leftOutLine(left({ notFollowed: [{ address: '192.0.2.201', reason: 'the limit of 500 devices was reached' }] }))).toBe(
      'Stopped at the limit of 500 devices: 1 address was waiting and was not visited.',
    );
  });

  it('says nothing of a limit that was not what ended it', () => {
    expect(leftOutLine(left({ deviceLimit: null }))).toBeNull();
    expect(leftOutLine(undefined)).toBeNull();
    expect(leftOutLine({ deviceLimit: null, notFollowed: [] })).toBeNull();
  });

  it('gives the addresses the limit left waiting, each once, for the next run', () => {
    expect(limitAddresses(left())).toEqual(['192.0.2.201', '192.0.2.202']);
    expect(limitAddresses(left({ deviceLimit: 2000, notFollowed: [
      { address: '192.0.2.9', reason: 'the limit of 2000 devices was reached' },
      { address: '192.0.2.9', reason: 'the limit of 2000 devices was reached' },
      { address: '192.0.2.40', reason: 'more than 4 hop(s) from a seed' },
    ] }))).toEqual(['192.0.2.9']);
    expect(limitAddresses(left({ deviceLimit: null }))).toEqual([]);
    expect(limitAddresses(undefined)).toEqual([]);
  });

  it('lists the addresses by why each was not visited, the largest group first', () => {
    expect(leftOutGroups(left())).toEqual([
      { reason: 'The limit of 500 devices was reached', addresses: ['192.0.2.201', '192.0.2.202'] },
      { reason: 'More than 4 hop(s) from a seed', addresses: ['192.0.2.40'] },
      { reason: 'No address to reach it on', addresses: ['PRINTER-EXAMPLE'] },
    ]);
    expect(leftOutGroups(undefined)).toEqual([]);
  });

  it('counts the network devices, with the hosts beside them, and is only a note where hosts are all there is', () => {
    const host = (address: string) => ({ address, reason: 'outside 127.0.0.0/24', host: true });
    const both = left({ deviceLimit: null, notFollowed: [host('192.0.2.60'), { address: '192.0.2.254', reason: 'outside 127.0.0.0/24' }, host('192.0.2.61')] });
    expect(notVisited(both)).toEqual({ title: '1 address a device named was not visited', onlyHosts: false });
    expect(leftOutGroups(both)).toEqual([
      { reason: 'Outside 127.0.0.0/24', addresses: ['192.0.2.254'] },
      { reason: 'Hosts, which a run does not log in to', addresses: ['192.0.2.60', '192.0.2.61'] },
    ]);
    expect(notVisited(left({ notFollowed: [host('192.0.2.60')] }))).toEqual({ title: '1 host address devices named was not visited', onlyHosts: true });
  });
});

describe('what a run saw and nothing followed', () => {
  const unreached: NonNullable<LeftOut['unreached']> = [
    { address: '192.0.2.7', kind: 'routingNeighbor', detail: 'OSPF', seenOn: 'RTR-A' },
    { address: '192.0.2.30', kind: 'networkVendor', detail: 'Cisco Systems', seenOn: 'RTR-A' },
    { address: '192.0.2.31', kind: 'networkVendor', detail: 'Fortinet', seenOn: 'SW-B' },
    { address: '10.40.0.0/24', kind: 'uncoveredPrefix', detail: 'O', seenOn: 'RTR-A' },
  ];

  it('groups the candidates by why each is one, each with what said so', () => {
    const groups = unreachedGroups(left({ unreached }));
    expect(groups.map((g) => [g.kind, g.items.map((i) => i.address)])).toEqual([
      ['routingNeighbor', ['192.0.2.7']],
      ['networkVendor', ['192.0.2.30', '192.0.2.31']],
      ['uncoveredPrefix', ['10.40.0.0/24']],
    ]);
    expect(groups[0]?.title).toBe('Routing neighbours (1)');
    expect(groups[0]?.items[0]?.note).toBe('Peers with RTR-A over OSPF.');
    expect(groups[1]?.items[0]?.note).toBe('In the tables of RTR-A; its MAC is registered to Cisco Systems. It may be a server or a printer.');
    expect(groups[2]?.items[0]?.note).toBe('Routed by RTR-A (O); no subnet of the run covers it. Sweep it to find what answers there.');
    expect(unreachedGroups(left())).toEqual([]);
    expect(unreachedGroups(undefined)).toEqual([]);
  });

  it('only addresses can be seeds; a network is swept first', () => {
    expect(seedable(unreached)).toEqual(['192.0.2.7', '192.0.2.30', '192.0.2.31']);
  });

  it('adds seeds once, after the ones already typed', () => {
    expect(withSeeds('192.0.2.1\n192.0.2.7', ['192.0.2.7', '192.0.2.30'])).toBe('192.0.2.1\n192.0.2.7\n192.0.2.30');
    expect(withSeeds('', ['192.0.2.30'])).toBe('192.0.2.30');
    expect(withSeeds('192.0.2.1, 192.0.2.2', ['192.0.2.2'])).toBe('192.0.2.1\n192.0.2.2');
  });

  it('never makes the seeds more than a run takes, and counts what it left out', () => {
    expect(withSeedsCounted('192.0.2.1 192.0.2.2', ['192.0.2.2', '192.0.2.3', '192.0.2.4', '192.0.2.5'], 4))
      .toEqual({ text: '192.0.2.1\n192.0.2.2\n192.0.2.3\n192.0.2.4', added: 2, leftOut: 1 });
    expect(withSeedsCounted('192.0.2.1', ['192.0.2.9'], 1)).toEqual({ text: '192.0.2.1', added: 0, leftOut: 1 });
    // A run left with more neighbours queued than a run takes.
    const queued = Array.from({ length: SEEDS_MOST + 1000 }, (_, i) => `10.${(i >> 16) & 255}.${(i >> 8) & 255}.${i & 255}`);
    const got = withSeedsCounted('198.51.100.1', queued);
    expect(got.text.split('\n')).toHaveLength(SEEDS_MOST);
    expect(got).toMatchObject({ added: SEEDS_MOST - 1, leftOut: 1001 });
  });

  it('holds the most seeds to the backend\'s limit on a run', () => {
    const rust = readText(new URL('../../src-tauri/src/collection.rs', import.meta.url));
    const most = /const DEVICES_MOST: usize = ([\d_]+);/.exec(rust)?.[1];
    expect(Number(most?.replace(/_/g, ''))).toBe(SEEDS_MOST);
  });
});

describe('a group of candidates ticked at once', () => {
  const neighbours = ['192.0.2.7', '192.0.2.8', '192.0.2.9'];

  it('says whether all, some or none of the group is ticked', () => {
    expect(groupPicked([], neighbours)).toBe('none');
    expect(groupPicked(['192.0.2.8', '198.51.100.1'], neighbours)).toBe('some');
    expect(groupPicked(['192.0.2.9', '192.0.2.7', '198.51.100.1', '192.0.2.8'], neighbours)).toBe('all');
    // Another group's ticks say nothing of this one.
    expect(groupPicked(['198.51.100.1'], neighbours)).toBe('none');
  });

  it('ticks every address of the group, each once, and leaves the other groups\' ticks', () => {
    expect(withGroupPicked(['198.51.100.1', '192.0.2.8'], neighbours, true)).toEqual(['198.51.100.1', '192.0.2.7', '192.0.2.8', '192.0.2.9']);
  });

  it('unticks every address of the group and no other', () => {
    expect(withGroupPicked(['192.0.2.9', '198.51.100.1', '192.0.2.7'], neighbours, false)).toEqual(['198.51.100.1']);
  });
});
