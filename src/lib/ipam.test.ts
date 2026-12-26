import { describe, expect, it } from 'vitest';

import { buildIpam, entriesOf, hostOf, ipamRows, rangeProblem, normaliseCidr, nextFreeIn, parseCidr, subnetProblem, toAddress, toValue, utilisation } from './ipam';
import type { IpamState } from './ipam';
import type { TopoNode } from '../state/store';

/** Documentation addresses only — nothing from anyone's network. */
const device = (
  id: string,
  label: string,
  addresses: string[],
  extra: Record<string, unknown> = {},
): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x: 0, y: 0 },
    data: {
      label,
      addresses: addresses.map((address, i) => ({ id: `${id}-${i}`, label: i === 0 ? 'Management' : 'Loopback0', address, isPrimary: i === 0 })),
      tags: [],
      ...extra,
    },
  }) as unknown as TopoNode;

describe('address arithmetic', () => {
  it('reads and writes IPv4', () => {
    expect(toValue('192.0.2.1')).toBe(3221225985);
    expect(toAddress(3221225985)).toBe('192.0.2.1');
    expect(toValue('192.0.2')).toBeNull();
    expect(toValue('192.0.2.256')).toBeNull();
    expect(toValue('not an address')).toBeNull();
  });

  it('takes a prefix down to its network address', () => {
    expect(parseCidr('192.0.2.77/24')).toEqual({ network: toValue('192.0.2.0'), prefix: 24 });
    expect(normaliseCidr('192.0.2.77/24')).toBe('192.0.2.0/24');
    expect(normaliseCidr('192.0.2.0/33')).toBeNull();
    expect(normaliseCidr('192.0.2.0')).toBeNull();
    expect(normaliseCidr('192.0.2.0/')).toBeNull();
  });

  it('says why a typed subnet is no good', () => {
    expect(subnetProblem('  ')).toMatch(/Give a subnet/);
    expect(subnetProblem('192.0.2.0')).toMatch(/not an IPv4 subnet/);
    expect(subnetProblem('192.0.2.0/24')).toBeNull();
  });

  it('skips network and broadcast, but not on a /31 or /32', () => {
    expect(nextFreeIn({ network: toValue('192.0.2.0')!, prefix: 24 }, new Set())).toBe('192.0.2.1');
    expect(nextFreeIn({ network: toValue('192.0.2.0')!, prefix: 31 }, new Set())).toBe('192.0.2.0');
    expect(nextFreeIn({ network: toValue('192.0.2.4')!, prefix: 30 }, new Set([toValue('192.0.2.5')!]))).toBe('192.0.2.6');
    // Full: a /30 with both usable addresses taken.
    expect(nextFreeIn({ network: toValue('192.0.2.4')!, prefix: 30 },
      new Set([toValue('192.0.2.5')!, toValue('192.0.2.6')!]))).toBeNull();
    // Too large to walk, and the answer would be obvious anyway.
    expect(nextFreeIn({ network: toValue('10.0.0.0')!, prefix: 8 }, new Set())).toBeNull();
  });
});

