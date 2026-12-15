import { describe, expect, it } from 'vitest';

import type { CrawledDevice, Neighbor } from './ipc';
import { crawlFindings } from './crawlFindings';

const nb = (name: string, local: string, remote: string): Neighbor => ({
  deviceId: name, shortName: name, addresses: [], localInterface: local, remoteInterface: remote, platform: null,
  serial: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null,
});
const dev = (hostname: string, neighbors: Neighbor[], over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, address: '', addresses: [], probeTarget: '', class: 'switch', platform: null, serial: null, version: null,
  neighbors, hops: 0, reachedBy: 'ssh', attached: [], ...over,
});
const kinds = (f: ReturnType<typeof crawlFindings>) => f.map((x) => x.kind);

describe('crawl findings', () => {
  it('finds nothing wrong with a tidy tree', () => {
    const f = crawlFindings({ devices: [
      dev('CORE', [nb('ACC1', 'GigabitEthernet1/0/1', 'GigabitEthernet0/1')]),
      dev('ACC1', [nb('CORE', 'GigabitEthernet0/1', 'GigabitEthernet1/0/1')]),
    ] });
    expect(f).toEqual([]);
  });

  it('flags a link only one end reports', () => {
    const f = crawlFindings({ devices: [dev('CORE', [nb('ACC1', 'Gi1/0/1', 'Gi0/1')]), dev('ACC1', [])] });
    expect(kinds(f)).toEqual(['one-way']);
    expect(f[0]!.message).toBe('CORE sees ACC1 on Gi1/0/1, but ACC1 does not see CORE.');
  });

  it('does not call a link one-way when the far end was only reached over SNMP', () => {
    const f = crawlFindings({ devices: [dev('CORE', [nb('ACC1', 'Gi1/0/1', 'Gi0/1')]), dev('ACC1', [], { reachedBy: 'snmp' })] });
    expect(kinds(f)).not.toContain('one-way');
  });

  it('flags a loop that spanning tree does not break, and not one it does', () => {
    const triangle = (blocked: boolean) => [
      dev('A', [nb('B', 'Gi0/1', 'Gi0/1'), nb('C', 'Gi0/2', 'Gi0/1')]),
      dev('B', [nb('A', 'Gi0/1', 'Gi0/1'), nb('C', 'Gi0/2', 'Gi0/2')]),
      dev('C', [nb('A', 'Gi0/1', 'Gi0/2'), nb('B', 'Gi0/2', 'Gi0/2')], {
        spanningTree: blocked ? [{ instance: 'VLAN0001', vlan: 1, protocol: 'rstp', rootBridge: null, rootPriority: null, isRoot: false, rootPort: null, bridgeAddress: null,
          ports: [{ port: 'Gi0/2', role: 'Altn', state: 'BLK', cost: 4 }] }] : [],
      }),
    ];
    const open = crawlFindings({ devices: triangle(false) });
    expect(kinds(open)).toEqual(['loop']);
    expect(open[0]!.devices.sort()).toEqual(['A', 'B', 'C']);
    const broken = crawlFindings({ devices: triangle(true) });
    expect(kinds(broken)).toEqual(['blocked']);
    expect(broken[0]!.message).toMatch(/^B Gi0\/2 – C Gi0\/2 is blocked/);
  });

  it('treats two cables in a bundle as one link, and two unbundled as a loop', () => {
    const pair = (bundled: boolean) => [
      dev('A', [nb('B', 'Gi0/1', 'Gi0/1'), nb('B', 'Gi0/2', 'Gi0/2')], bundled ? { portChannels: [{ name: 'Po1', protocol: 'LACP', members: ['Gi0/1', 'Gi0/2'] }] } : {}),
      dev('B', [nb('A', 'Gi0/1', 'Gi0/1'), nb('A', 'Gi0/2', 'Gi0/2')], bundled ? { portChannels: [{ name: 'Po1', protocol: 'LACP', members: ['Gi0/1', 'Gi0/2'] }] } : {}),
    ];
    expect(kinds(crawlFindings({ devices: pair(true) }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: pair(false) }))).toEqual(['loop']);
  });

  it('flags a drawn link neither end saw, an up trunk nobody identified, and an orphan', () => {
    const f = crawlFindings({ devices: [
      dev('CORE', [], {
        ports: [
          { port: 'Gi0/9', description: '', status: 'connected', vlan: 'trunk', duplex: 'a-full', speed: '1000', media: '' },
          { port: 'Gi0/2', description: '', status: 'connected', vlan: '10', duplex: 'a-full', speed: '1000', media: '' },
        ],
        portVlans: [{ port: 'Gi0/9', mode: 'trunk', vlan: 1, trunkVlans: [] }, { port: 'Gi0/2', mode: 'access', vlan: 10, trunkVlans: [] }],
      }),
      dev('ACC9', []),
    ] }, [{ a: 'core', b: 'ACC9' }]);
    expect(kinds(f)).toEqual(['not-seen', 'unidentified', 'orphan', 'orphan']);
    expect(f[1]!.message).toBe('CORE Gi0/9 is an up trunk with no neighbour reporting on it.');
  });

  it('still flags an up trunk whose far end only a default route points through', () => {
    // The way out is an address beyond the port. It says nothing of what
    // the trunk is plugged into, which is what the finding is about.
    const wayOut: Neighbor = { ...nb('203.0.113.1', 'Gi0/9', ''), remoteInterface: null, class: 'router', discoveredBy: 'defaultRoute', addresses: [{ ip: '203.0.113.1', interface: null, isManagement: false }] };
    const core = (neighbors: Neighbor[]) =>
      dev('CORE', neighbors, {
        ports: [{ port: 'Gi0/9', description: '', status: 'connected', vlan: 'trunk', duplex: 'a-full', speed: '1000', media: '' }],
        portVlans: [{ port: 'Gi0/9', mode: 'trunk', vlan: 1, trunkVlans: [] }],
      });
    const f = crawlFindings({ devices: [core([wayOut])] });
    expect(kinds(f)).toEqual(['unidentified']);
    expect(f[0]!.message).toBe('CORE Gi0/9 is an up trunk with no neighbour reporting on it. Its default route leaves by this port to 203.0.113.1, which is an address beyond it and not what the port is plugged into.');
    // A device heard on the port identifies it, way out or not.
    expect(kinds(crawlFindings({ devices: [core([nb('EDGE-SW', 'Gi0/9', 'Gi0/1'), wayOut])] }))).not.toContain('unidentified');
  });

  it('leaves an up trunk out where one host is on it, and where every port of the switch is a trunk and no crowd is learned there', () => {
    const up = (name: string) => ({ port: name, description: '', status: 'connected', vlan: 'trunk', duplex: 'a-full', speed: '1000', media: '' });
    const trunk = (name: string) => ({ port: name, mode: 'trunk' as const, vlan: 1, trunkVlans: [10, 20] });
    const seen = (name: string, n: number) => Array.from({ length: n }, (_, i) => ({
      mac: `02:5e:00:00:${name.replace(/\D/g, '').padStart(2, '0')}:0${i + 1}`, port: name, portKind: 'switch_port' as const, address: null, vendor: null, hostname: null, class: null, portPopulation: n,
    }));
    // A switch whose default port profile carries every VLAN: each port
    // reads as a trunk, so the mode says nothing of what is plugged in.
    const everyPortATrunk = dev('USW-1', [{ ...nb('AP-HALL', 'Port 1', 'eth0'), class: 'access-point', discoveredBy: 'lldp' }], {
      ports: ['Port 1', 'Port 2', 'Port 3', 'Port 4'].map(up),
      portVlans: ['Port 1', 'Port 2', 'Port 3', 'Port 4'].map(trunk),
      // One host on port 2, three addresses on port 3, nothing learned on port 4.
      attached: [...seen('Port 2', 1), ...seen('Port 3', 3)],
    });
    const f = crawlFindings({ devices: [everyPortATrunk] });
    expect(f.filter((x) => x.kind === 'unidentified').map((x) => x.message)).toEqual([
      'USW-1 Port 3 is an up trunk with no neighbour reporting on it. 3 addresses are learned on it, so something there is bridging them.',
    ]);

    // A switch that tells trunks from access ports: a trunk is a statement,
    // and one with nothing learned on it is still reported. One host alone
    // on a trunk is a host, on any switch.
    const mixed = dev('ACC-1', [], {
      ports: [up('Gi0/9'), up('Gi0/10'), up('Gi0/11'), { ...up('Gi0/2'), vlan: '10' }],
      portVlans: [trunk('Gi0/9'), trunk('Gi0/10'), trunk('Gi0/11'), { port: 'Gi0/2', mode: 'access', vlan: 10, trunkVlans: [] }],
      attached: [...seen('GigabitEthernet0/9', 1), ...seen('Gi0/11', 2)],
    });
    expect(crawlFindings({ devices: [mixed] }).filter((x) => x.kind === 'unidentified').map((x) => x.message)).toEqual([
      'ACC-1 Gi0/10 is an up trunk with no neighbour reporting on it.',
      'ACC-1 Gi0/11 is an up trunk with no neighbour reporting on it. 2 addresses are learned on it, so something there is bridging them.',
    ]);
    // What is listed on an interface is a network, not what a port is plugged into.
    const routed = dev('ACC-2', [], {
      ports: [up('Gi0/9'), { ...up('Gi0/2'), vlan: '10' }],
      portVlans: [trunk('Gi0/9'), { port: 'Gi0/2', mode: 'access', vlan: 10, trunkVlans: [] }],
      attached: seen('Gi0/9', 1).map((a) => ({ ...a, portKind: 'l3_interface' as const, portPopulation: 0 })),
    });
    expect(crawlFindings({ devices: [routed] }).filter((x) => x.kind === 'unidentified')).toHaveLength(1);
  });

  it('takes nothing a device read in part did not say as a fault', () => {
    // The run was stopped before ACC1's neighbours were read: that it names
    // nobody is no one-way link, no orphan, no trunk left unidentified and
    // no drawn link gone.
    const cut = { reason: 'stopped' as const, notRead: ['neighbours'] };
    const trunk = {
      ports: [{ port: 'Gi0/9', description: '', status: 'connected', vlan: 'trunk', duplex: 'a-full', speed: '1000', media: '' }],
      portVlans: [{ port: 'Gi0/9', mode: 'trunk' as const, vlan: 1, trunkVlans: [] }],
    };
    const devices = (incomplete?: typeof cut) => [
      dev('CORE', [nb('ACC1', 'Gi1/0/1', 'Gi0/1')]),
      dev('ACC1', [], { ...trunk, ...(incomplete ? { incomplete } : {}) }),
      dev('ACC2', [], incomplete ? { incomplete } : {}),
    ];
    const drawn = [{ a: 'ACC1', b: 'ACC2' }];
    expect(kinds(crawlFindings({ devices: devices() }, drawn)).sort()).toEqual(['not-seen', 'one-way', 'orphan', 'unidentified']);
    expect(crawlFindings({ devices: devices(cut) }, drawn)).toEqual([]);
  });

  it('flags one address claimed by two different MACs', () => {
    // A static address typed onto a second machine, or a DHCP pool handing out
    // something already reserved. Intermittent, and invisible on a diagram.
    const at = (mac: string, port: string, address: string | null) =>
      ({ mac, port, address, vendor: null, hostname: null, class: null, portPopulation: 1 });
    const f = crawlFindings({ devices: [
      dev('SW1', [], { attached: [at('0000.5e00.5301', 'Gi0/3', '192.168.77.50')] }),
      dev('SW2', [], { attached: [at('0000.5e00.53ff', 'Gi0/7', '192.168.77.50')] }),
    ] });
    expect(kinds(f)).toEqual(['duplicate-ip']);
    expect(f[0]!.message).toMatch(/192\.168\.77\.50 is claimed by 2 different MACs/);
    expect(f[0]!.message).toMatch(/00:00:5e:00:53:01 on SW1 Gi0\/3/);
    expect(f[0]!.devices.sort()).toEqual(['SW1', 'SW2']);
  });

  it('does not call one device seen by two switches a duplicate address', () => {
    // The same MAC and the same address, learned by everything between it and
    // the seed. That is one device, which is the business.
    const at = (mac: string, port: string, address: string | null, portPopulation = 1) =>
      ({ mac, port, address, vendor: null, hostname: null, class: null, portPopulation });
    const f = crawlFindings({ devices: [
      dev('CORE', [], { attached: [at('0000.5e00.5301', 'Gi0/24', '192.168.77.50', 30)] }),
      dev('ACC', [], { attached: [at('0000.5e00.5301', 'Gi0/3', '192.168.77.50')] }),
    ] });
    expect(kinds(f)).not.toContain('duplicate-ip');
  });

  it('ignores devices whose address was never resolved', () => {
    const at = (mac: string, port: string) =>
      ({ mac, port, address: null, vendor: null, hostname: null, class: null, portPopulation: 1 });
    const f = crawlFindings({ devices: [
      dev('SW1', [], { attached: [at('0000.5e00.5301', 'Gi0/3')] }),
      dev('SW2', [], { attached: [at('0000.5e00.53ff', 'Gi0/7')] }),
    ] });
    expect(kinds(f)).not.toContain('duplicate-ip');
  });

  it('flags one MAC alone on two ports, but not one behind an uplink', () => {
    const at = (mac: string, port: string, portPopulation: number) => ({ mac, port, address: null, vendor: null, hostname: null, class: null, portPopulation });
    const f = crawlFindings({ devices: [
      dev('SW1', [], { attached: [at('0000.5e00.5301', 'Gi0/3', 1), at('0000.5e00.5399', 'Gi0/24', 30)] }),
      dev('SW2', [], { attached: [at('00:00:5E:00:53:01', 'GigabitEthernet0/7', 1), at('0000.5e00.5399', 'Gi0/5', 1)] }),
    ] });
    expect(kinds(f)).toEqual(['duplicate-mac']);
    expect(f[0]!.message).toBe('00:00:5e:00:53:01 is the only device on SW1 Gi0/3 and SW2 Gi0/7.');
  });

  it('flags a device on an access port that is not on the known list, by MAC or maker prefix', () => {
    const at = (mac: string, port: string, portPopulation: number, over: object = {}) =>
      ({ mac, port, address: null, vendor: null, hostname: null, class: null, portPopulation, ...over });
    const result = { devices: [
      dev('SW1', [], { attached: [
        at('0000.5e00.5301', 'Gi0/3', 1),
        at('0050.c200.0001', 'Gi0/4', 1),
        at('0000.5e00.5302', 'Gi0/5', 1, { address: '192.0.2.70', hostname: 'lab-pc-7' }),
        // Behind an uplink: which socket it is in is not known here.
        at('0000.5e00.5399', 'Gi0/24', 30),
      ] }),
    ] };
    const known = [{ value: '00005e005301', note: 'printer' }, { value: '0050c2', note: 'cameras' }];
    const f = crawlFindings(result, [], known);
    expect(kinds(f)).toEqual(['unknown-endpoint']);
    expect(f[0]!.severity).toBe('warning');
    expect(f[0]!.devices).toEqual(['SW1']);
    expect(f[0]!.message).toBe('00:00:5e:00:53:02 (lab-pc-7, 192.0.2.70) on SW1 Gi0/5 is not on the list of known devices.');
    // No list kept: nothing is unknown.
    expect(kinds(crawlFindings(result, [], []))).toEqual([]);
    expect(kinds(crawlFindings(result))).toEqual([]);
  });
});

