import { describe, expect, it } from 'vitest';

import { leftOutGroups, leftOutLine, seedable, unreachedGroups, withSeeds } from './leftOut';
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

  it('lists the addresses by why each was not visited, the largest group first', () => {
    expect(leftOutGroups(left())).toEqual([
      { reason: 'The limit of 500 devices was reached', addresses: ['192.0.2.201', '192.0.2.202'] },
      { reason: 'More than 4 hop(s) from a seed', addresses: ['192.0.2.40'] },
      { reason: 'No address to reach it on', addresses: ['PRINTER-EXAMPLE'] },
    ]);
    expect(leftOutGroups(undefined)).toEqual([]);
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
});
