import { describe, expect, it } from 'vitest';

import type { AttachedDevice, CrawledDevice, Neighbor } from './ipc';
import { inferRoles } from './roles';

const nb = (name: string, klass: Neighbor['class'] = 'switch'): Neighbor => ({
  deviceId: name, shortName: name, addresses: [], localInterface: 'Gi0/1', remoteInterface: 'Gi0/1', platform: null,
  serial: null, capabilities: [], version: null, class: klass, discoveredBy: 'cdp', chassisId: null, vendor: null,
});
const host = (i: number): AttachedDevice => ({ mac: `0000.5e00.53${String(i).padStart(2, '0')}`, port: `Gi0/${i}`, address: null, vendor: null, hostname: null, class: null, portPopulation: 1 });
const dev = (hostname: string, over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, address: `192.0.2.${hostname.length}`, addresses: [], probeTarget: '', class: 'switch', platform: null, serial: null,
  version: null, neighbors: [], hops: 0, reachedBy: 'ssh', attached: [], ...over,
});
const stp = (root: boolean, n = 4) => Array.from({ length: n }, (_, i) => ({
  instance: `VLAN${i}`, vlan: i, protocol: 'rstp', rootBridge: null, rootPriority: null, isRoot: root, rootPort: null, bridgeAddress: null, ports: [],
}));

describe('role inference', () => {
  it('names firewalls, load balancers, wireless and edge routers from what they are', () => {
    const roles = inferRoles([
      dev('FW1', { class: 'unknown', platform: 'FortiGate-60F' }),
      dev('LB1', { class: 'unknown', version: 'BIG-IP 17.1' }),
      dev('WLC', { class: 'wireless-controller' }),
      dev('RTR', { class: 'router', defaultNextHop: '203.0.113.1' }),
    ]);
    expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual({ fw1: 'firewall', lb1: 'load-balancer', wlc: 'wireless', rtr: 'edge' });
    expect(roles.get('rtr')!.reasons[0]).toMatch(/leaves the crawled network/);
  });

  it('names every next hop of a default route that leaves the crawled network', () => {
    // Two providers at equal cost: the first next hop is a crawled device's
    // address here, and the second is outside. One outside is enough to say
    // the route leaves, and the reason names the ones that do.
    const two = inferRoles([
      dev('RTR', { class: 'router', defaultNextHop: '192.0.2.3', defaultNextHops: [{ address: '192.0.2.3', interface: 'Gi0/0' }, { address: '198.51.100.1', interface: 'Gi0/1' }, { address: '203.0.113.1', interface: null }] }),
      dev('ISP'),
    ]);
    expect(two.get('rtr')!.reasons).toEqual(['a router whose default route leaves the crawled network (198.51.100.1, 203.0.113.1)']);
    // A result kept from before the list was sent has the one next hop.
    const one = inferRoles([dev('RTR', { class: 'router', defaultNextHop: '203.0.113.1' })]);
    expect(one.get('rtr')!.reasons).toEqual(['a router whose default route leaves the crawled network (203.0.113.1)']);
    const inside = inferRoles([dev('RTR', { class: 'router', defaultNextHops: [{ address: '192.0.2.3', interface: null }] }), dev('ISP')]);
    expect(inside.get('rtr')!.reasons).toEqual(['a router']);
  });

  it('tells a core, a distribution and an access switch apart by evidence', () => {
    const roles = inferRoles([
      dev('CORE', { spanningTree: stp(true), neighbors: [nb('DIST1'), nb('DIST2'), nb('FW1', 'firewall')] }),
      dev('DIST1', { spanningTree: stp(false), neighbors: [nb('CORE'), nb('ACC1'), nb('ACC2')] }),
      dev('ACC1', { neighbors: [nb('DIST1')], attached: [1, 2, 3, 4, 5, 6].map(host) }),
      dev('ACC2', {
        neighbors: [nb('DIST1')],
        ports: [3, 4, 5, 6, 7].map((i) => ({ port: `Gi0/${i}`, description: '', status: 'connected', vlan: '10', duplex: 'a-full', speed: '1000', media: '' })),
        portVlans: [3, 4, 5, 6, 7].map((i) => ({ port: `Gi0/${i}`, mode: 'access' as const, vlan: 10, trunkVlans: [] })),
      }),
    ]);
    expect(roles.get('core')!.role).toBe('core');
    expect(roles.get('core')!.reasons).toContain('spanning-tree root for 4 of 4 instances');
    expect(roles.get('dist1')!.role).toBe('distribution');
    expect(roles.get('acc1')!.role).toBe('access');
    expect(roles.get('acc1')!.reasons[0]).toBe('6 hosts plugged straight in');
    expect(roles.get('acc2')!.role).toBe('access');
  });

  it('places a quiet switch by what it sits between, and leaves one with no evidence alone', () => {
    const roles = inferRoles([
      dev('CORE', { spanningTree: stp(true), neighbors: [nb('MID'), nb('OTHER')] }),
      dev('MID', { neighbors: [nb('CORE'), nb('ACC')] }),
      dev('ACC', { neighbors: [nb('MID')], attached: [1, 2, 3, 4].map(host) }),
      dev('LONELY'),
    ]);
    expect(roles.get('mid')!.role).toBe('distribution');
    expect(roles.has('lonely')).toBe(false);
  });
});

describe('what counts towards a switch\'s role', () => {
  it('is its cables and its switch ports, not the way out a default route names or what is listed on an interface', () => {
    const wayOut = (address: string): Neighbor => ({ ...nb(address, 'router'), localInterface: 'Vlan900', remoteInterface: null, discoveredBy: 'defaultRoute' });
    const roles = inferRoles([
      // Two switch neighbours and two providers.
      dev('EDGE-SW', { neighbors: [nb('SW-A'), nb('SW-B'), wayOut('203.0.113.1'), wayOut('203.0.113.5')] }),
      dev('SW-A', { neighbors: [nb('EDGE-SW')] }),
      dev('SW-B', { neighbors: [nb('EDGE-SW')] }),
      // Four hosts an interface of it lists, each counted alone there: none is plugged into a port.
      dev('L3-SW', { attached: [1, 2, 3, 4].map((i) => ({ ...host(i), port: `Vlan${i}`, portKind: 'l3_interface' as const })) }),
    ]);
    // The two ways out are no cables: two switches are below it, not four
    // neighbours beside it. They are why it is the top of these three.
    expect(roles.get('edge-sw')).toEqual({
      role: 'core',
      reasons: ['its own default route leaves the network for a provider (203.0.113.1, 203.0.113.5)', '2 switches below it (SW-A, SW-B)'],
    });
    expect(roles.get('sw-a')!.role).toBe('access');
    expect(roles.get('sw-b')!.role).toBe('access');
    expect(roles.has('l3-sw')).toBe(false);
    // With no switch below it, the same ways out make it nothing.
    expect(inferRoles([dev('EDGE-SW', { neighbors: [wayOut('203.0.113.1'), wayOut('203.0.113.5')] })]).has('edge-sw')).toBe(false);
  });
});

