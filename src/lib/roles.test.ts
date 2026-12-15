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
      // Two switch neighbours and two providers: three would make it distribution.
      dev('EDGE-SW', { neighbors: [nb('SW-A'), nb('SW-B'), wayOut('203.0.113.1'), wayOut('203.0.113.5')] }),
      dev('SW-A', { neighbors: [nb('EDGE-SW')] }),
      dev('SW-B', { neighbors: [nb('EDGE-SW')] }),
      // Four hosts an interface of it lists, each counted alone there: none is plugged into a port.
      dev('L3-SW', { attached: [1, 2, 3, 4].map((i) => ({ ...host(i), port: `Vlan${i}`, portKind: 'l3_interface' as const })) }),
    ]);
    expect(roles.has('edge-sw')).toBe(false);
    expect(roles.has('l3-sw')).toBe(false);
  });
});