describe('the register built from the project', () => {
  it('makes a block per /24 when nothing declares a mask', () => {
    const model = buildIpam([device('a', 'Core', ['192.0.2.10']), device('b', 'Access', ['198.51.100.10'])], undefined);
    expect(model.blocks.map((b) => b.cidr)).toEqual(['192.0.2.0/24', '198.51.100.0/24']);
    expect(model.blocks.map((b) => b.origin)).toEqual(['from addresses', 'from addresses']);
    expect(model.blocks[0]!.used).toBe(1);
    expect(model.blocks[0]!.free).toBe(253);
    expect(model.blocks[0]!.nextFree).toBe('192.0.2.1');
  });

  it('uses a crawled connected route as the real mask', () => {
    const core = device('a', 'Core', ['192.0.2.129'], {
      discoveredVia: 'CDP',
      inventory: {
        collectedAt: 0,
        ports: [],
        vlans: [],
        spanningTree: [],
        routes: [
          { family: 4, prefix: '192.0.2.128/25', protocol: 'connected', nextHops: [], interface: 'Vlan10' },
          { family: 4, prefix: '0.0.0.0/0', protocol: 'static', nextHops: ['192.0.2.129'] },
        ],
      },
    });
    const model = buildIpam([core], undefined);
    expect(model.blocks.map((b) => b.cidr)).toEqual(['192.0.2.128/25']);
    const block = model.blocks[0]!;
    expect(block.origin).toBe('connected route');
    expect(block.name).toBe('Vlan10');
    expect(block.usable).toBe(126);
    expect(block.addresses[0]!.source).toBe('crawled');
    expect(block.excluded).toBe(0);
    // A static route is not a subnet anyone is addressing out of.
    expect(model.blocks.some((b) => b.cidr === '0.0.0.0/0')).toBe(false);
  });

  /** What a layer-3 switch's routing table lists of itself: each connected
   *  subnet, and a route to its own address on it. */
  const connected = (interfaceName: string, subnet: string, own: string) => [
    { family: 4, prefix: subnet, protocol: 'connected', nextHops: [], interface: interfaceName },
    { family: 4, prefix: `${own}/32`, protocol: 'connected', nextHops: [], interface: interfaceName },
  ];
  const layer3 = (id: string, label: string, on: [string, string, string][], over: Record<string, unknown> = {}) =>
    device(id, label, on.map(([, , own]) => own), {
      discoveredVia: 'Logged in',
      inventory: { collectedAt: 0, ports: [], vlans: [], spanningTree: [], routes: on.flatMap((x) => connected(...x)), ...over },
    });

  it('makes no subnet of a device\'s own host route, and files the address in the subnet it is on', () => {
    const model = buildIpam([
      layer3('d1', 'DIST-1', [['Vlan10', '192.0.2.0/25', '192.0.2.2'], ['Te1/1', '198.51.100.0/31', '198.51.100.0']]),
      layer3('d2', 'DIST-2', [['Vlan10', '192.0.2.0/25', '192.0.2.3'], ['Te1/1', '198.51.100.0/31', '198.51.100.1']]),
    ], undefined);
    expect(model.blocks.map((b) => [b.cidr, b.used, b.free])).toEqual([['192.0.2.0/25', 2, 124], ['198.51.100.0/31', 2, 0]]);
    expect(model.blocks[0]!.addresses.map((a) => `${a.address} ${a.label}`)).toEqual(['192.0.2.2 DIST-1', '192.0.2.3 DIST-2']);
    expect(model.blocks[0]!.nextFree).toBe('192.0.2.1');
  });

  it('keeps a loopback as an address, and its /32 as a subnet only where a person made one', () => {
    const cores = [
      device('c1', 'CORE-1', ['203.0.113.1'], { inventory: { collectedAt: 0, ports: [], vlans: [], spanningTree: [], routes: [{ family: 4, prefix: '203.0.113.1/32', protocol: 'connected', nextHops: [], interface: 'Loopback0' }] } }),
      device('c2', 'CORE-2', ['203.0.113.2'], { inventory: { collectedAt: 0, ports: [], vlans: [], spanningTree: [], routes: [{ family: 4, prefix: '203.0.113.2/32', protocol: 'connected', nextHops: [], interface: 'Loopback0' }] } }),
    ];
    const model = buildIpam(cores, undefined);
    expect(model.blocks.map((b) => [b.cidr, b.origin, b.used])).toEqual([['203.0.113.0/24', 'from addresses', 2]]);
    // Written down by a person, it stays, with the address in it.
    const kept = buildIpam(cores, { subnets: [{ id: 's', cidr: '203.0.113.1/32', name: 'CORE-1 loopback' }] });
    expect(kept.blocks.find((b) => b.cidr === '203.0.113.1/32')).toMatchObject({ name: 'CORE-1 loopback', subnetId: 's', used: 1 });
  });

  describe('an address no one device owns', () => {
    const gateway = (iface: string) => ({ address: '192.0.2.1', kind: 'hsrp', group: '10', interface: iface, own: true });
    const pair = (over: Record<string, unknown> = {}, ofTwo = over) => [
      layer3('d1', 'DIST-1', [['Vlan10', '192.0.2.0/25', '192.0.2.2']], over),
      layer3('d2', 'DIST-2', [['Vlan10', '192.0.2.0/25', '192.0.2.3']], ofTwo),
    ];

    it('is in use as what it is where a run read it, once for the group', () => {
      const b = buildIpam(pair({ virtualAddresses: [gateway('Vlan10')] }), undefined).blocks[0]!;
      expect(b.used).toBe(3);
      expect(b.nextFree).toBe('192.0.2.4');
      expect(b.addresses.filter((a) => a.address === '192.0.2.1')).toEqual([expect.objectContaining({
        label: 'HSRP group 10 virtual address', source: 'crawled', assignment: 'gateway', deviceId: 'd1', deviceLabel: 'DIST-1',
        deviceInterface: 'Vlan10', virtual: { kind: 'hsrp', name: 'HSRP group 10 virtual address', on: ['DIST-1', 'DIST-2'] },
      })]);
    });

    it('is no conflict where two devices list it as theirs, and is named there', () => {
      const anycast = { inventory: { collectedAt: 0, ports: [], vlans: [], spanningTree: [], routes: [], virtualAddresses: [{ address: '192.0.2.1', kind: 'anycast-gateway', interface: 'Vlan10', own: true }] } };
      const shared = [device('l1', 'LEAF-1', ['192.0.2.11', '192.0.2.1'], anycast), device('l2', 'LEAF-2', ['192.0.2.12', '192.0.2.1'], anycast)];
      const model = buildIpam(shared, undefined);
      expect(model.conflicts).toEqual([]);
      const rows = model.blocks[0]!.addresses.filter((a) => a.address === '192.0.2.1');
      expect(rows.map((a) => [a.label, a.assignment, a.virtual?.kind])).toEqual([['LEAF-1', 'gateway', 'anycast-gateway'], ['LEAF-2', 'gateway', 'anycast-gateway']]);
      // Two devices on one address and nothing to say it is shared is one.
      expect(buildIpam([device('a', 'A', ['192.0.2.1']), device('b', 'B', ['192.0.2.1'])], undefined).conflicts).toHaveLength(1);
    });

    it('stays beside a device drawn on it that does not answer for it', () => {
      const b = buildIpam([...pair({ virtualAddresses: [gateway('Vlan10')] }), device('p', 'PRINTER', ['192.0.2.1'])], undefined).blocks[0]!;
      const rows = b.addresses.filter((a) => a.address === '192.0.2.1').map((a) => [a.label, a.assignment]);
      expect(rows).toEqual([['HSRP group 10 virtual address', 'gateway'], ['PRINTER', undefined]]);
    });

    it('counts a pool of any size as one row, over each subnet it runs through', () => {
      const pool = { address: '203.0.112.10', to: '203.0.113.250', kind: 'nat', name: 'POOL-1', own: true };
      const wide = buildIpam([layer3('f', 'FW-1', [['wan1', '203.0.112.0/22', '203.0.112.1']], { virtualAddresses: [pool] })], undefined).blocks[0]!;
      expect(wide.addresses.map((a) => [a.address, a.to, a.label])).toEqual([['203.0.112.1', undefined, 'FW-1'], ['203.0.112.10', '203.0.113.250', 'NAT address POOL-1']]);
      expect([wide.used, wide.free, wide.nextFree]).toEqual([1 + 497, 1022 - 498, '203.0.112.2']);
      // Two firewalls of a pair translate to the one pool, across two
      // subnets, with a device drawn on one of its addresses.
      const two = buildIpam([
        layer3('f', 'FW-1', [['wan1', '203.0.112.0/24', '203.0.112.1'], ['wan2', '203.0.113.0/24', '203.0.113.1']], { virtualAddresses: [pool] }),
        layer3('g', 'FW-2', [], { virtualAddresses: [pool] }),
        device('h', 'HOST', ['203.0.113.9']),
      ], undefined);
      expect(two.blocks.map((b) => [b.cidr, b.used, b.nextFree])).toEqual([['203.0.112.0/24', 246, '203.0.112.2'], ['203.0.113.0/24', 250, '203.0.113.251']]);
      expect(two.blocks[1]!.addresses.find((a) => a.virtual)).toMatchObject({ address: '203.0.113.0', to: '203.0.113.250', virtual: { on: ['FW-1', 'FW-2'] } });
      // In no known subnet, it is still in the register.
      expect(buildIpam([layer3('f', 'FW-1', [], { virtualAddresses: [pool] })], undefined).blocks.map((b) => [b.cidr, b.origin, b.used])).toEqual([['203.0.112.0/23', 'from addresses', 497]]);
    });

    it('never counts more of a pool than a subnet has hosts', () => {
      const fw = layer3('f', 'FW-1', [['dmz', '203.0.113.64/28', '203.0.113.66']], { virtualAddresses: [{ address: '203.0.113.64', to: '203.0.113.79', kind: 'nat', own: true }] });
      const b = buildIpam([fw], undefined).blocks[0]!;
      expect([b.used, b.usable, b.free, b.nextFree]).toEqual([14, 14, 0, null]);
      expect(ipamRows(buildIpam([fw], undefined)).slice(1).map((r) => r[3])).toEqual(['203.0.113.64-203.0.113.79', '203.0.113.66']);
    });

    it('counts every address of a translation pool, and leaves an interface\'s own to the interface', () => {
      const fw = layer3('f', 'FW-1', [['wan1', '203.0.113.0/28', '203.0.113.2']], { virtualAddresses: [
        { address: '203.0.113.5', to: '203.0.113.7', kind: 'nat', name: 'POOL-1', own: true },
        { address: '203.0.113.4', kind: 'vip', name: 'WEB-IN', own: true },
        { address: '203.0.113.2', kind: 'nat', own: true },
        { address: '2001:db8::1', kind: 'vrrp', group: '1', own: true },
      ] });
      const model = buildIpam([fw], undefined);
      const b = model.blocks[0]!;
      expect(b.addresses.map((a) => `${a.address} ${a.label}`)).toEqual([
        '203.0.113.2 FW-1', '203.0.113.4 Virtual IP WEB-IN', '203.0.113.5 NAT address POOL-1',
      ]);
      expect(b.addresses[2]!.to).toBe('203.0.113.7');
      expect(b.addresses[0]!.virtual).toBeUndefined();
      expect(b.used).toBe(5);
      expect(model.skipped).toEqual([]);
    });

    it('names no holder for one only heard in an ARP table', () => {
      const heard = { address: '192.0.2.1', kind: 'vrrp', group: '7', interface: 'Vlan10', own: false };
      const a = buildIpam([layer3('d1', 'EDGE', [['Vlan10', '192.0.2.0/25', '192.0.2.2']], { virtualAddresses: [heard] })], undefined).blocks[0]!.addresses[0]!;
      expect(a).toMatchObject({ address: '192.0.2.1', label: 'VRRP group 7 virtual address', virtual: { kind: 'vrrp', on: [] } });
      expect(a.deviceId).toBeUndefined();
      expect(a.note).toMatch(/EDGE Vlan10/);
    });
  });

  it('puts an address in the most specific block that holds it', () => {
    const state: IpamState = {
      subnets: [
        { id: 's1', cidr: '192.0.2.0/24', name: 'Site' },
        { id: 's2', cidr: '192.0.2.8/30', name: 'Point to point' },
      ],
    };
    const model = buildIpam([device('a', 'Router', ['192.0.2.9']), device('b', 'Server', ['192.0.2.50'])], state);
    const p2p = model.blocks.find((b) => b.cidr === '192.0.2.8/30')!;
    const site = model.blocks.find((b) => b.cidr === '192.0.2.0/24')!;
    expect(p2p.addresses.map((a) => a.label)).toEqual(['Router']);
    expect(site.addresses.map((a) => a.label)).toEqual(['Server']);
    expect(p2p.free).toBe(1);
    expect(p2p.nextFree).toBe('192.0.2.10');
  });

  // An address is filed in the most specific subnet that holds it, and a
  // subnet's figures were worked out from its own addresses alone: the
  // subnet around it offered, as its next free address, one a router was on.
  it('does not offer from a subnet an address a subnet inside it holds', () => {
    const state: IpamState = {
      subnets: [
        { id: 's1', cidr: '192.0.2.0/24', name: 'Site' },
        { id: 's2', cidr: '192.0.2.0/30', name: 'Point to point' },
      ],
    };
    const model = buildIpam([device('a', 'Router', ['192.0.2.1'])], state);
    const site = model.blocks.find((b) => b.cidr === '192.0.2.0/24')!;
    const p2p = model.blocks.find((b) => b.cidr === '192.0.2.0/30')!;
    expect(p2p.addresses.map((a) => a.label)).toEqual(['Router']);
    // Past the whole of the subnet inside it, which is not the outer one's
    // to hand out, whatever of it is free.
    expect(site.nextFree).toBe('192.0.2.4');
    // And what the inner one holds is not free in the outer one.
    expect(site.free).toBe(251);
    expect(p2p.nextFree).toBe('192.0.2.2');
  });

  it('counts a held address as used, and keeps its note', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      entries: [{ id: 'r1', address: '192.0.2.1', label: 'Gateway', kind: 'reserved', note: 'Held for the firewall move' }],
    };
    const model = buildIpam([device('a', 'Core', ['192.0.2.2'])], state);
    const block = model.blocks[0]!;
    expect(block.used).toBe(2);
    expect(block.nextFree).toBe('192.0.2.3');
    expect(block.addresses[0]).toMatchObject({
      label: 'Gateway', source: 'typed', kind: 'reserved', entryId: 'r1', note: 'Held for the firewall move',
    });
  });

  it('an excluded address is neither free nor used', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/29' }],
      entries: [
        { id: 'e1', address: '192.0.2.1', label: 'Router reserves this', kind: 'excluded' },
        { id: 'e2', address: '192.0.2.2', label: 'Printer', kind: 'in-use' },
      ],
    };
    const block = buildIpam([], state).blocks[0]!;
    expect(block.usable).toBe(6);
    expect(block.used).toBe(1);
    expect(block.excluded).toBe(1);
    expect(block.free).toBe(4);
    // Neither is offered as the next free one.
    expect(block.nextFree).toBe('192.0.2.3');
  });

  it('an address both excluded and in use is in use', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/29' }],
      entries: [{ id: 'e1', address: '192.0.2.1', label: 'Was excluded', kind: 'excluded' }],
    };
    const block = buildIpam([device('a', 'Core', ['192.0.2.1'])], state).blocks[0]!;
    expect(block.used).toBe(1);
    expect(block.excluded).toBe(0);
    expect(block.free).toBe(5);
  });

  it('adopting a derived subnet keeps what derived it', () => {
    const core = device('a', 'Core', ['192.0.2.129'], {
      inventory: {
        collectedAt: 0, ports: [], vlans: [], spanningTree: [],
        routes: [{ family: 4, prefix: '192.0.2.128/25', protocol: 'connected', nextHops: [], interface: 'Vlan10' }],
      },
    });
    const state: IpamState = { subnets: [{ id: 's1', cidr: '192.0.2.128/25', name: 'Third floor' }] };
    const block = buildIpam([core], state).blocks[0]!;
    expect(block.origin).toBe('declared');
    expect(block.subnetId).toBe('s1');
    expect(block.name).toBe('Third floor');
    expect(block.alsoDerived).toBe('connected route');
    // The interface stays as a suggestion for the name field.
    expect(block.routeInterface).toBe('Vlan10');
  });

  it('marks a declared subnet the addresses on it confirm', () => {
    const state: IpamState = { subnets: [{ id: 's1', cidr: '198.51.100.0/24', name: 'Server VLAN' }] };
    const block = buildIpam([device('a', 'Server', ['198.51.100.10'])], state).blocks[0]!;
    expect(block.origin).toBe('declared');
    expect(block.alsoDerived).toBe('from addresses');
    // And the subnet is not duplicated by the /24 fallback.
    expect(buildIpam([device('a', 'Server', ['198.51.100.10'])], state).blocks).toHaveLength(1);
  });

  it('a DHCP pool is neither free nor used', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [{ id: 'r1', from: '192.0.2.100', to: '192.0.2.199', kind: 'dhcp', name: 'Staff laptops' }],
    };
    const block = buildIpam([device('a', 'Core', ['192.0.2.10'])], state).blocks[0]!;
    expect(block.usable).toBe(254);
    expect(block.used).toBe(1);
    expect(block.pooled).toBe(100);
    expect(block.free).toBe(153);
    // And the next free address is not inside the pool.
    expect(block.nextFree).toBe('192.0.2.1');
  });

  it('the next free address steps over a pool that starts at the bottom', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [{ id: 'r1', from: '192.0.2.1', to: '192.0.2.50', kind: 'dhcp' }],
    };
    expect(buildIpam([], state).blocks[0]!.nextFree).toBe('192.0.2.51');
  });

  it('an excluded range is excluded, not pooled', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [{ id: 'r1', from: '192.0.2.200', to: '192.0.2.254', kind: 'excluded', name: 'Kept for the WAN' }],
    };
    const block = buildIpam([], state).blocks[0]!;
    expect(block.excluded).toBe(55);
    expect(block.pooled).toBe(0);
    expect(block.free).toBe(199);
  });

  it('a reservation inside its own pool is one address, not two', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [{ id: 'r1', from: '192.0.2.100', to: '192.0.2.109', kind: 'dhcp' }],
      entries: [{ id: 'e1', address: '192.0.2.105', label: 'Printer', kind: 'in-use', assignment: 'dhcp-reservation' }],
    };
    const block = buildIpam([], state).blocks[0]!;
    expect(block.used).toBe(1);
    expect(block.pooled).toBe(9);
    expect(block.free).toBe(254 - 1 - 9);
    // The row says which range it is in, so the panel can show it.
    expect(block.addresses[0]!.inRange).toMatchObject({ id: 'r1', kind: 'dhcp' });
  });

  it('a range never counts the network or broadcast address', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [{ id: 'r1', from: '192.0.2.0', to: '192.0.2.255', kind: 'dhcp' }],
    };
    const block = buildIpam([], state).blocks[0]!;
    expect(block.pooled).toBe(254);
    expect(block.free).toBe(0);
    expect(block.nextFree).toBeNull();
  });

  it('two overlapping ranges do not count the overlap twice', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [
        { id: 'r1', from: '192.0.2.10', to: '192.0.2.20', kind: 'dhcp' },
        { id: 'r2', from: '192.0.2.15', to: '192.0.2.25', kind: 'dhcp' },
      ],
    };
    expect(buildIpam([], state).blocks[0]!.pooled).toBe(16);
  });

  it('two DHCP pools that overlap are a conflict, named by both', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [
        { id: 'r1', from: '192.0.2.10', to: '192.0.2.20', kind: 'dhcp', name: 'Staff' },
        { id: 'r2', from: '192.0.2.15', to: '192.0.2.25', kind: 'dhcp', name: 'Guests' },
        // Touching but not overlapping, and an exclusion inside a pool: neither is a fault.
        { id: 'r3', from: '192.0.2.26', to: '192.0.2.30', kind: 'dhcp' },
        { id: 'r4', from: '192.0.2.12', to: '192.0.2.13', kind: 'excluded' },
      ],
    };
    expect(buildIpam([], state).poolConflicts).toEqual([
      {
        kind: 'pools-overlap', vrfId: 'global', cidr: '192.0.2.0/24',
        from: '192.0.2.15', to: '192.0.2.20',
        ranges: [
          { id: 'r1', from: '192.0.2.10', to: '192.0.2.20', name: 'Staff' },
          { id: 'r2', from: '192.0.2.15', to: '192.0.2.25', name: 'Guests' },
        ],
      },
    ]);
  });

  it('a static or reserved address inside a DHCP pool is a conflict; a DHCP reservation is not', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [{ id: 'r1', from: '192.0.2.100', to: '192.0.2.199', kind: 'dhcp', name: 'Staff' }],
      entries: [
        { id: 'e1', address: '192.0.2.110', label: 'Printer', kind: 'in-use', assignment: 'static' },
        { id: 'e2', address: '192.0.2.111', label: 'Held', kind: 'reserved' },
        { id: 'e3', address: '192.0.2.112', label: 'Phone', kind: 'reserved', assignment: 'dhcp-reservation' },
        { id: 'e4', address: '192.0.2.113', label: 'Seen', kind: 'in-use' },
        { id: 'e5', address: '192.0.2.50', label: 'Outside', kind: 'in-use', assignment: 'static' },
      ],
    };
    const found = buildIpam([], state).poolConflicts;
    expect(found.map((c) => [c.kind, c.address])).toEqual([
      ['held-in-pool', '192.0.2.110'],
      ['held-in-pool', '192.0.2.111'],
    ]);
    expect(found[0]).toMatchObject({ label: 'Printer', entryId: 'e1', ranges: [{ id: 'r1', name: 'Staff' }] });
  });

  it('a static address inside a pool\'s exclusion, or an excluded record, is how a scope is written: no conflict', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [
        { id: 'r1', from: '192.0.2.100', to: '192.0.2.199', kind: 'dhcp', name: 'Staff' },
        { id: 'x1', from: '192.0.2.100', to: '192.0.2.109', kind: 'excluded', name: 'Statics' },
      ],
      entries: [
        { id: 'e1', address: '192.0.2.105', label: 'Printer', kind: 'in-use', assignment: 'static' },
        { id: 'e2', address: '192.0.2.150', label: 'Kept out', kind: 'excluded', assignment: 'static' },
        { id: 'e3', address: '192.0.2.160', label: 'Camera', kind: 'in-use', assignment: 'static' },
      ],
    };
    expect(buildIpam([], state).poolConflicts.map((c) => [c.kind, c.address])).toEqual([
      ['held-in-pool', '192.0.2.160'],
    ]);
  });

  it('pools in two routing tables never conflict with each other', () => {
    const state: IpamState = {
      vrfs: [{ id: 'blue', name: 'Blue' }],
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }, { id: 's2', cidr: '192.0.2.0/24', vrfId: 'blue' }],
      ranges: [
        { id: 'r1', from: '192.0.2.10', to: '192.0.2.20', kind: 'dhcp' },
        { id: 'r2', from: '192.0.2.10', to: '192.0.2.20', kind: 'dhcp', vrfId: 'blue' },
      ],
    };
    expect(buildIpam([], state).poolConflicts).toEqual([]);
  });

  it('says why a range is no good', () => {
    const block = { network: toValue('192.0.2.0')!, prefix: 24 };
    expect(rangeProblem('nonsense', '192.0.2.5')).toMatch(/first address/);
    expect(rangeProblem('192.0.2.5', 'nonsense')).toMatch(/last address/);
    expect(rangeProblem('192.0.2.50', '192.0.2.10')).toMatch(/before/);
    expect(rangeProblem('192.0.2.10', '198.51.100.10', block)).toMatch(/inside the subnet/);
    expect(rangeProblem('192.0.2.10', '192.0.2.50', block)).toBeNull();
  });

  it('keeps the fuller address record it is given', () => {
    const state: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      entries: [{
        id: 'e1', address: '192.0.2.9', label: 'Badge reader', kind: 'in-use',
        assignment: 'static', hostname: 'badge-01', fqdn: 'badge-01.example.invalid',
        mac: '00:00:5e:00:53:23', owner: 'Facilities', purpose: 'Door controller',
      }],
    };
    expect(buildIpam([], state).blocks[0]!.addresses[0]).toMatchObject({
      assignment: 'static', hostname: 'badge-01', fqdn: 'badge-01.example.invalid',
      mac: '00:00:5e:00:53:23', owner: 'Facilities', purpose: 'Door controller',
    });
  });

  it('reads the pre-LT-289 reservations a project may still carry', () => {
    const state: IpamState = {
      reservations: [{ id: 'r1', address: '192.0.2.5', label: 'Old hold' }],
    };
    expect(entriesOf(state)).toEqual([{ id: 'r1', address: '192.0.2.5', label: 'Old hold', kind: 'reserved' }]);
    // Once migrated, the new field wins and the old one is not counted twice.
    expect(entriesOf({
      entries: [{ id: 'r1', address: '192.0.2.5', label: 'Old hold', kind: 'in-use' }],
      reservations: [{ id: 'r1', address: '192.0.2.5', label: 'Old hold' }],
    })).toHaveLength(1);
    expect(entriesOf(undefined)).toEqual([]);
  });

  it('counts one device on several addresses once per address', () => {
    const model = buildIpam([device('a', 'Core', ['192.0.2.10', '192.0.2.11'])], undefined);
    expect(model.blocks[0]!.used).toBe(2);
    expect(model.blocks[0]!.addresses.map((a) => a.interfaceLabel)).toEqual(['Management', 'Loopback0']);
  });

  it('counts an address written with its prefix, and offers it to nobody else', () => {
    const model = buildIpam([device('a', 'Edge', ['192.0.2.1/24'])], undefined);
    expect(model.skipped).toEqual([]);
    expect(model.blocks[0]!.addresses.map((a) => a.address)).toEqual(['192.0.2.1']);
    expect(model.blocks[0]!.nextFree).toBe('192.0.2.2');
  });

  it('reads no address out of a subnet, a port or a prefix that is none', () => {
    const written = ['192.0.2.0/24', '192.0.2.1:8443', '192.0.2.1/33'];
    expect(written.map(hostOf)).toEqual(written);
    expect(hostOf(' 192.0.2.0/31 ')).toBe('192.0.2.0');
    expect(buildIpam([device('a', 'Edge', written)], undefined).skipped.map((s) => s.address)).toEqual(written);
  });

  it('says which devices it could not place, rather than dropping them', () => {
    const model = buildIpam([device('a', 'Edge', ['2001:db8::1']), device('b', 'Blank', [''])], undefined);
    expect(model.blocks).toEqual([]);
    expect(model.skipped).toEqual([{ nodeId: 'a', label: 'Edge', address: '2001:db8::1' }]);
  });

  it('reports utilisation of the usable addresses, not of the block', () => {
    const state: IpamState = { subnets: [{ id: 's1', cidr: '192.0.2.0/29' }] };
    const model = buildIpam(
      [device('a', 'A', ['192.0.2.1']), device('b', 'B', ['192.0.2.2']), device('c', 'C', ['192.0.2.3'])],
      state,
    );
    // Six usable in a /29, three of them in use.
    expect(model.blocks[0]!.usable).toBe(6);
    expect(utilisation(model.blocks[0]!)).toBe(50);
  });

  it('exports a row per known address', () => {
    const state: IpamState = { subnets: [{ id: 's1', cidr: '192.0.2.0/24', name: 'Site', vlan: 10 }] };
    const rows = ipamRows(buildIpam([device('a', 'Core', ['192.0.2.10'])], state));
    expect(rows[0]![0]).toBe('Subnet');
    expect(rows[1]).toEqual([
      '192.0.2.0/24', 'Site', '10', '192.0.2.10', 'Core', '', '', '', '', '', '',
      'Management', '', '', 'drawn', '',
      // Site, tenant, device and tags. A device's own address is on
      // that device, so it names it.
      '', '', 'Core', '',
    ]);
  });
});