describe('where a switch sits among the others', () => {
  const link = (name: string, local: string, remote: string, klass: Neighbor['class'] = 'switch'): Neighbor => ({ ...nb(name, klass), localInterface: local, remoteInterface: remote });
  const provider = (address: string, port: string): Neighbor => ({
    ...nb(address, 'router'), addresses: [{ ip: address, interface: null, isManagement: false }], localInterface: port, remoteInterface: null, discoveredBy: 'defaultRoute',
  });
  /** A desk port: a phone and the computer behind it, two addresses on one port. */
  const desk = (i: number): AttachedDevice[] => [0, 1].map((n) => ({ ...host(i * 2 + n), port: `Gi1/0/${i}`, portPopulation: 2 }));
  const rolesOf = (devices: CrawledDevice[]) => Object.fromEntries([...inferRoles(devices)].map(([k, v]) => [k, v.role]));
  /** A route a routing protocol taught the switch. */
  const learned = (prefix: string, nextHop: string): NonNullable<CrawledDevice['routes']> => [
    { family: 4, prefix, code: 'O', protocol: 'ospf', nextHops: [nextHop], interface: null, distance: 110, metric: 2 },
  ];

  it('tells three tiers apart where the cores route out, the distribution switches route to them and the hosts hang at the bottom', () => {
    const access = (name: string, extra: Neighbor[] = []) => dev(name, {
      neighbors: [link('DIST-1', 'Te1/1/1', `Twe1/0/${name.slice(-1)}`), link('DIST-2', 'Te1/1/3', `Twe1/0/${name.slice(-1)}`), ...extra],
      attached: [1, 2, 3].flatMap(desk),
    });
    const dist = (name: string, address: string, other: string) => dev(name, {
      address,
      routes: learned('0.0.0.0/0', '10.0.1.2'),
      defaultNextHops: [{ address: '10.0.1.2', interface: 'Twe1/1/1' }, { address: '10.0.1.6', interface: 'Twe1/1/2' }],
      spanningTree: stp(name === 'DIST-1'),
      neighbors: [link('CORE-1', 'Twe1/1/1', 'Twe1/0/1'), link('CORE-2', 'Twe1/1/2', 'Twe1/0/1'), link(other, 'Twe1/0/23', 'Twe1/0/23'),
        link('ACC-1', 'Twe1/0/1', 'Te1/1/1'), link('ACC-2', 'Twe1/0/2', 'Te1/1/1'), link('ACC-3', 'Twe1/0/3', 'Te1/1/1')],
    });
    const core = (name: string, address: string, other: string, out: string) => dev(name, {
      address,
      routes: learned('10.10.0.0/24', '10.0.1.3'),
      neighbors: [link(other, 'Hu1/0/25', 'Hu1/0/25'), link('DIST-1', 'Twe1/0/1', 'Twe1/1/1'), link('DIST-2', 'Twe1/0/2', 'Twe1/1/1'),
        // Its out-of-band port, plugged into an access switch.
        link('ACC-1', 'Gi0/0', 'Gi1/0/47'), provider(out, 'Twe1/0/24')],
      // Servers on the core itself.
      attached: [30, 31, 32].map((i) => ({ ...host(i), port: `Twe1/0/${i}` })),
    });
    const roles = inferRoles([
      core('CORE-1', '10.0.1.2', 'CORE-2', '203.0.113.1'), core('CORE-2', '10.0.1.6', 'CORE-1', '203.0.113.5'),
      dist('DIST-1', '10.0.1.3', 'DIST-2'), dist('DIST-2', '10.0.1.5', 'DIST-1'),
      // The cores' management ports are on the first access switch.
      access('ACC-1', [link('CORE-1', 'Gi1/0/47', 'Gi0/0'), link('CORE-2', 'Gi1/0/48', 'Gi0/0')]), access('ACC-2'), access('ACC-3'),
    ]);
    expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual({
      'core-1': 'core', 'core-2': 'core', 'dist-1': 'distribution', 'dist-2': 'distribution', 'acc-1': 'access', 'acc-2': 'access', 'acc-3': 'access',
    });
    expect(roles.get('core-1')!.reasons).toEqual([
      'its own default route leaves the network for a provider (203.0.113.1)', 'learns routes from a routing protocol', '2 switches below it (DIST-1, DIST-2)',
    ]);
    expect(roles.get('dist-2')!.reasons).toEqual(['below CORE-1, CORE-2, with 3 switches below it (ACC-1, ACC-2, ACC-3)']);
    // A cable into a core's management port puts the switch no higher.
    expect(roles.get('acc-1')!.reasons).toEqual(['below DIST-1, DIST-2, with no switch below it']);
  });

  it('calls nothing distribution in a network of two tiers', () => {
    const core = (name: string, other: string) => dev(name, {
      spanningTree: stp(name === 'CORE-A'),
      neighbors: [link(other, 'Te1/0/48', 'Te1/0/48'), link('FW-1', 'Te1/0/47', 'port1', 'firewall'),
        link('ACC-1', 'Te1/0/1', 'Te1/1/1'), link('ACC-2', 'Te1/0/2', 'Te1/1/1'), link('ACC-3', 'Te1/0/3', 'Te1/1/1')],
    });
    const access = (name: string) => dev(name, { neighbors: [link('CORE-A', 'Te1/1/1', 'Te1/0/1'), link('CORE-B', 'Te1/1/2', 'Te1/0/1')], attached: [1, 2].flatMap(desk) });
    const roles = inferRoles([core('CORE-A', 'CORE-B'), core('CORE-B', 'CORE-A'), access('ACC-1'), access('ACC-2'), access('ACC-3'), dev('FW-1', { class: 'firewall' })]);
    expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual({
      'core-a': 'core', 'core-b': 'core', 'acc-1': 'access', 'acc-2': 'access', 'acc-3': 'access', 'fw-1': 'firewall',
    });
    expect(roles.get('core-b')!.reasons).toEqual(['cabled to a firewall or a router (FW-1)', '3 switches below it (ACC-1, ACC-2, ACC-3)']);
  });

  it('finds the top of two tiers from the cabling alone, where nothing else says', () => {
    // No spanning tree read, no routes, no firewall heard, names that say nothing.
    const spoke = (name: string) => dev(name, { neighbors: [link('SW-0', 'Gi0/24', 'Gi0/1')] });
    const roles = inferRoles([dev('SW-0', { neighbors: [link('SW-1', 'Gi0/1', 'Gi0/24'), link('SW-2', 'Gi0/2', 'Gi0/24'), link('SW-3', 'Gi0/3', 'Gi0/24')] }), spoke('SW-1'), spoke('SW-2'), spoke('SW-3')]);
    expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual({ 'sw-0': 'core', 'sw-1': 'access', 'sw-2': 'access', 'sw-3': 'access' });
    expect(roles.get('sw-0')!.reasons).toEqual(['cabled to more of the switches found than any other is (3)', '3 switches below it (SW-1, SW-2, SW-3)']);
    // Two switches and nothing to tell them apart: neither is called anything.
    expect(rolesOf([dev('SW-1', { neighbors: [link('SW-2', 'Gi0/1', 'Gi0/1')] }), dev('SW-2', { neighbors: [link('SW-1', 'Gi0/1', 'Gi0/1')] })])).toEqual({});
    // Nor is the middle of a chain of three its top: either end may be.
    expect(rolesOf([
      dev('SW-1', { neighbors: [link('SW-2', 'Gi0/1', 'Gi0/1')] }),
      dev('SW-2', { neighbors: [link('SW-1', 'Gi0/1', 'Gi0/1'), link('SW-3', 'Gi0/2', 'Gi0/1')] }),
      dev('SW-3', { neighbors: [link('SW-2', 'Gi0/1', 'Gi0/2')] }),
    ])).toEqual({});
  });

  it('reads a single switch by itself, as before', () => {
    const fw = link('FW-1', 'Gi0/24', 'port1', 'firewall');
    // The network leaves through it and nothing is below it: no core.
    expect(rolesOf([dev('SW-1', { neighbors: [fw] })])).toEqual({});
    expect(rolesOf([dev('SW-1', { neighbors: [fw], attached: [1, 2, 3, 4, 5, 6].map(host) })])).toEqual({ 'sw-1': 'access' });
    expect(inferRoles([dev('SW-1', { neighbors: [fw], attached: [1, 2, 3, 4, 5, 6].map(host) })]).get('sw-1')!.reasons).toEqual(['6 hosts plugged straight in', '1 switch or router neighbour']);
    expect(rolesOf([dev('SW-1')])).toEqual({});
  });

  it('takes the other half of a core pair for a core where only one shows the way out', () => {
    const roles = rolesOf([
      dev('SW-A', { address: '10.0.0.1', routes: learned('10.9.0.0/24', '10.0.0.9'),
        neighbors: [link('SW-B', 'Te1/1', 'Te1/1'), link('SW-C', 'Te1/2', 'Te1/1'), provider('203.0.113.9', 'Te1/8')] }),
      // No way out of its own, cabled to what the first is cabled to, and routing as it does.
      dev('SW-B', { address: '10.0.0.2', routes: learned('10.9.0.0/24', '10.0.0.9'),
        neighbors: [link('SW-A', 'Te1/1', 'Te1/1'), link('SW-C', 'Te1/2', 'Te1/2')] }),
      dev('SW-C', { neighbors: [link('SW-A', 'Te1/1', 'Te1/2'), link('SW-B', 'Te1/2', 'Te1/2')], attached: [1, 2, 3].flatMap(desk) }),
    ]);
    expect(roles).toEqual({ 'sw-a': 'core', 'sw-b': 'core', 'sw-c': 'access' });
  });

  it('leaves a switch full of hosts an access switch with one more chained off it', () => {
    const roles = inferRoles([
      dev('SW-TOP', { spanningTree: stp(true), neighbors: [link('SW-FLOOR', 'Gi0/1', 'Gi1/0/48'), link('SW-OTHER', 'Gi0/2', 'Gi0/24')] }),
      dev('SW-FLOOR', { neighbors: [link('SW-TOP', 'Gi1/0/48', 'Gi0/1'), link('SW-DESK', 'Gi1/0/47', 'Gi0/8')], attached: [1, 2, 3, 4, 5].flatMap(desk) }),
      dev('SW-DESK', { neighbors: [link('SW-FLOOR', 'Gi0/8', 'Gi1/0/47')] }),
      dev('SW-OTHER', { neighbors: [link('SW-TOP', 'Gi0/24', 'Gi0/2')] }),
    ]);
    expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual({ 'sw-top': 'core', 'sw-floor': 'access', 'sw-desk': 'access', 'sw-other': 'access' });
    expect(roles.get('sw-floor')!.reasons).toEqual(['below SW-TOP, with hosts on its own ports and one more switch chained off it (SW-DESK)']);
  });

  it('believes a name only where nothing a switch reports says', () => {
    // A chain with nothing read but the cabling: the one named a core is the top.
    const chain = inferRoles([
      dev('CORE-1', { neighbors: [link('SW-2', 'Gi0/1', 'Gi0/48')] }),
      dev('SW-2', { neighbors: [link('CORE-1', 'Gi0/48', 'Gi0/1'), link('SW-3', 'Gi0/1', 'Gi0/48'), link('SW-4', 'Gi0/2', 'Gi0/48')] }),
      dev('SW-3', { neighbors: [link('SW-2', 'Gi0/48', 'Gi0/1')] }),
      dev('SW-4', { neighbors: [link('SW-2', 'Gi0/48', 'Gi0/2')] }),
    ]);
    expect(Object.fromEntries([...chain].map(([k, v]) => [k, v.role]))).toEqual({ 'core-1': 'core', 'sw-2': 'distribution', 'sw-3': 'access', 'sw-4': 'access' });
    expect(chain.get('core-1')!.reasons[0]).toBe('named as a core switch, where nothing it reports says which switch is');
    // The top of what was found, named a distribution switch, with nothing
    // showing the network leaving through it: its core was not found.
    const found = (top: Partial<CrawledDevice>) => inferRoles([
      dev('DIST-1', { spanningTree: stp(true), neighbors: [link('ACC-1', 'Gi0/1', 'Gi0/48'), link('ACC-2', 'Gi0/2', 'Gi0/48')], ...top }),
      dev('ACC-1', { neighbors: [link('DIST-1', 'Gi0/48', 'Gi0/1')] }),
      dev('ACC-2', { neighbors: [link('DIST-1', 'Gi0/48', 'Gi0/2')] }),
    ]);
    expect(found({}).get('dist-1')).toEqual({ role: 'distribution', reasons: ['2 switches below it (ACC-1, ACC-2)', 'named as a distribution switch, and nothing shows the network leaving through it'] });
    // What it reports outweighs its name: the network leaves through this one.
    const leaves = found({ neighbors: [link('ACC-1', 'Gi0/1', 'Gi0/48'), link('ACC-2', 'Gi0/2', 'Gi0/48'), link('FW-1', 'Gi0/24', 'port1', 'firewall')] });
    expect(leaves.get('dist-1')!.role).toBe('core');
    // And a switch named a core that routes to another switch is below it.
    const below = rolesOf([
      dev('SW-HQ', { address: '10.0.0.1', neighbors: [link('CORE-BRANCH', 'Te1/1', 'Te1/1'), link('SW-X', 'Te1/2', 'Te1/1'), provider('203.0.113.9', 'Te1/8')] }),
      dev('CORE-BRANCH', { defaultNextHop: '10.0.0.1', neighbors: [link('SW-HQ', 'Te1/1', 'Te1/1'), link('SW-Y', 'Te1/2', 'Te1/1')] }),
      dev('SW-X', { neighbors: [link('SW-HQ', 'Te1/1', 'Te1/2')] }),
      dev('SW-Y', { neighbors: [link('CORE-BRANCH', 'Te1/1', 'Te1/2')] }),
    ]);
    expect(below).toEqual({ 'sw-hq': 'core', 'core-branch': 'distribution', 'sw-x': 'access', 'sw-y': 'access' });
  });

  /** Three tiers: two cores, two distribution switches that route to them, three access switches on both. */
  const campus = (cores: (name: string, address: string, other: string) => Partial<CrawledDevice>, onAccess: (name: string) => Neighbor[] = () => []) => {
    const access = (name: string) => dev(name, {
      neighbors: [link('DIST-1', 'Te1/1/1', `Twe1/0/${name.slice(-1)}`), link('DIST-2', 'Te1/1/3', `Twe1/0/${name.slice(-1)}`), ...onAccess(name)],
      attached: [1, 2, 3].flatMap(desk),
    });
    const dist = (name: string, address: string, other: string) => dev(name, {
      address,
      routes: learned('0.0.0.0/0', '10.0.1.2'),
      defaultNextHops: [{ address: '10.0.1.2', interface: 'Twe1/1/1' }, { address: '10.0.1.6', interface: 'Twe1/1/2' }],
      neighbors: [link('CORE-1', 'Twe1/1/1', 'Twe1/0/1'), link('CORE-2', 'Twe1/1/2', 'Twe1/0/1'), link(other, 'Twe1/0/23', 'Twe1/0/23'),
        link('ACC-1', 'Twe1/0/1', 'Te1/1/1'), link('ACC-2', 'Twe1/0/2', 'Te1/1/1'), link('ACC-3', 'Twe1/0/3', 'Te1/1/1')],
    });
    const core = (name: string, address: string, other: string) => dev(name, {
      address,
      neighbors: [link(other, 'Hu1/0/25', 'Hu1/0/25'), link('DIST-1', 'Twe1/0/1', 'Twe1/1/1'), link('DIST-2', 'Twe1/0/2', 'Twe1/1/1')],
      ...cores(name, address, other),
    });
    return [core('CORE-1', '10.0.1.2', 'CORE-2'), core('CORE-2', '10.0.1.6', 'CORE-1'), dist('DIST-1', '10.0.1.3', 'DIST-2'), dist('DIST-2', '10.0.1.5', 'DIST-1'),
      access('ACC-1'), access('ACC-2'), access('ACC-3')];
  };
  const threeTiers = { 'core-1': 'core', 'core-2': 'core', 'dist-1': 'distribution', 'dist-2': 'distribution', 'acc-1': 'access', 'acc-2': 'access', 'acc-3': 'access' };
  /** A branch router, a voice gateway or a guest firewall on a port of the second access switch. */
  const routerOn = (name: string) => (name === 'ACC-2' ? [link('R1', 'Gi1/0/10', 'Gi0/0', 'router')] : []);

  it('keeps a core pair at the top where each distribution switch has more switches on it than a core', () => {
    // Nothing but cables: a firewall on the core pair, three distribution
    // pairs, eight access switches on each pair.
    const pairs = ['A', 'B', 'C'];
    const dists = pairs.flatMap((p) => [`NODE-${p}1`, `NODE-${p}2`]);
    const top = (name: string, other: string) => dev(name, {
      neighbors: [link(other, 'Te1/0/48', 'Te1/0/48'), link('FW-1', 'Te1/0/47', 'port1', 'firewall'), ...dists.map((d, i) => link(d, `Te1/0/${i + 1}`, 'Te1/1/1'))],
    });
    const under = (p: string) => Array.from({ length: 8 }, (_, i) => `SW-${p}${i + 1}`);
    const middle = (p: string, n: 1 | 2) => dev(`NODE-${p}${n}`, {
      neighbors: [link('TOP-1', 'Te1/1/1', 'Te1/0/1'), link('TOP-2', 'Te1/1/2', 'Te1/0/1'), link(`NODE-${p}${3 - n}`, 'Te1/1/4', 'Te1/1/4'),
        ...under(p).map((s, i) => link(s, `Gi1/0/${i + 1}`, 'Gi1/0/49'))],
    });
    const leaf = (p: string) => under(p).map((s) => dev(s, { neighbors: [link(`NODE-${p}1`, 'Gi1/0/49', 'Gi1/0/1'), link(`NODE-${p}2`, 'Gi1/0/50', 'Gi1/0/1')] }));
    const roles = rolesOf([top('TOP-1', 'TOP-2'), top('TOP-2', 'TOP-1'), ...pairs.flatMap((p) => [middle(p, 1), middle(p, 2), ...leaf(p)]), dev('FW-1', { class: 'firewall' })]);
    expect([roles['top-1'], roles['top-2']]).toEqual(['core', 'core']);
    expect(dists.map((d) => roles[d.toLowerCase()])).toEqual(dists.map(() => 'distribution'));
    expect(pairs.flatMap(under).every((s) => roles[s.toLowerCase()] === 'access')).toBe(true);
  });

  it('does not take an access switch for the top by a router plugged into it', () => {
    // The cores are told by their own way out. A router on one access
    // switch leaves the three access switches alike.
    const out = (name: string, _address: string, other: string): Partial<CrawledDevice> => ({
      routes: learned('10.10.0.0/24', '10.0.1.3'),
      neighbors: [link(other, 'Hu1/0/25', 'Hu1/0/25'), link('DIST-1', 'Twe1/0/1', 'Twe1/1/1'), link('DIST-2', 'Twe1/0/2', 'Twe1/1/1'),
        provider(name === 'CORE-1' ? '203.0.113.1' : '203.0.113.5', 'Twe1/0/24')],
    });
    const roles = inferRoles(campus(out, routerOn));
    expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual(threeTiers);
    expect(roles.get('acc-2')!.reasons).toEqual(roles.get('acc-3')!.reasons);
    expect(roles.get('core-1')!.reasons).toEqual([
      'its own default route leaves the network for a provider (203.0.113.1)', 'learns routes from a routing protocol', '2 switches below it (DIST-1, DIST-2)',
    ]);
    // The cores told only by what they route: their default route goes to
    // a firewall no cable was heard to, and nothing else says where the
    // network leaves. The router on the access switch does not say it.
    const routing = (): Partial<CrawledDevice> => ({ routes: learned('10.10.0.0/24', '10.0.1.3'), defaultNextHop: '10.0.9.1' });
    expect(rolesOf(campus(routing, routerOn))).toEqual(threeTiers);
    expect(rolesOf(campus(routing))).toEqual(threeTiers);

    // Two tiers: the cores are a root and its other half on one firewall.
    const core = (name: string, other: string) => dev(name, {
      spanningTree: stp(name === 'CORE-A'),
      neighbors: [link(other, 'Te1/0/48', 'Te1/0/48'), link('FW-1', 'Te1/0/47', 'port1', 'firewall'),
        link('ACC-1', 'Te1/0/1', 'Te1/1/1'), link('ACC-2', 'Te1/0/2', 'Te1/1/1'), link('ACC-3', 'Te1/0/3', 'Te1/1/1')],
    });
    const access = (name: string) => dev(name, { neighbors: [link('CORE-A', 'Te1/1/1', 'Te1/0/1'), link('CORE-B', 'Te1/1/2', 'Te1/0/1'), ...routerOn(name)], attached: [1, 2].flatMap(desk) });
    const two = inferRoles([core('CORE-A', 'CORE-B'), core('CORE-B', 'CORE-A'), access('ACC-1'), access('ACC-2'), access('ACC-3')]);
    expect(Object.fromEntries([...two].map(([k, v]) => [k, v.role]))).toEqual({ 'core-a': 'core', 'core-b': 'core', 'acc-1': 'access', 'acc-2': 'access', 'acc-3': 'access' });
    expect(two.get('core-a')!.reasons.at(-1)).toBe('3 switches below it (ACC-1, ACC-2, ACC-3)');
    expect(two.get('acc-2')!.reasons).toEqual(two.get('acc-3')!.reasons);

    // Nothing read but the cabling, and two of the spokes cabled to each
    // other as well: the switch with the most switches on it is still
    // the top, whichever spoke the router is on.
    const hub = dev('SW-0', { neighbors: [link('SW-1', 'Gi0/1', 'Gi0/24'), link('SW-2', 'Gi0/2', 'Gi0/24'), link('SW-3', 'Gi0/3', 'Gi0/24'), link('SW-4', 'Gi0/4', 'Gi0/24')] });
    const spoke = (name: string, more: Neighbor[] = []) => dev(name, { neighbors: [link('SW-0', 'Gi0/24', 'Gi0/1'), ...more] });
    const r1 = link('R1', 'Gi0/10', 'Gi0/0', 'router');
    const quiet = { 'sw-0': 'core', 'sw-1': 'access', 'sw-2': 'access', 'sw-3': 'access', 'sw-4': 'access' };
    expect(rolesOf([hub, spoke('SW-1', [r1]), spoke('SW-2'), spoke('SW-3'), spoke('SW-4')])).toEqual(quiet);
    expect(rolesOf([hub, spoke('SW-1'), spoke('SW-2'), spoke('SW-3', [link('SW-4', 'Gi0/23', 'Gi0/23'), r1]), spoke('SW-4', [link('SW-3', 'Gi0/23', 'Gi0/23')])])).toEqual(quiet);

    // Two switches, the root and one more with the router on it: as they
    // are without the router.
    const site = (more: Neighbor[]) => rolesOf([
      dev('SW-MAIN', { spanningTree: stp(true), neighbors: [link('SW-FLOOR', 'Te1/1', 'Te1/1')] }),
      dev('SW-FLOOR', { spanningTree: stp(false), neighbors: [link('SW-MAIN', 'Te1/1', 'Te1/1'), ...more] }),
    ]);
    expect(site([r1])).toEqual(site([]));
    expect(site([])).toEqual({ 'sw-main': 'core', 'sw-floor': 'access' });
  });

  it('still takes a cable to a firewall for the way out where nothing weighs more', () => {
    // A layer-2 core on the firewall, and one switch at the edge of the
    // cabling that routes: the core is still the top.
    const spoke = (name: string, over: Partial<CrawledDevice> = {}) => dev(name, { neighbors: [link('SW-MAIN', 'Gi0/24', 'Gi0/1')], ...over });
    expect(rolesOf([
      dev('SW-MAIN', { neighbors: [link('FW-1', 'Gi0/48', 'port1', 'firewall'), link('SW-1', 'Gi0/1', 'Gi0/24'), link('SW-2', 'Gi0/2', 'Gi0/24'), link('SW-L3', 'Gi0/3', 'Gi0/24')] }),
      spoke('SW-1'), spoke('SW-2'), spoke('SW-L3', { routes: learned('10.9.0.0/24', '10.0.0.9') }),
    ])).toEqual({ 'sw-main': 'core', 'sw-1': 'access', 'sw-2': 'access', 'sw-l3': 'access' });
    // A second core that is no root, on a firewall of its own, with
    // switches of its own below it: a core beside the first.
    const own = (name: string, core: string) => dev(name, { neighbors: [link(core, 'Gi0/24', 'Gi0/1')] });
    expect(rolesOf([
      dev('CORE-A', { spanningTree: stp(true), neighbors: [link('CORE-B', 'Te1/1', 'Te1/1'), link('FW-A', 'Te1/8', 'port1', 'firewall'), link('SW-1', 'Gi0/1', 'Gi0/24'), link('SW-2', 'Gi0/2', 'Gi0/24')] }),
      dev('CORE-B', { spanningTree: stp(false), neighbors: [link('CORE-A', 'Te1/1', 'Te1/1'), link('FW-B', 'Te1/8', 'port1', 'firewall'), link('SW-3', 'Gi0/1', 'Gi0/24'), link('SW-4', 'Gi0/2', 'Gi0/24')] }),
      own('SW-1', 'CORE-A'), own('SW-2', 'CORE-A'), own('SW-3', 'CORE-B'), own('SW-4', 'CORE-B'),
    ])).toEqual({ 'core-a': 'core', 'core-b': 'core', 'sw-1': 'access', 'sw-2': 'access', 'sw-3': 'access', 'sw-4': 'access' });
  });

  it('takes a core that learns its default route from the other core for a core', () => {
    // Only the first core faces the firewall and hands the default route
    // on: the second learns it from the first, across the cable between
    // them, and is cabled to what the first is cabled to.
    const pair = (name: string): Partial<CrawledDevice> => (name === 'CORE-1'
      ? { routes: learned('10.10.0.0/24', '10.0.1.3'), defaultNextHop: '10.0.9.1',
        neighbors: [link('CORE-2', 'Hu1/0/25', 'Hu1/0/25'), link('DIST-1', 'Twe1/0/1', 'Twe1/1/1'), link('DIST-2', 'Twe1/0/2', 'Twe1/1/1'), link('FW-1', 'Twe1/0/24', 'port1', 'firewall')] }
      : { routes: learned('0.0.0.0/0', '10.0.1.2'), defaultNextHop: '10.0.1.2' });
    const roles = inferRoles(campus(pair));
    expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual(threeTiers);
    expect(roles.get('core-2')!.reasons).toEqual(['learns routes from a routing protocol', '2 switches below it (DIST-1, DIST-2)']);
    // A switch that routes to the core and shares nothing below with it
    // is below it, as before: an access switch that routes.
    const routed = rolesOf([
      dev('SW-A', { address: '10.0.0.1', routes: learned('10.9.0.0/24', '10.0.0.9'),
        neighbors: [link('SW-B', 'Te1/1', 'Te1/1'), link('SW-C', 'Te1/2', 'Te1/1'), provider('203.0.113.9', 'Te1/8')] }),
      dev('SW-B', { routes: learned('0.0.0.0/0', '10.0.0.1'), defaultNextHop: '10.0.0.1', neighbors: [link('SW-A', 'Te1/1', 'Te1/1')], attached: [1, 2, 3].flatMap(desk) }),
      dev('SW-C', { neighbors: [link('SW-A', 'Te1/1', 'Te1/2')], attached: [1, 2, 3].flatMap(desk) }),
    ]);
    expect(routed).toEqual({ 'sw-a': 'core', 'sw-b': 'access', 'sw-c': 'access' });
  });

  describe('on a leaf-spine fabric', () => {
    const spineNames = (n: number) => Array.from({ length: n }, (_, i) => `S${i + 1}`);
    const leafNames = (n: number) => Array.from({ length: n }, (_, i) => `L${i + 1}`);
    type More = (name: string) => Partial<CrawledDevice> & { also?: Neighbor[] };
    /** Every leaf cabled to every spine, on names that say nothing. */
    const fabric = (spines: number, leaves: number, more: More = () => ({})): CrawledDevice[] => {
      const of = (name: string, neighbors: Neighbor[]) => {
        const { also = [], ...over } = more(name);
        return dev(name, { neighbors: [...neighbors, ...also], ...over });
      };
      return [
        ...spineNames(spines).map((s, i) => of(s, leafNames(leaves).map((l, k) => link(l, `Eth1/${k + 1}`, `Eth1/${49 + i}`)))),
        ...leafNames(leaves).map((l, k) => of(l, spineNames(spines).map((s, i) => link(s, `Eth1/${49 + i}`, `Eth1/${k + 1}`)))),
      ];
    };
    const all = (names: string[], role: string) => Object.fromEntries(names.map((n) => [n.toLowerCase(), role]));
    const expected = (spines: number, leaves: number) => ({ ...all(spineNames(spines), 'core'), ...all(leafNames(leaves), 'access') });
    const hosts = (on: string[]): More => (name) => (on.includes(name) ? { attached: [1, 2, 3].flatMap(desk) } : {});
    const vxlan = { tunnels: [{ kind: 'vxlan', name: 'nve1', local: '10.1.1.1', remote: '10.1.1.2', peer: null }] };

    it('takes the spines for the core and every leaf for one role, a border leaf too', () => {
      // The network leaves by two of the leaves: a firewall on each, a
      // provider's route on one, both learning routes, and a cable between them.
      const border: More = (name) => {
        const route = { routes: learned('10.9.0.0/24', '10.0.0.9') };
        if (name === 'L1') return { ...route, also: [link('FW-1', 'Eth1/1', 'port1', 'firewall'), link('L2', 'Eth1/48', 'Eth1/48'), provider('203.0.113.1', 'Eth1/2')] };
        if (name === 'L2') return { ...route, also: [link('FW-2', 'Eth1/1', 'port1', 'firewall'), link('L1', 'Eth1/48', 'Eth1/48')] };
        return { ...route, ...hosts(['L3', 'L4'])(name) };
      };
      const roles = inferRoles(fabric(2, 4, border));
      expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual(expected(2, 4));
      expect(roles.get('s1')!.reasons).toEqual(['a spine of a fabric, with 4 leaves on it (L1, L2, L3, L4)']);
      expect(roles.get('l1')!.reasons).toEqual(['a leaf of a fabric, on 2 spines (S1, S2)']);
      // Every leaf one of a pair.
      const paired: More = (name) => {
        const n = Number(name.slice(1));
        const mate = `L${n % 2 ? n + 1 : n - 1}`;
        const own = border(name);
        return name.startsWith('L') ? { ...own, also: [...(own.also ?? []).filter((x) => x.class !== 'switch'), link(mate, 'Eth1/48', 'Eth1/48')] } : own;
      };
      expect(rolesOf(fabric(2, 4, paired))).toEqual(expected(2, 4));
      expect(rolesOf(fabric(4, 6, paired))).toEqual(expected(4, 6));
    });

    it('is told by its cabling with more spines than leaves, with a link down and with a leaf not read', () => {
      expect(rolesOf(fabric(3, 2, hosts(['L1', 'L2'])))).toEqual(expected(3, 2));
      // One leaf's cable to one of four spines is gone.
      const down = fabric(4, 5, (n) => (n === 'L1' ? { also: [link('FW-1', 'Eth1/1', 'port1', 'firewall')] } : {}))
        .map((d) => ({ ...d, neighbors: d.neighbors.filter((n) => !(d.hostname === 'L3' && n.shortName === 'S4') && !(d.hostname === 'S4' && n.shortName === 'L3')) }));
      expect(rolesOf(down)).toEqual(expected(4, 5));
      // The last leaf was not logged in to: the others are what they are.
      const unread = rolesOf(fabric(2, 4, border1).filter((d) => d.hostname !== 'L4'));
      expect(unread).toEqual(expected(2, 3));
    });
    const border1: More = (name) => (name === 'L1' ? { also: [provider('203.0.113.1', 'Eth1/2')], routes: learned('10.9.0.0/24', '10.0.0.9') } : {});

    it('is told by its tunnels, whatever else hangs on the leaves', () => {
      const trunk = (...ports: string[]) => ({ portVlans: ports.map((port) => ({ port, mode: 'trunk' as const, vlan: 1, trunkVlans: [] })) });
      // Three leaves, the first the way out; an access switch on a trunk to
      // each of the other two; and one more switch chained off that.
      const devices = fabric(2, 3, (name) => {
        if (!name.startsWith('L')) return { routes: learned('10.9.0.0/24', '10.0.0.9') };
        if (name === 'L1') return { ...vxlan, also: [link('FW-1', 'Eth1/1', 'port1', 'firewall'), provider('203.0.113.1', 'Eth1/2')] };
        return { ...vxlan, ...trunk('Eth1/10'), also: [link('SW-A', 'Eth1/10', `Te1/${name.slice(1)}`)] };
      });
      devices.push(dev('SW-A', { ...trunk('Te1/2', 'Te1/3', 'Gi0/1'), neighbors: [link('L2', 'Te1/2', 'Eth1/10'), link('L3', 'Te1/3', 'Eth1/10'), link('SW-B', 'Gi0/1', 'Gi0/24')] }));
      devices.push(dev('SW-B', { neighbors: [link('SW-A', 'Gi0/24', 'Gi0/1')] }));
      const roles = inferRoles(devices);
      expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual({ ...expected(2, 3), 'sw-a': 'distribution', 'sw-b': 'access' });
      expect(roles.get('l2')!.reasons).toEqual(['a leaf of a fabric, on 2 spines (S1, S2)', 'one end of VXLAN tunnels']);
      // With only two leaves the access switch is cabled to both of them, as a spine is, and is none.
      const two = fabric(2, 2, (name) => (name.startsWith('L') ? { ...vxlan, ...trunk('Eth1/10'), also: [link('SW-A', 'Eth1/10', 'Te1/1')] } : {}));
      two.push(dev('SW-A', { neighbors: [link('L1', 'Te1/1', 'Eth1/10'), link('L2', 'Te1/2', 'Eth1/10')] }));
      expect(rolesOf(two)).toEqual({ ...expected(2, 2), 'sw-a': 'access' });
    });

    it('is not a campus whose distribution switches are not cabled together', () => {
      // The same cabling as two spines and five leaves of which two are a pair.
      const alone = (devices: CrawledDevice[]) => devices.map((d) => ({ ...d, neighbors: d.neighbors.filter((n) => !(d.hostname.startsWith('DIST') && n.shortName.startsWith('DIST'))) }));
      const out = (name: string, _address: string, other: string): Partial<CrawledDevice> => ({
        routes: learned('10.10.0.0/24', '10.0.1.3'),
        neighbors: [link(other, 'Hu1/0/25', 'Hu1/0/25'), link('DIST-1', 'Twe1/0/1', 'Twe1/1/1'), link('DIST-2', 'Twe1/0/2', 'Twe1/1/1'),
          provider(name === 'CORE-1' ? '203.0.113.1' : '203.0.113.5', 'Twe1/0/24')],
      });
      expect(rolesOf(alone(campus(out)))).toEqual(threeTiers);
      // By where the distribution switches send the rest, whatever the names say.
      const nameless = (devices: CrawledDevice[]): CrawledDevice[] => JSON.parse(JSON.stringify(devices).replace(/CORE-/g, 'X-').replace(/DIST-/g, 'Y-').replace(/ACC-/g, 'Z-'));
      const tiers = { 'x-1': 'core', 'x-2': 'core', 'y-1': 'distribution', 'y-2': 'distribution', 'z-1': 'access', 'z-2': 'access', 'z-3': 'access' };
      expect(rolesOf(nameless(alone(campus(out))))).toEqual(tiers);
      // And by the ports: routed towards the cores and trunks towards the access switches.
      const ports = alone(campus(out)).map((d) => (d.hostname.startsWith('DIST')
        ? { ...d, defaultNextHops: undefined, portVlans: [1, 2, 3].map((i) => ({ port: `Twe1/0/${i}`, mode: 'trunk' as const, vlan: 1, trunkVlans: [] as number[] })).concat([1, 2].map((i) => ({ port: `Twe1/1/${i}`, mode: 'routed' as never, vlan: null as never, trunkVlans: [] as number[] }))) }
        : d));
      expect(rolesOf(nameless(ports))).toEqual(tiers);
    });

    it('is not a campus that bridges all the way up, whose aggregation switches are not cabled together', () => {
      const hang = ['N3', 'N4', 'N5', 'N6'];
      const trunks = (n: number) => Array.from({ length: n }, (_, i) => ({ port: `Te1/${i + 1}`, mode: 'trunk' as const, vlan: 1, trunkVlans: [] }));
      const devices = (portVlans: boolean): CrawledDevice[] => {
        const said = (n: number) => (portVlans ? { portVlans: trunks(n) } : {});
        const top = (name: string, other: string) => dev(name, {
          routes: learned('10.9.0.0/24', '10.0.0.9'),
          neighbors: [link('AG1', 'Te1/1', name === 'N1' ? 'Te1/5' : 'Te1/6'), link('AG2', 'Te1/2', name === 'N1' ? 'Te1/5' : 'Te1/6'), link(other, 'Te1/3', 'Te1/3'), link('FW-1', 'Te1/4', 'port1', 'firewall')],
          ...said(3),
        });
        // Their default gateway is an address the pair above shares, which neither lists.
        const middle = (name: string, n: number) => dev(name, {
          defaultNextHop: '10.0.99.1', ...said(6),
          neighbors: [...hang.map((x, i) => link(x, `Te1/${i + 1}`, `Te1/${n}`)), link('N1', 'Te1/5', `Te1/${n}`), link('N2', 'Te1/6', `Te1/${n}`)],
        });
        return [top('N1', 'N2'), top('N2', 'N1'), middle('AG1', 1), middle('AG2', 2),
          ...hang.map((x, i) => dev(x, { neighbors: [link('AG1', 'Te1/1', `Te1/${i + 1}`), link('AG2', 'Te1/2', `Te1/${i + 1}`)], attached: [1, 2, 3].flatMap(desk) }))];
      };
      const tiers = { n1: 'core', n2: 'core', ag1: 'distribution', ag2: 'distribution', ...all(hang, 'access') };
      expect(rolesOf(devices(true))).toEqual(tiers);
      // And with nothing read of what the ports carry.
      expect(rolesOf(devices(false))).toEqual(tiers);
    });

    it('is not a campus whose cores and access switches are the ends of its tunnels', () => {
      const cores = ['CORE-1', 'CORE-2'];
      const dists = ['DIST-1', 'DIST-2'];
      const access = ['ACC-1', 'ACC-2', 'ACC-3', 'ACC-4', 'ACC-5', 'ACC-6'];
      const route = { routes: learned('10.9.0.0/24', '10.0.0.9') };
      const ends = [...cores, ...access];
      const devices = (rename = (n: string) => n) => [
        ...dists.map((d, i) => dev(rename(d), { ...route, neighbors: ends.map((e, k) => link(rename(e), `Te1/${k + 1}`, `Te1/${i + 1}`)) })),
        ...ends.map((e, k) => dev(rename(e), { ...route, ...vxlan, neighbors: [...dists.map((d, i) => link(rename(d), `Te1/${i + 1}`, `Te1/${k + 1}`)),
          ...(cores.includes(e) ? [provider('203.0.113.1', 'Te1/9')] : [])], ...(access.includes(e) ? { attached: [1, 2, 3].flatMap(desk) } : {}) })),
      ];
      expect(rolesOf(devices())).toEqual({ ...all(cores, 'core'), ...all(dists, 'distribution'), ...all(access, 'access') });
      // A data centre's border leaves are cabled the very same way, and the
      // names that say otherwise are gone: the tunnels are believed.
      const plain = (n: string) => n.replace('CORE', 'BL').replace('DIST', 'SP').replace('ACC', 'LF');
      expect(rolesOf(devices(plain))).toEqual({ ...all(cores.map(plain), 'access'), ...all(dists.map(plain), 'core'), ...all(access.map(plain), 'access') });
    });

    it('is one for each site or pod its tunnels join', () => {
      const route = { routes: learned('10.9.0.0/24', '10.0.0.9') };
      const site = (s: string, more: More = () => ({})) => {
        const at = (n: string) => `${s}-${n}`;
        return fabric(2, 4, (name) => {
          const { also = [], ...over } = more(at(name));
          return { ...route, ...(name.startsWith('L') ? vxlan : {}), ...over, also };
        }).map((d) => ({ ...d, hostname: at(d.hostname), neighbors: d.neighbors.map((n) => (/^[SL]\d$/.test(n.shortName) ? { ...n, shortName: at(n.shortName), deviceId: at(n.deviceId) } : n)) }));
      };
      const siteRoles = (s: string, spine = 'core') => ({ ...all([`${s}-S1`, `${s}-S2`], spine), ...all([1, 2, 3, 4].map((n) => `${s}-L${n}`), 'access') });
      // Two sites: a border leaf of each cabled to the other's, and a firewall on both.
      const border = (me: string, other: string): More => (name) => (name === me ? { also: [link(other, 'Eth1/40', 'Eth1/40'), link(`FW-${me[0]}`, 'Eth1/41', 'port1', 'firewall')] } : {});
      const two = [...site('A', border('A-L1', 'B-L1')), ...site('B', border('B-L1', 'A-L1'))];
      expect(rolesOf(two)).toEqual({ ...siteRoles('A'), ...siteRoles('B') });
      // A switch off the two border leaves, routed to both, is no spine of theirs.
      const outside = two.map((d) => (['A-L1', 'B-L1'].includes(d.hostname) ? { ...d, neighbors: [...d.neighbors, link('WAN-SW', 'Eth1/42', `Eth1/${d.hostname[0] === 'A' ? 1 : 2}`)] } : d));
      outside.push(dev('WAN-SW', { ...route, neighbors: [link('A-L1', 'Eth1/1', 'Eth1/42'), link('B-L1', 'Eth1/2', 'Eth1/42')] }));
      const beyond = inferRoles(outside);
      expect(beyond.get('wan-sw')!.reasons.join()).not.toMatch(/spine|fabric/);
      expect(rolesOf(outside)).toEqual({ ...siteRoles('A'), ...siteRoles('B'), 'wan-sw': beyond.get('wan-sw')!.role });
      // Two pods under a pair of super-spines.
      const supers = ['T1', 'T2'];
      const up: More = (name) => (/-S\d$/.test(name) ? { also: supers.map((x, i) => link(x, `Eth1/${60 + i}`, `Eth1/${name}`)) } : {});
      const pods = [...site('A', up), ...site('B', up), ...supers.map((x) => dev(x, { ...route, neighbors: ['A-S1', 'A-S2', 'B-S1', 'B-S2'].map((s) => link(s, `Eth1/${s}`, 'Eth1/60')) }))];
      const why = inferRoles(pods);
      expect(Object.fromEntries([...why].map(([k, v]) => [k, v.role]))).toEqual({ t1: 'core', t2: 'core', ...siteRoles('A', 'distribution'), ...siteRoles('B', 'distribution') });
      expect(why.get('t1')!.reasons).toEqual(['joins the 4 spines of several fabrics (A-S1, A-S2, B-S1, B-S2)']);
      expect(why.get('a-s1')!.reasons).toEqual(['a spine of a fabric, with 4 leaves on it (A-L1, A-L2, A-L3, A-L4)', 'below 2 switches that join it to other fabrics (T1, T2)']);
    });

    it('is not two tiers whose cores are not cabled together, which keep the reasons they had', () => {
      const devices = fabric(2, 4, (name) => (name.startsWith('S') ? { also: [link('FW-1', 'Eth1/30', 'port1', 'firewall')] } : hosts(['L1', 'L2', 'L3', 'L4'])(name)));
      const roles = inferRoles(devices);
      expect(Object.fromEntries([...roles].map(([k, v]) => [k, v.role]))).toEqual(expected(2, 4));
      expect(roles.get('s1')!.reasons).toEqual(['cabled to a firewall or a router (FW-1)', '4 switches below it (L1, L2, L3, L4)']);
    });

    it('hangs both leaves of a one-spine rack off the spine, whichever of them routes', () => {
      const rack = [
        dev('S1', { address: '10.0.0.1', routes: learned('10.1.0.0/24', '10.0.0.2'), neighbors: [link('L1', 'Eth0', 'swp51'), link('L2', 'Eth4', 'swp52')] }),
        dev('L1', { address: '10.0.0.2', routes: learned('10.2.0.0/24', '10.0.0.1'), neighbors: [link('S1', 'swp51', 'Eth0')] }),
        dev('L2', { address: '10.0.0.3', routes: learned('10.1.0.0/24', '10.0.0.1'), defaultNextHop: '10.0.0.1', neighbors: [link('S1', 'swp52', 'Eth4')] }),
      ];
      expect(rolesOf(rack)).toEqual({ s1: 'core', l1: 'access', l2: 'access' });
    });
  });

  it('keeps a core with a single distribution switch under it at the top', () => {
    // The core routes by static routes alone and is no root; everything
    // else speaks for the switch below it, whose default route goes to the
    // core and nowhere else.
    const site = (top: string, below: string, over: Partial<CrawledDevice> | null) => {
      const acc = (n: number) => dev(`ACC-${n}`, { neighbors: [link(below, 'Gi0/24', `Gi0/${n}`)], attached: [1, 2, 3].flatMap(desk) });
      const core = dev(top, { address: '10.0.0.1', defaultNextHop: '10.0.9.1', neighbors: [link(below, 'Te1/1', 'Te1/1')], ...over });
      return rolesOf([
        ...(over ? [core] : []),
        dev(below, { address: '10.0.0.2', spanningTree: stp(true), routes: learned('10.9.0.0/24', '10.0.0.9'), defaultNextHop: '10.0.0.1',
          neighbors: [link(top, 'Te1/1', 'Te1/1'), ...[1, 2, 3].map((n) => link(`ACC-${n}`, `Gi0/${n}`, 'Gi0/24'))] }),
        acc(1), acc(2), acc(3),
      ]);
    };
    const access = { 'acc-1': 'access', 'acc-2': 'access', 'acc-3': 'access' };
    const toFirewall = { neighbors: [link('DIST-1', 'Te1/1', 'Te1/1'), link('FW-1', 'Te1/8', 'port1', 'firewall')] };
    expect(site('CORE-1', 'DIST-1', toFirewall)).toEqual({ 'core-1': 'core', 'dist-1': 'distribution', ...access });
    // Its name alone, and its cable to the firewall alone.
    expect(site('CORE-1', 'DIST-1', {})).toEqual({ 'core-1': 'core', 'dist-1': 'distribution', ...access });
    const unnamed = { neighbors: [link('SW-B', 'Te1/1', 'Te1/1'), link('FW-1', 'Te1/8', 'port1', 'firewall')] };
    expect(site('SW-A', 'SW-B', unnamed)).toEqual({ 'sw-a': 'core', 'sw-b': 'distribution', ...access });
  });
});
