import { describe, expect, it } from 'vitest';

import { inventoryChanges } from './inventoryChanges';
import { protocolOf, waysOf } from './routeWords';
import { portKey } from './shortInterface';
import type { DeviceInventory } from '../types/domain';

describe('a route two engines write differently', () => {
  const reading = (routes: { prefix: string; protocol: string; nextHops?: string[]; interface?: string }[]): DeviceInventory => ({ collectedAt: 1, ports: [], vlans: [], spanningTree: [], routes: routes.map((r) => ({ family: 4 as const, nextHops: [], ...r })) });

  it('is one protocol by its kind of route, its process and its name', () => {
    expect(['O_ASE2', 'ospf-UNDERLAY', 'OSPF'].map((protocol) => protocolOf({ protocol, nextHops: [] }))).toEqual(['ospf', 'ospf', 'ospf']);
    expect(['local, direct', 'Direct', 'local', 'connected'].map((protocol) => protocolOf({ protocol, nextHops: [] }))).toEqual(Array(4).fill('connected'));
    expect(protocolOf({ protocol: 'other', nextHops: [] })).toBeUndefined();
    expect(waysOf({ protocol: 'connected', nextHops: ['127.0.0.1'], interface: 'InLoop0' })).toEqual([{ key: 'inloop0', shown: 'InLoop0' }]);
  });

  it('is no change, and one that goes another way is', () => {
    const earlier = reading([
      { prefix: '192.0.2.0/24', protocol: 'connected', nextHops: ['192.0.2.1'], interface: 'Vlan-interface99' },
      { prefix: '0.0.0.0/0', protocol: 'O_ASE2', nextHops: ['198.51.100.2'], interface: 'Vlan100' },
      { prefix: '198.51.100.0/30', protocol: 'ospf', interface: 'Vlan100' },
    ]);
    const now = reading([
      { prefix: '192.0.2.0/24', protocol: 'local', interface: 'Vlan99' },
      { prefix: '0.0.0.0/0', protocol: 'ospf', nextHops: ['198.51.100.2'], interface: 'Vlan100' },
      // Learned by OSPF as well, and not by it that it was chosen.
      { prefix: '198.51.100.0/30', protocol: 'connected', interface: 'Vlan100' },
      { prefix: '198.51.100.0/30', protocol: 'ospf', interface: 'Vlan100' },
    ]);
    expect(inventoryChanges(earlier, now)).toEqual([]);
    const moved = reading([...now.routes.slice(0, 1), { prefix: '0.0.0.0/0', protocol: 'static', nextHops: ['198.51.100.6'] }, ...now.routes.slice(2)]);
    expect(inventoryChanges(earlier, moved)).toEqual(['Route 0.0.0.0/0: next hop 198.51.100.2 → 198.51.100.6']);
  });

  it('is on one port however the port is written', () => {
    for (const [a, b] of [['Ten-GigabitEthernet1/0/1', 'XGE1/0/1'], ['XGigabitEthernet0/0/1', 'XGE0/0/1'], ['GE1/0/1', 'GigabitEthernet1/0/1'], ['Bridge-Aggregation1', 'BAGG1'], ['Vlan-interface100', 'Vlan100'], ['Vlanif100', 'Vl100'], ['Port-channel1', 'po1']] as const) {
      expect(portKey(a), a).toBe(portKey(b));
    }
    expect(portKey('Ten-GigabitEthernet1/0/1')).not.toBe(portKey('GigabitEthernet1/0/1'));
    expect(portKey(null)).toBe('');
  });
});