describe('where, whose, and which device', () => {
  const state: IpamState = {
    sites: [{ id: 's1', name: 'HQ' }, { id: 's2', name: 'Branch Two' }],
    tenants: [{ id: 't1', name: 'Finance' }, { id: 't2', name: 'Retail' }],
    customFields: [{ id: 'f1', name: 'Cost', type: 'number', on: ['address'] }],
    subnets: [{ id: 'n1', cidr: '192.0.2.0/24', siteId: 's1', tenantId: 't1', custom: { f9: 'x' } }],
    entries: [
      // Set its own site; takes the subnet's tenant.
      { id: 'e1', address: '192.0.2.5', label: 'printer', kind: 'in-use', siteId: 's2', custom: { f1: '40' } },
      // Nothing of its own: both from the subnet. Linked to a device.
      { id: 'e2', address: '192.0.2.6', label: 'phone', kind: 'in-use', deviceId: 'sw', deviceInterface: 'Gi0/6' },
      // Its own tenant, and a link to a device since deleted.
      { id: 'e3', address: '192.0.2.7', label: 'old', kind: 'reserved', tenantId: 't2', deviceId: 'gone' },
    ],
  };
  const nodes = [device('sw', 'LAB-SW-A', ['192.0.2.1'], { site: 'Branch Two' })];
  const rows = () => buildIpam(nodes, state).blocks[0]!.addresses;
  const row = (address: string) => rows().find((a) => a.address === address)!;

  it('an address says where it is, and whether that is its own answer or its subnet\'s', () => {
    expect(row('192.0.2.5').site).toEqual({ name: 'Branch Two', from: 'own' });
    expect(row('192.0.2.5').tenant).toEqual({ name: 'Finance', from: 'subnet' });
    expect(row('192.0.2.6').site).toEqual({ name: 'HQ', from: 'subnet' });
    expect(row('192.0.2.7').tenant).toEqual({ name: 'Retail', from: 'own' });
  });

  it('a device\'s own address takes the device\'s site before the subnet\'s', () => {
    // The device says it is in Branch Two; the subnet says HQ. The device is
    // the more specific statement about where that box physically is.
    expect(row('192.0.2.1').site).toEqual({ name: 'Branch Two', from: 'device' });
    expect(row('192.0.2.1').deviceLabel).toBe('LAB-SW-A');
  });

  it('a typed address can be linked to a device, and a broken link says so', () => {
    expect(row('192.0.2.6').deviceLabel).toBe('LAB-SW-A');
    expect(row('192.0.2.6').deviceInterface).toBe('Gi0/6');
    expect(row('192.0.2.6').deviceMissing).toBeUndefined();
    // The device's id goes with its name, so the row can lead to it; an
    // address read off a device holds the same as its node.
    expect(row('192.0.2.6').deviceId).toBe(row('192.0.2.1').nodeId);
    expect(row('192.0.2.7').deviceId).toBeUndefined();
    // Deleted from the diagram: the link is kept, and shown as broken rather
    // than silently dropped or pointed at the wrong thing.
    expect(row('192.0.2.7').deviceLabel).toBeUndefined();
    expect(row('192.0.2.7').deviceMissing).toBe(true);
  });

  it('carries the operator\'s own fields, and the subnet keeps its own', () => {
    expect(row('192.0.2.5').custom).toEqual({ f1: '40' });
    expect(row('192.0.2.6').custom).toBeUndefined();
    const block = buildIpam(nodes, state).blocks[0]!;
    expect(block.siteId).toBe('s1');
    expect(block.tenantId).toBe('t1');
    expect(block.custom).toEqual({ f9: 'x' });
  });

  it('a site nobody can name is not invented', () => {
    // A subnet pointing at a site that has since been removed says nothing,
    // rather than showing an id nobody can read.
    const orphan: IpamState = { subnets: [{ id: 'n1', cidr: '192.0.2.0/24', siteId: 'nope' }] };
    const a = buildIpam([device('sw', 'LAB-SW-A', ['192.0.2.1'])], orphan).blocks[0]!.addresses[0]!;
    expect(a.site).toBeUndefined();
  });
});