describe('findings count cables, and ports that are sockets', () => {
  const wayOut = (address: string, local: string): Neighbor => ({ ...nb(address, local, ''), remoteInterface: null, class: 'router', discoveredBy: 'defaultRoute' });

  it('sees no loop in two firewalls that share a way out', () => {
    // Both on one switch, both with a default route to the same provider address.
    const f = crawlFindings({ devices: [
      dev('FW-A', [nb('SW1', 'internal1', 'Gi0/1'), wayOut('203.0.113.1', 'wan1')], { class: 'firewall' }),
      dev('FW-B', [nb('SW1', 'internal1', 'Gi0/2'), wayOut('203.0.113.1', 'wan1')], { class: 'firewall' }),
      dev('SW1', [nb('FW-A', 'Gi0/1', 'internal1'), nb('FW-B', 'Gi0/2', 'internal1')]),
    ] });
    expect(kinds(f)).toEqual([]);
  });

  it('does not call a device an orphan that manages another, or is managed by one, or has a way out', () => {
    const managed: Neighbor = { ...nb('FSW-1', '', ''), localInterface: null, remoteInterface: null, discoveredBy: 'fortiLink' };
    const f = crawlFindings({ devices: [
      dev('FW1', [wayOut('203.0.113.1', 'wan1')], { class: 'firewall', managed: [managed] }),
      dev('FSW-1', []),
    ] });
    expect(kinds(f)).toEqual([]);
  });

  it('reads one MAC alone on two places as a duplicate only where both are switch ports', () => {
    const seen = (port: string, portKind: 'switch_port' | 'l3_interface') => ({ mac: '0000.5e00.5340', port, address: null, vendor: null, hostname: null, class: null, portPopulation: 1, portKind });
    const known = [{ value: '00005e0053ff', note: 'something else' }];
    // A host a firewall lists alone on an interface, and the switch port it is plugged into.
    const one = crawlFindings({ devices: [
      dev('FW1', [], { class: 'unknown', attached: [seen('dmz', 'l3_interface')] }),
      dev('SW1', [], { attached: [seen('Gi0/7', 'switch_port')] }),
    ] }, [], known);
    expect(one.map((x) => [x.kind, x.devices])).toEqual([['unknown-endpoint', ['SW1']]]);
    const two = crawlFindings({ devices: [
      dev('SW2', [], { attached: [seen('Gi0/9', 'switch_port')] }),
      dev('SW1', [], { attached: [seen('Gi0/7', 'switch_port')] }),
    ] });
    expect(kinds(two)).toEqual(['duplicate-mac']);
  });
});
