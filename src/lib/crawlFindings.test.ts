import { describe, expect, it } from 'vitest';

import type { CrawledDevice, Neighbor } from './ipc';
import { crawlFindings, drawnCables } from './crawlFindings';

const nb = (name: string, local: string, remote: string): Neighbor => ({
  deviceId: name, shortName: name, addresses: [], localInterface: local, remoteInterface: remote, platform: null,
  serial: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null,
});
const dev = (hostname: string, neighbors: Neighbor[], over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, address: '', addresses: [], probeTarget: '', class: 'switch', platform: null, serial: null, version: null,
  neighbors, hops: 0, reachedBy: 'ssh', attached: [], ...over,
});
const kinds = (f: ReturnType<typeof crawlFindings>) => f.map((x) => x.kind);
type Port = NonNullable<CrawledDevice['spanningTree']>[number]['ports'][number];
/** One VLAN's spanning tree as a switch lists it: `fwd` forwards, `blk` is held back. */
const tree = (vlan: number | null, fwd: string[], blk: string[] = []): NonNullable<CrawledDevice['spanningTree']>[number] => ({
  instance: vlan === null ? 'CIST' : `VLAN${String(vlan).padStart(4, '0')}`, vlan, protocol: 'rstp', rootBridge: null, rootPriority: null, isRoot: false, rootPort: null, bridgeAddress: null,
  ports: [...fwd.map((port): Port => ({ port, role: 'Desg', state: 'FWD', cost: 4 })), ...blk.map((port): Port => ({ port, role: 'Altn', state: 'BLK', cost: 4 }))],
});
const bundle = (name: string, members: string[]) => ({ name, protocol: 'LACP', members });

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
    // Each switch was read, and each lists its own two ports.
    const triangle = (blocked: boolean) => [
      dev('A', [nb('B', 'Gi0/1', 'Gi0/1'), nb('C', 'Gi0/2', 'Gi0/1')], { spanningTree: [tree(1, ['Gi0/1', 'Gi0/2'])] }),
      dev('B', [nb('A', 'Gi0/1', 'Gi0/1'), nb('C', 'Gi0/2', 'Gi0/2')], { spanningTree: [tree(1, ['Gi0/1', 'Gi0/2'])] }),
      dev('C', [nb('A', 'Gi0/1', 'Gi0/2'), nb('B', 'Gi0/2', 'Gi0/2')], { spanningTree: [blocked ? tree(1, ['Gi0/1'], ['Gi0/2']) : tree(1, ['Gi0/1', 'Gi0/2'])] }),
    ];
    const open = crawlFindings({ devices: triangle(false) });
    expect(kinds(open)).toEqual(['loop']);
    expect(open[0]!.devices.sort()).toEqual(['A', 'B', 'C']);
    expect(open[0]!.message).toBe(
      'A, B, C are joined in a loop, and no port on it is blocked by spanning tree. Its cables: A Gi0/1 – B Gi0/1; A Gi0/2 – C Gi0/1; B Gi0/2 – C Gi0/2. Every port on it forwards in VLAN 1.',
    );
    const broken = crawlFindings({ devices: triangle(true) });
    expect(kinds(broken)).toEqual(['blocked']);
    expect(broken[0]!.message).toMatch(/^B Gi0\/2 – C Gi0\/2 is blocked/);
  });

  it('names a device the run did not log in to as its neighbours write it', () => {
    // Two of three switches were read; both report the third, which is
    // not among the devices. It is named as they name it. Its own spanning
    // tree was not read, so whether it blocks a port nobody can say.
    const two = (blocked: boolean) => [
      dev('ACC-1', [nb('DIST-1', 'Gi0/1', 'Gi0/1'), nb('DIST-2', 'Gi0/2', 'Gi0/1')], { spanningTree: [blocked ? tree(1, ['Gi0/1'], ['Gi0/2']) : tree(1, ['Gi0/1', 'Gi0/2'])] }),
      dev('DIST-1', [nb('ACC-1', 'Gi0/1', 'Gi0/1'), nb('DIST-2', 'Gi0/2', 'Gi0/2')], { spanningTree: [tree(1, ['Gi0/1', 'Gi0/2'])] }),
    ];
    const open = crawlFindings({ devices: two(false) });
    expect(kinds(open)).toEqual(['loop-unread']);
    expect(open[0]!.severity).toBe('info');
    expect([...open[0]!.devices].sort()).toEqual(['ACC-1', 'DIST-1', 'DIST-2']);
    expect(open[0]!.message).toMatch(/^ACC-1, DIST-1, DIST-2 are cabled in a ring\. Spanning tree was not read on DIST-2, so whether a port on it is blocked is not known\./);
    const broken = crawlFindings({ devices: two(true) });
    expect(kinds(broken)).toEqual(['blocked']);
    expect(broken[0]!.message).toMatch(/^ACC-1 Gi0\/2 – DIST-2 Gi0\/1 is blocked/);
    expect(broken[0]!.devices).toEqual(['ACC-1', 'DIST-2']);
  });

  it('treats two cables in a bundle as one link, and two unbundled as a loop', () => {
    const po = [bundle('Po1', ['Gi0/1', 'Gi0/2'])];
    const pair = (a: boolean, b: boolean) => [
      dev('A', [nb('B', 'Gi0/1', 'Gi0/1'), nb('B', 'Gi0/2', 'Gi0/2')], { spanningTree: [tree(1, a ? ['Po1'] : ['Gi0/1', 'Gi0/2'])], ...(a ? { portChannels: po } : {}) }),
      dev('B', [nb('A', 'Gi0/1', 'Gi0/1'), nb('A', 'Gi0/2', 'Gi0/2')], { spanningTree: [tree(1, b ? ['Po1'] : ['Gi0/1', 'Gi0/2'])], ...(b ? { portChannels: po } : {}) }),
    ];
    expect(kinds(crawlFindings({ devices: pair(true, true) }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: pair(false, false) }))).toEqual(['loop']);
    // One end's own table is enough: a bundle is one at both ends.
    expect(kinds(crawlFindings({ devices: pair(true, false) }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: pair(false, true) }))).toEqual([]);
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

  it('finds no orphan in a device that refused the login: nothing was read that says what it is cabled to', () => {
    const devices = [dev('CORE', [nb('ACC', 'Gi1/0/1', 'Gi0/1')]), dev('ACC', [nb('CORE', 'Gi0/1', 'Gi1/0/1')])];
    expect(crawlFindings({ devices: [...devices, dev('FW', [])] }).map((f) => f.kind)).toEqual(['orphan']);
    expect(crawlFindings({ devices: [...devices, dev('FW', [], { reachedBy: 'reported', refused: 'enable' })] })).toEqual([]);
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

describe('what a loop is concluded from', () => {
  const read = (ports: string[]) => ({ spanningTree: [tree(10, ports)] });

  it('is the spanning tree of every device of it, and no routed, management or firewall port', () => {
    // A ring of three on routed links: each switch runs spanning tree on
    // its access ports, and it lists none of the ports of the ring.
    const routed = (how: 'mode' | 'address') => ['A', 'B', 'C'].map((me, i, all) => {
      const others = all.filter((x) => x !== me);
      return dev(me, others.map((o, k) => nb(o, `Eth1/${k + 1}`, `Eth1/${all.filter((x) => x !== o).indexOf(me) + 1}`)), {
        ...read(['Eth1/9']),
        ...(how === 'mode'
          ? { portVlans: [1, 2].map((n) => ({ port: `Eth1/${n}`, mode: 'routed' as const, vlan: null, trunkVlans: [] })) }
          : { addresses: [1, 2].map((n) => ({ ip: `10.0.${i}.${n}`, interface: `Ethernet1/${n}`, isManagement: false })) }),
      });
    });
    expect(kinds(crawlFindings({ devices: routed('mode') }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: routed('address') }))).toEqual([]);
    // Nor where it runs none at all, as a spine does: nothing on it bridges.
    const spines = (how: 'mode' | 'address') => routed(how).map((d) => ({ ...d, spanningTree: [] }));
    expect(kinds(crawlFindings({ devices: spines('mode') }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: spines('address') }))).toEqual([]);

    // A firewall pair on one switch, joined by its heartbeat and by its
    // management ports.
    const fw = (me: string, peer: string, n: number) => dev(me, [nb('SW', 'port1', `Gi1/0/${n}`), nb('SW', 'mgmt', `Gi1/0/${n + 2}`), { ...nb(peer, 'ha1', 'ha1'), class: 'firewall' }], { class: 'firewall' });
    const sw = dev('SW', [1, 2, 3, 4].map((n) => ({ ...nb(n % 2 ? 'FW-1' : 'FW-2', `Gi1/0/${n}`, n < 3 ? 'port1' : 'mgmt'), class: 'firewall' as const })), read([1, 2, 3, 4].map((n) => `Gi1/0/${n}`)));
    expect(kinds(crawlFindings({ devices: [fw('FW-1', 'FW-2', 1), fw('FW-2', 'FW-1', 2), sw] }))).toEqual([]);

    // A core's out-of-band port in an access switch below it.
    const oob = [
      dev('CORE', [nb('ACC', 'Gi1/0/1', 'Gi1/0/1'), nb('ACC', 'mgmt0', 'Gi1/0/2')], read(['Gi1/0/1'])),
      dev('ACC', [nb('CORE', 'Gi1/0/1', 'Gi1/0/1'), nb('CORE', 'Gi1/0/2', 'mgmt0')], read(['Gi1/0/1', 'Gi1/0/2'])),
    ];
    expect(kinds(crawlFindings({ devices: oob }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: oob.map((d) => ({ ...d, spanningTree: [] })) }))).toEqual([]);
  });

  it('is one VLAN: ports that forward each in another are no loop, and one VLAN nothing blocks is', () => {
    // The usual sharing of two uplinks: each blocks half the VLANs.
    const ring = (blockedOnSecond: number[]) => {
      const vlans = [10, 20];
      const all = ['Gi0/1', 'Gi0/2'];
      return [
        dev('ACC', [nb('D1', 'Gi0/1', 'Gi0/1'), nb('D2', 'Gi0/2', 'Gi0/1')], {
          spanningTree: vlans.map((v) => (blockedOnSecond.includes(v) ? tree(v, ['Gi0/1'], ['Gi0/2']) : v === 20 ? tree(v, ['Gi0/2'], blockedOnSecond.length ? ['Gi0/1'] : []) : tree(v, all))),
        }),
        dev('D1', [nb('ACC', 'Gi0/1', 'Gi0/1'), nb('D2', 'Gi0/2', 'Gi0/2')], { spanningTree: vlans.map((v) => tree(v, all)) }),
        dev('D2', [nb('ACC', 'Gi0/1', 'Gi0/2'), nb('D1', 'Gi0/2', 'Gi0/2')], { spanningTree: vlans.map((v) => tree(v, all)) }),
      ];
    };
    expect(kinds(crawlFindings({ devices: ring([10]) })).filter((k) => k === 'loop')).toEqual([]);
    const open = crawlFindings({ devices: ring([]) }).filter((f) => f.kind === 'loop');
    expect(open.map((f) => f.message.split('. ').at(-1))).toEqual(['Every port on it forwards in VLAN 10.']);
    // A loop in one VLAN is one where the other VLAN is blocked on the same cable.
    const half = ring([]);
    half[0] = { ...half[0]!, spanningTree: [tree(10, ['Gi0/1'], ['Gi0/2']), tree(20, ['Gi0/1', 'Gi0/2'])] };
    expect(crawlFindings({ devices: half }).filter((f) => f.kind === 'loop').map((f) => f.message.split('. ').at(-1))).toEqual(['Every port on it forwards in VLAN 20.']);
  });

  it('takes switches that run one tree for all their VLANs as forwarding in each', () => {
    const one = (ports: string[], blk: string[] = []) => ({ spanningTree: [tree(null, ports, blk)] });
    const devices = (blk: string[]) => [
      dev('A', [nb('B', 'X1', 'X1'), nb('B', 'X2', 'X2')], one(['X1', 'X2'].filter((p) => !blk.includes(p)), blk)),
      dev('B', [nb('A', 'X1', 'X1'), nb('A', 'X2', 'X2')], one(['X1', 'X2'])),
    ];
    const open = crawlFindings({ devices: devices([]) });
    expect(kinds(open)).toEqual(['loop']);
    expect(open[0]!.message).not.toMatch(/VLAN/);
    expect(kinds(crawlFindings({ devices: devices(['X2']) }))).toEqual(['blocked']);
    // Beside a switch with a tree for each VLAN.
    const mixed = [devices([])[0]!, { ...devices([])[1]!, spanningTree: [tree(10, ['X1', 'X2']), tree(20, ['X1'])] }];
    expect(crawlFindings({ devices: mixed }).map((f) => f.message.split('. ').at(-1))).toEqual(['Every port on it forwards in VLAN 10.']);
  });

  describe('where nothing on a switch blocks', () => {
    type Mode = 'trunk' | 'access' | 'routed';
    const modes = (ports: string[], mode: Mode, vlans: number[] = []) => ports.map((port) => ({ port, mode, vlan: mode === 'access' ? vlans[0] ?? null : 1, trunkVlans: mode === 'trunk' ? vlans : [] }));
    const P = ['Gi0/1', 'Gi0/2'];
    const triangle = (over: (name: string) => Partial<CrawledDevice>) => [
      dev('A', [nb('B', 'Gi0/1', 'Gi0/1'), nb('C', 'Gi0/2', 'Gi0/1')], over('A')),
      dev('B', [nb('A', 'Gi0/1', 'Gi0/1'), nb('C', 'Gi0/2', 'Gi0/2')], over('B')),
      dev('C', [nb('A', 'Gi0/1', 'Gi0/2'), nb('B', 'Gi0/2', 'Gi0/2')], over('C')),
    ];
    const off = (mode: Mode, vlans?: number[]) => ({ spanningTree: [], spanningTreeOff: true, portVlans: modes(P, mode, vlans) });

    it('is a loop where the switches of a ring say they run no spanning tree', () => {
      const f = crawlFindings({ devices: triangle(() => off('trunk')) });
      expect(f.map((x) => [x.kind, x.severity])).toEqual([['loop', 'warning']]);
      expect(f[0]!.message).toContain('Spanning tree does not run on A, B, C.');
      expect(f[0]!.message).not.toMatch(/not read/);
      // Beside one that runs it, in the VLAN both carry; and in none where they share none.
      const mixed = (vlans: number[]) => crawlFindings({ devices: triangle((n) => (n === 'A' ? off('trunk', vlans) : { spanningTree: [tree(10, P), tree(20, P)] })) });
      expect(mixed([20, 30]).map((x) => x.message.split('. ').slice(-2).join('. '))).toEqual(['Spanning tree does not run on A. Every port on it forwards in VLAN 20.']);
      expect(kinds(mixed([30]))).toEqual([]);
      // Whoever else on the ring blocks a port breaks it.
      expect(kinds(crawlFindings({ devices: triangle((n) => (n === 'A' ? off('trunk') : { spanningTree: [n === 'B' ? tree(10, ['Gi0/1'], ['Gi0/2']) : tree(10, P)] })) }))).toEqual(['blocked']);
    });

    it('is none on routed ports, and is not known where nothing says what the ports are', () => {
      expect(kinds(crawlFindings({ devices: triangle(() => off('routed')) }))).toEqual([]);
      expect(kinds(crawlFindings({ devices: triangle(() => ({ spanningTree: [], spanningTreeOff: true })) }))).toEqual(['loop-unread']);
    });

    it('names a trunk its own switch\'s spanning tree leaves out', () => {
      // The ring's ports are out of the tree of one switch, whose access ports are in it.
      const devices = (over: Partial<CrawledDevice> = {}) => triangle((n) => (n === 'A'
        ? { spanningTree: [tree(10, ['Gi0/5'])], portVlans: modes(P, 'trunk', [10]), ...over }
        : { spanningTree: [tree(10, P)] }));
      const f = crawlFindings({ devices: devices() });
      expect(f.map((x) => [x.kind, x.severity])).toEqual([['loop-outside', 'info']]);
      expect(f[0]!.message).toMatch(/^A, B, C are cabled in a ring that spanning tree blocks nowhere\. It leaves out A Gi0\/1, A Gi0\/2, which carry VLANs/);
      // Not where the trunk carries no VLAN the switch has, nor where the
      // tree lists a bundle that nothing names the members of.
      const vlans = [{ id: 20, name: 'V20', status: 'active', ports: [] }];
      expect(kinds(crawlFindings({ devices: devices({ vlans }) }))).toEqual([]);
      expect(kinds(crawlFindings({ devices: devices({ spanningTree: [tree(10, ['Po1'])] }) }))).toEqual([]);
    });
  });

  it('is not a ring of ports whose addresses are on their units', () => {
    // Junos writes the address of a routed port on its unit, and a VLAN's on no port.
    const ring = (unit: string) => ['A', 'B', 'C'].map((me, i) => {
      const [x, y] = ['A', 'B', 'C'].filter((n) => n !== me) as [string, string];
      const port = (to: string) => `et-0/0/${(me < to ? me + to : to + me) === 'AB' ? 1 : (me < to ? me + to : to + me) === 'AC' ? 2 : 3}`;
      return dev(me, [nb(x, port(x), port(x)), nb(y, port(y), port(y))], {
        addresses: [x, y].map((to, k) => ({ ip: `10.9.${i}.${k}`, interface: unit ? `${port(to)}${unit}` : `irb.${k + 1}`, isManagement: false })),
      });
    });
    expect(kinds(crawlFindings({ devices: ring('.0') }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: ring('') }))).toEqual(['loop-unread']);
  });

  it('reads a switch\'s bundles once, however many VLANs its trees are', () => {
    const members = Array.from({ length: 48 }, (_, i) => [`Eth1/${i * 2 + 1}`, `Eth1/${i * 2 + 2}`]);
    const read = { bundles: 0 };
    const portChannels = members.map((m, i) => ({ name: `Po${i + 1}`, protocol: 'LACP', get members() { read.bundles += 1; return m; } }));
    const spanningTree = Array.from({ length: 300 }, (_, v) => tree(v + 1, portChannels.map((c) => c.name)));
    const devices = [dev('AGG', [nb('ACC', 'Eth1/1', 'Gi0/1')], { spanningTree, portChannels }), dev('ACC', [nb('AGG', 'Gi0/1', 'Eth1/1')])];
    crawlFindings({ devices });
    crawlFindings({ devices }, [{ a: 'AGG', b: 'ACC' }]);
    expect(read.bundles).toBeLessThanOrEqual(portChannels.length * 2);
  });

  it('is not a bundle to a pair of switches that answer as one', () => {
    // A bundle whose two cables go to the two switches of a pair, and the
    // cable between them: everything forwards and nothing goes round.
    const po = (name: string, ports: string[]) => ({ portChannels: [bundle(name, ports)] });
    const access = dev('ACC', [nb('PAIR-1', 'Te1/1', 'Eth1/1'), nb('PAIR-2', 'Te1/2', 'Eth1/1')], { ...read(['Po1']), ...po('Po1', ['Te1/1', 'Te1/2']) });
    const half = (n: 1 | 2) => dev(`PAIR-${n}`, [nb('ACC', 'Eth1/1', `Te1/${n}`), nb(`PAIR-${3 - n}`, 'Eth1/48', 'Eth1/48')], { ...read(['Po1', 'Eth1/48']), ...po('Po1', ['Eth1/1']) });
    expect(kinds(crawlFindings({ devices: [access, half(1), half(2)] }))).toEqual([]);
    // And two pairs back to back, each bundle to both switches of the other.
    const back = (name: string, other: string) => ([1, 2] as const).map((n) => dev(`${name}-${n}`, [
      nb(`${other}-1`, 'Eth1/1', `Eth1/${n}`), nb(`${other}-2`, 'Eth1/2', `Eth1/${n}`), nb(`${name}-${3 - n}`, 'Eth1/48', 'Eth1/48'),
    ], { ...read(['Po1', 'Eth1/48']), ...po('Po1', ['Eth1/1', 'Eth1/2']) }));
    expect(kinds(crawlFindings({ devices: [...back('L', 'R'), ...back('R', 'L')] }))).toEqual([]);
  });

  it('is not one segment three switches are heard on', () => {
    // An unmanaged switch passes CDP on: each of the three hears the other two on its one port.
    const on = (me: string, others: string[]) => dev(me, others.map((o) => nb(o, 'Gi1/0/48', 'Gi1/0/48')), read(['Gi1/0/48']));
    expect(kinds(crawlFindings({ devices: [on('A', ['B', 'C']), on('B', ['A', 'C']), on('C', ['A', 'B'])] }))).toEqual([]);
  });

  it('is one cable, however its two ends name the far port', () => {
    // Each end names the other's port by its description.
    const devices = [
      dev('A', [nb('B', 'Gi0/1', 'to the other switch')], read(['Gi0/1'])),
      dev('B', [nb('A', '25', 'uplink')], read(['25'])),
    ];
    expect(kinds(crawlFindings({ devices }))).toEqual([]);
    expect(kinds(crawlFindings({ devices: devices.map((d) => ({ ...d, spanningTree: [] })) }))).toEqual([]);
  });

  it('follows a chain of thousands of switches', () => {
    const n = 12_000;
    const chain = Array.from({ length: n }, (_, i) => dev(`S${i}`, [...(i > 0 ? [nb(`S${i - 1}`, 'Gi0/1', 'Gi0/2')] : []), ...(i < n - 1 ? [nb(`S${i + 1}`, 'Gi0/2', 'Gi0/1')] : [])], read(['Gi0/1', 'Gi0/2'])));
    expect(crawlFindings({ devices: chain })).toEqual([]);
  });
});