describe('the export carries where, whose and which device', () => {
  it('adds them after the columns that were already there, and one per field', () => {
    const state: IpamState = {
      sites: [{ id: 's1', name: 'HQ' }],
      customFields: [
        { id: 'f1', name: 'Circuit ID', type: 'text', on: ['address'] },
        { id: 'f2', name: 'Subnet only', type: 'text', on: ['subnet'] },
      ],
      subnets: [{ id: 'n1', cidr: '192.0.2.0/24', siteId: 's1' }],
      entries: [{ id: 'e1', address: '192.0.2.5', label: 'cam', kind: 'in-use', tags: ['cctv'],
        deviceId: 'sw', deviceInterface: 'Gi0/5', custom: { f1: 'CKT-1' } }],
    };
    const rows = ipamRows(buildIpam([device('sw', 'LAB-SW-A', ['192.0.2.1'])], state), state.customFields);
    const head = rows[0]!;
    // The old columns keep their places, so a sheet built on them still works.
    expect(head.slice(0, 16)).toEqual(['Subnet', 'Subnet name', 'VLAN', 'Address', 'Name', 'Held as', 'Used as',
      'Hostname', 'FQDN', 'Owner', 'Purpose', 'Interface', 'MAC', 'In range', 'Known from', 'Note']);
    expect(head.slice(16)).toEqual(['Site', 'Tenant', 'Device', 'Tags', 'Circuit ID']);
    const cam = rows.find((r) => r[3] === '192.0.2.5')!;
    const at = (h: string) => cam[head.indexOf(h)];
    expect([at('Site'), at('Device'), at('Interface'), at('Tags'), at('Circuit ID')])
      .toEqual(['HQ', 'LAB-SW-A', 'Gi0/5', 'cctv', 'CKT-1']);
  });
});