describe('who is said to see whom', () => {
  const lldp = (name: string, local: string, remote: string): Neighbor => ({ ...nb(name, local, remote), discoveredBy: 'lldp' });

  it('is judged only where the far end was read for its neighbours by the same protocol', () => {
    const f = (tables: CrawledDevice['neighborTables']) =>
      kinds(crawlFindings({ devices: [dev('CORE', [lldp('ACC1', '1/1/3', 'gi1/1/28')], { neighborTables: ['lldp'] }), dev('ACC1', [], { neighborTables: tables })] }));
    expect(f(['cdp', 'lldp'])).toEqual(['one-way']);
    expect(f(['lldp'])).toEqual(['one-way']);
    // Its platform has no such table here, or refused the command.
    expect(f([])).toEqual([]);
    expect(f(['cdp'])).toEqual([]);
    // A result that does not say is judged as it always was.
    expect(f(undefined)).toEqual(['one-way']);
  });

  it('is not judged of a link nobody heard', () => {
    const said = (discoveredBy: Neighbor['discoveredBy']) =>
      kinds(crawlFindings({ devices: [dev('A', [{ ...nb('B', 'Gi0/1', 'Gi0/1'), discoveredBy }]), dev('B', [])] }));
    expect(said('cdp')).toEqual(['one-way']);
    expect(said('description')).toEqual([]);
    expect(said('subnet')).toEqual([]);
    expect(said('manual')).toEqual([]);
  });

  it('calls no drawn link unseen, and no trunk unidentified, by a device never read for its neighbours', () => {
    const trunk = {
      ports: [{ port: 'Gi0/9', description: '', status: 'connected', vlan: 'trunk', duplex: 'a-full', speed: '1000', media: '' }],
      portVlans: [{ port: 'Gi0/9', mode: 'trunk' as const, vlan: 1, trunkVlans: [] }],
      attached: [{ mac: '0000.5e00.5301', port: 'Gi0/3', address: null, vendor: null, hostname: null, class: null, portPopulation: 1 }],
    };
    const f = (tables: CrawledDevice['neighborTables']) =>
      kinds(crawlFindings({ devices: [dev('A', [], { ...trunk, neighborTables: tables }), dev('B', [], { attached: trunk.attached.map((a) => ({ ...a, mac: '0000.5e00.5302' })), neighborTables: ['lldp'] })] }, [{ a: 'A', b: 'B' }]));
    expect(f(['lldp'])).toEqual(['not-seen', 'unidentified']);
    expect(f([])).toEqual([]);
  });
});