describe('point-to-point subnets', () => {
  it('a /30 or /31, or an IPv6 /126 or /127, with every usable address taken is a link in use', async () => {
    const { linkInUse, isPointToPoint } = await import('./ipam');
    expect(isPointToPoint('10.9.0.0/30')).toBe(true);
    expect(isPointToPoint('10.9.0.0/31')).toBe(true);
    expect(isPointToPoint('2001:db8::/126')).toBe(true);
    expect(isPointToPoint('2001:db8::/127')).toBe(true);
    expect(isPointToPoint('10.9.0.0/29')).toBe(false);
    expect(isPointToPoint('10.9.0.1/32')).toBe(false);
    expect(isPointToPoint('2001:db8::/64')).toBe(false);
    expect(linkInUse({ cidr: '10.9.0.0/30', used: 2, usable: 2 })).toBe(true);
    expect(linkInUse({ cidr: '10.9.0.0/30', used: 1, usable: 2 })).toBe(false);
    expect(linkInUse({ cidr: '10.9.0.0/24', used: 254, usable: 254 })).toBe(false);
  });

  it('the register built from two ends of a /30 makes it a link in use', async () => {
    const { linkInUse } = await import('./ipam');
    const end = (id: string, own: string) =>
      device(id, id.toUpperCase(), [own], {
        discoveredVia: 'Logged in',
        inventory: { collectedAt: 0, ports: [], vlans: [], spanningTree: [], routes: [
          { family: 4, prefix: '198.51.100.4/30', protocol: 'connected', nextHops: [], interface: 'Te1/1' },
        ] },
      });
    const model = buildIpam([end('r1', '198.51.100.5'), end('r2', '198.51.100.6')], undefined);
    const b = model.blocks.find((x) => x.cidr === '198.51.100.4/30');
    expect(b).toBeDefined();
    expect(utilisation(b!)).toBe(100);
    expect(linkInUse(b!)).toBe(true);
  });
});