describe('the links of a page that are compared with what the devices report', () => {
  const node = (id: string, hostname: string) => ({ id, type: 'device' as const, data: { label: hostname, hostname } as never });
  const edge = (data: object) => ({ source: '1', target: '2', data: data as never });
  const drawn = (data: object) => drawnCables([node('1', 'A'), node('2', 'B')], [edge(data)]);

  it('are cables and bundles, not tunnels, layer-3 hops, ways out or relations', () => {
    expect(drawn({})).toEqual([{ a: 'A', b: 'B' }]);
    expect(drawn({ notes: '2 bundled ports: Gi0/1, Gi0/2' })).toHaveLength(1);
    // Drawn by a discovery.
    expect(drawn({ overlay: true, label: 'VXLAN' })).toEqual([]);
    expect(drawn({ layer3: true, label: 'L3' })).toEqual([]);
    expect(drawn({ relation: 'managed' })).toEqual([]);
    expect(drawn({ relation: 'wayOut' })).toEqual([]);
    expect(drawn({ kind: 'leader' })).toEqual([]);
    // Said on the link by hand.
    expect(drawn({ linkKind: 'tunnel' })).toEqual([]);
    expect(drawn({ linkKind: 'logical' })).toEqual([]);
    expect(drawn({ linkKind: 'cable', overlay: false })).toHaveLength(1);
  });

  it('leave out one whose other end is a device placed on the port by its address', () => {
    const devices = [
      dev('SW', [], { attached: [{ mac: '0000.5e00.5301', port: 'Gi0/3', address: null, vendor: null, hostname: 'FW-1', class: 'firewall', portPopulation: 1 }] }),
      dev('FW-1', [{ ...nb('203.0.113.1', 'wan1', ''), discoveredBy: 'defaultRoute' }], { class: 'firewall' }),
    ];
    expect(kinds(crawlFindings({ devices }, [{ a: 'SW', b: 'FW-1' }]))).toEqual([]);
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
