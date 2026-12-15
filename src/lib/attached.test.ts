import { describe, expect, it } from 'vitest';

import { attachedRows, behindInferred, bestSighting, inferredSwitches, matchesFilter, selectAttached, sightingsByMac, sortAttachedRows, vendorCounts, virtualRouterOf } from './attached';
import type { AttachedDevice, CrawledDevice } from './ipc';

const thing = (over: Partial<AttachedDevice> = {}): AttachedDevice => ({
  mac: '7456' + Math.random().toString(16).slice(2, 10),
  port: 'Gi0/7',
  address: '192.168.77.129',
  vendor: 'Ubiquiti',
  hostname: null,
  class: null,
  portPopulation: 1,
  ...over,
});

const host = (name: string, attached: AttachedDevice[]): CrawledDevice =>
  ({
    hostname: name,
    address: '10.0.0.1',
    addresses: [],
    serial: null,
    probeTarget: '10.0.0.1',
    class: 'switch',
    platform: null,
    version: null,
    neighbors: [],
    hops: 0,
    reachedBy: 'ssh',
    attached,
  }) as CrawledDevice;

describe('matchesFilter', () => {
  it('matches everything when nothing is asked for', () => {
    expect(matchesFilter(thing(), {})).toBe(true);
  });

  it('finds a maker by part of its name', () => {
    // "Show me the Axis cameras" is a question about a network.
    expect(matchesFilter(thing({ vendor: 'Axis Communications' }), { vendor: 'axis' })).toBe(true);
    expect(matchesFilter(thing({ vendor: 'Ubiquiti' }), { vendor: 'axis' })).toBe(false);
    expect(matchesFilter(thing({ vendor: null }), { vendor: 'axis' })).toBe(false);
  });

  it('confines to a subnet, written either way', () => {
    const d = thing({ address: '192.168.77.129' });
    expect(matchesFilter(d, { subnet: '192.168.77.0/24' })).toBe(true);
    expect(matchesFilter(d, { subnet: '192.168.77' })).toBe(true);
    expect(matchesFilter(d, { subnet: '192.168.77.0' })).toBe(true);
    // A prefix length is not an octet, which is what broke this first.
    expect(matchesFilter(d, { subnet: '192.168.77.0/24' })).toBe(true);
    expect(matchesFilter(d, { subnet: 'nonsense' })).toBe(false);
    expect(matchesFilter(d, { subnet: '10.2.80.0/24' })).toBe(false);
  });

  it('excludes an unaddressed device from a subnet question', () => {
    // Something with no address is not in the subnet, and cannot be assumed
    // into it.
    expect(matchesFilter(thing({ address: null }), { subnet: '192.168.77.0/24' })).toBe(false);
  });

  it('matches a port by part of its name', () => {
    expect(matchesFilter(thing({ port: 'Gi1/0/12' }), { port: 'Gi1/0/1' })).toBe(true);
    expect(matchesFilter(thing({ port: 'Gi0/7' }), { port: 'Gi1/0' })).toBe(false);
  });

  it('skips what is behind an uplink', () => {
    // A port carrying twenty addresses leads to another switch, and what is
    // behind it belongs to that switch's diagram.
    expect(matchesFilter(thing({ portPopulation: 20 }), { maxPerPort: 4 })).toBe(false);
    expect(matchesFilter(thing({ portPopulation: 2 }), { maxPerPort: 4 })).toBe(true);
  });

  it('can insist on an address', () => {
    // Something with no address can be drawn but never checked.
    expect(matchesFilter(thing({ address: null }), { addressedOnly: true })).toBe(false);
    expect(matchesFilter(thing({ address: '10.0.0.5' }), { addressedOnly: true })).toBe(true);
  });
});

describe('selectAttached', () => {
  it('draws a device once even when two switches saw it', () => {
    // A MAC is learned through uplinks too, and the same printer three times
    // is not a diagram of anything.
    const shared = thing({ mac: 'aabbccddeeff' });
    const out = selectAttached([host('SW1', [shared]), host('SW2', [{ ...shared }])], {});
    expect(out).toHaveLength(1);
    // The first sighting wins, which is the switch nearest the seed.
    expect(out[0]!.host).toBe('SW1');
  });

  it('applies the filter across every switch', () => {
    const out = selectAttached(
      [
        host('SW1', [thing({ mac: 'a1', vendor: 'Axis Communications' })]),
        host('SW2', [thing({ mac: 'b2', vendor: 'Ubiquiti' })]),
      ],
      { vendor: 'axis' },
    );
    expect(out.map((o) => o.device.mac)).toEqual(['a1']);
  });

  it('returns nothing when nothing was attached', () => {
    expect(selectAttached([host('SW1', [])], {})).toEqual([]);
  });
});

describe('vendorCounts', () => {
  it('offers the commonest makers first', () => {
    // What someone wants is usually the thing there is a lot of.
    const counts = vendorCounts([
      host('SW1', [
        thing({ mac: 'a', vendor: 'Ubiquiti' }),
        thing({ mac: 'b', vendor: 'Ubiquiti' }),
        thing({ mac: 'c', vendor: 'Axis Communications' }),
        thing({ mac: 'd', vendor: null }),
      ]),
    ]);
    expect(counts[0]).toEqual({ vendor: 'Ubiquiti', count: 2 });
    expect(counts.map((c) => c.vendor)).toContain('Unknown maker');
  });

  it('counts a device once however many switches saw it', () => {
    const shared = thing({ mac: 'same', vendor: 'Ubiquiti' });
    const counts = vendorCounts([host('SW1', [shared]), host('SW2', [{ ...shared }])]);
    expect(counts).toEqual([{ vendor: 'Ubiquiti', count: 1 }]);
  });
});


describe('one MAC, two switches: the quietest port wins', () => {
  const MAC = '74563c000001';
  const on = (port: string, portPopulation: number, over: Partial<AttachedDevice> = {}) =>
    thing({ mac: MAC, port, portPopulation, ...over });

  it('believes the switch that sees it alone over the one that sees it in a crowd', () => {
    // CORE learns it across an uplink among thirty others; ACCESS has it in
    // front of it. The old rule took whichever was crawled first.
    const devices = [host('CORE', [on('Gi0/24', 30)]), host('ACCESS', [on('Gi0/7', 1)])];
    const chosen = selectAttached(devices, {});
    expect(chosen).toHaveLength(1);
    expect(chosen[0]!.host).toBe('ACCESS');
    expect(chosen[0]!.device.port).toBe('Gi0/7');
  });

  it('and gives the same answer whichever order they were crawled in', () => {
    // The whole point: the answer is about the network, not about where the
    // crawl happened to start.
    const core = host('CORE', [on('Gi0/24', 30)]);
    const access = host('ACCESS', [on('Gi0/7', 1)]);
    expect(selectAttached([core, access], {})[0]!.host).toBe('ACCESS');
    expect(selectAttached([access, core], {})[0]!.host).toBe('ACCESS');
  });

  it('prefers the sighting that resolved an address when the ports are equally quiet', () => {
    const devices = [
      host('A', [on('Gi0/1', 1, { address: null })]),
      host('B', [on('Gi0/2', 1, { address: '192.168.77.50' })]),
    ];
    expect(selectAttached(devices, {})[0]!.host).toBe('B');
  });

  it('falls back to the name, so two identical sightings still resolve the same way', () => {
    const devices = [
      host('zulu', [on('Gi0/1', 1, { address: null })]),
      host('alpha', [on('Gi0/2', 1, { address: null })]),
    ];
    expect(selectAttached(devices, {})[0]!.host).toBe('alpha');
    expect(selectAttached([...devices].reverse(), {})[0]!.host).toBe('alpha');
  });

  it('resolves before it filters, so a filter cannot promote the wrong switch', () => {
    // ACCESS is the truth. Filtering first would drop it — 1 is inside the
    // limit, but the old order dropped CORE's 30 and kept whichever remained
    // per MAC — and leave the device hanging off the core.
    const devices = [host('CORE', [on('Gi0/24', 30)]), host('ACCESS', [on('Gi0/7', 1)])];
    expect(selectAttached(devices, { maxPerPort: 5 })[0]!.host).toBe('ACCESS');
  });

  it('drops a MAC that is only ever seen on crowded ports', () => {
    // It is behind something that speaks nothing — an inferred switch, which
    // is the job, and not an endpoint to hang off a port here.
    const devices = [host('CORE', [on('Gi0/24', 30)]), host('DIST', [on('Gi0/1', 12)])];
    expect(selectAttached(devices, { maxPerPort: 5 })).toHaveLength(0);
    // Without the limit it still resolves to exactly one place.
    expect(selectAttached(devices, {})).toHaveLength(1);
    expect(selectAttached(devices, {})[0]!.host).toBe('DIST');
  });

  it('groups every sighting so the evidence is there to show', () => {
    const devices = [host('CORE', [on('Gi0/24', 30)]), host('ACCESS', [on('Gi0/7', 1)])];
    const sightings = sightingsByMac(devices).get(MAC)!;
    expect(sightings.map((s) => s.host).sort()).toEqual(['ACCESS', 'CORE']);
    expect(bestSighting(sightings).host).toBe('ACCESS');
  });
});


describe('a crowded port with nobody answering on it is a switch', () => {
  // Distinct MACs per port, quite rightly decides the two ports are
  // seeing the same devices and moves them all to the quieter one.
  let nextMac = 0;
  const crowd = (n: number, port: string) =>
    Array.from({ length: n }, () =>
      thing({ mac: `74563c0000${String(nextMac++).padStart(2, '0')}`, port, portPopulation: n, address: null }));

  it('names the port, the switch above it, and what is behind it', () => {
    const devices = [host('ACCESS', crowd(6, 'Gi0/11'))];
    const found = inferredSwitches(selectAttached(devices, {}));
    expect(found).toHaveLength(1);
    expect(found[0]!.host).toBe('ACCESS');
    expect(found[0]!.port).toBe('Gi0/11');
    expect(found[0]!.macs).toHaveLength(6);
  });

  it('leaves a single device alone \u2014 that is a socket, not a switch', () => {
    expect(inferredSwitches(selectAttached([host('A', [thing({ port: 'Gi0/1' })])], {}))).toEqual([]);
  });

  it('leaves a phone with a PC behind it alone', () => {
    // Two MACs on one access port is a desk phone bridging a workstation. A
    // phone is a three-port switch and saying so helps nobody.
    const devices = [host('A', crowd(2, 'Gi0/3'))];
    expect(inferredSwitches(selectAttached(devices, {}))).toEqual([]);
  });

  it('but will say so if asked to count that low', () => {
    const devices = [host('A', crowd(2, 'Gi0/3'))];
    expect(inferredSwitches(selectAttached(devices, {}), 2)).toHaveLength(1);
  });

  it('keeps two crowded ports apart rather than merging them', () => {
    const devices = [host('A', [...crowd(4, 'Gi0/1'), ...crowd(3, 'Gi0/2')])];
    const found = inferredSwitches(selectAttached(devices, {}));
    expect(found.map((s) => s.port)).toEqual(['Gi0/1', 'Gi0/2']);
  });

  it('counts what was resolved, not every sighting of the same device', () => {
    // CORE sees all four across an uplink; ACCESS has them. Counting sightings
    // would invent a switch behind the core as well as the real one — the same
    // four MACs, deliberately, because that is what two switches seeing one
    // crowd looks like.
    const behind = crowd(4, 'Gi0/11');
    const devices = [
      host('CORE', behind.map((d) => ({ ...d, port: 'Gi0/24', portPopulation: 30 }))),
      host('ACCESS', behind),
    ];
    const found = inferredSwitches(selectAttached(devices, {}));
    expect(found).toHaveLength(1);
    expect(found[0]!.host).toBe('ACCESS');
  });

  it('says which inferred switch a given device sits behind', () => {
    const devices = [host('ACCESS', crowd(5, 'Gi0/11'))];
    const chosen = selectAttached(devices, {});
    const found = inferredSwitches(chosen);
    expect(behindInferred(chosen[0]!, found)?.port).toBe('Gi0/11');
    const elsewhere = { device: thing({ port: 'Gi0/2' }), host: 'ACCESS' };
    expect(behindInferred(elsewhere, found)).toBeUndefined();
  });
});

describe('the attached devices as rows', () => {
  const rows = attachedRows([
    { host: 'SW1', device: thing({ mac: '7456aa000010', address: '192.168.77.10', vendor: 'Axis', hostname: 'CAM-LOBBY', port: 'Gi0/9', vlan: '20' }) },
    { host: 'SW1', device: thing({ mac: '7456aa000002', address: '192.168.77.2', vendor: 'Brother', hostname: null, port: 'Gi0/10', vlan: null }) },
    { host: 'SW2', device: thing({ mac: '7456aa000099', address: null, vendor: null, hostname: null, port: 'Gi0/1' }) },
  ]);

  it('says what the crawl learned, with the subnet worked out and blanks left blank', () => {
    expect(rows[0]).toEqual({ address: '192.168.77.10', mac: '7456aa000010', vendor: 'Axis', hostname: 'CAM-LOBBY', subnet: '192.168.77.0/24', host: 'SW1', port: 'Gi0/9', vlan: '20' });
    expect(rows[2]).toEqual({ address: '', mac: '7456aa000099', vendor: '', hostname: '', subnet: '', host: 'SW2', port: 'Gi0/1', vlan: '' });
  });

  it('sorts addresses as addresses and keeps an empty cell last either way', () => {
    expect(sortAttachedRows(rows, 'address', 1).map((r) => r.address)).toEqual(['192.168.77.2', '192.168.77.10', '']);
    expect(sortAttachedRows(rows, 'address', -1).map((r) => r.address)).toEqual(['192.168.77.10', '192.168.77.2', '']);
    expect(sortAttachedRows(rows, 'vendor', 1).map((r) => r.vendor)).toEqual(['Axis', 'Brother', '']);
    expect(sortAttachedRows(rows, 'port', 1).map((r) => r.port)).toEqual(['Gi0/1', 'Gi0/9', 'Gi0/10']);
  });
});


describe('a crowd is a switch only on a switch port', () => {
  let next = 0;
  const some = (n: number, port: string, over: Partial<AttachedDevice> = {}) =>
    Array.from({ length: n }, () => {
      next += 1;
      return thing({ mac: `02:5e:00:00:10:${next.toString(16).padStart(2, '0')}`, port, portPopulation: n, address: `198.51.100.${next}`, ...over });
    });
  const firewall = (attached: AttachedDevice[], over: Partial<CrawledDevice> = {}): CrawledDevice => ({
    ...host('FW1', attached),
    address: '192.0.2.1',
    class: 'firewall',
    addresses: [
      { ip: '192.0.2.1', interface: 'lan', isManagement: true },
      { ip: '192.0.2.129', interface: 'staff-wifi', isManagement: false },
    ],
    ...over,
  });

  it('places a device on the switch port that has it, and keeps what the firewall knew about it', () => {
    const mac = '02:5e:00:00:00:01';
    const devices = [
      firewall([thing({ mac, port: 'lan', portPopulation: 0, address: '192.0.2.40', hostname: 'cam-lobby', class: 'camera' })]),
      host('SW1', [thing({ mac, port: 'Gi0/4', portPopulation: 2, address: null, vendor: null })]),
    ];
    expect(bestSighting(sightingsByMac(devices).get(mac)!).host).toBe('SW1');
    const chosen = selectAttached(devices, {});
    expect(chosen).toHaveLength(1);
    expect(chosen[0]!.host).toBe('SW1');
    expect(chosen[0]!.device).toMatchObject({ port: 'Gi0/4', portPopulation: 2, address: '192.0.2.40', hostname: 'cam-lobby', class: 'camera' });
  });

  it('makes none of a firewall interface, an SSID, a VLAN interface or an access point', () => {
    const devices = [
      // One engine marks these with a count of zero; the other counts them.
      firewall([...some(5, 'lan', { portPopulation: 0 }), ...some(5, 'guest-ssid', { portPopulation: 0 }), ...some(4, 'staff-wifi')]),
      // The interface a firewall is managed on, which its address list does not name.
      firewall(some(4, 'internal'), { hostname: 'FW3', address: '192.0.2.5', addresses: [{ ip: '192.0.2.5', interface: null, isManagement: true }, { ip: '192.0.2.193', interface: 'dmz', isManagement: false }] }),
      // A firewall whose interfaces were not read at all.
      firewall(some(4, 'port3'), { hostname: 'FW2', address: '192.0.2.2', addresses: [{ ip: '192.0.2.2', interface: null, isManagement: true }] }),
      // A routed switch: its VLAN interface, a port it says is routed, a port it has an address on.
      {
        ...host('L3-SW', [...some(4, 'Vlan20'), ...some(3, 'Gi1/0/48'), ...some(3, 'Te1/1/1')]),
        address: '192.0.2.3',
        addresses: [{ ip: '192.0.2.3', interface: null, isManagement: true }, { ip: '192.0.2.225', interface: 'TenGigabitEthernet1/1/1', isManagement: false }],
        portVlans: [{ port: 'GigabitEthernet1/0/48', mode: 'routed', vlan: null, trunkVlans: [] }],
      } as CrawledDevice,
      // An access point's clients, by radio and with no port named.
      { ...host('AP-1', [...some(4, 'wireless'), ...some(3, '')]), address: '192.0.2.21', class: 'access-point', reachedBy: 'reported' } as CrawledDevice,
      // A switch nobody logged in to, with hosts known to be behind it.
      { ...host('SW-FAR', some(4, '')), address: '192.0.2.4', reachedBy: 'reported' } as CrawledDevice,
    ];
    const chosen = selectAttached(devices, {});
    expect(chosen).toHaveLength(43);
    expect(inferredSwitches(chosen)).toEqual([]);
  });

  it('still makes one of a crowd on a switch port, on a firewall too where it says the port is one', () => {
    const devices = [
      firewall(some(3, 'internal5'), { portVlans: [{ port: 'internal5', mode: 'access', vlan: 10, trunkVlans: [] }] }),
      host('SW1', some(4, 'Gi0/11')),
    ];
    expect(inferredSwitches(selectAttached(devices, {})).map((s) => `${s.host} ${s.port}`)).toEqual(['SW1 Gi0/11', 'FW1 internal5']);
  });

  it('puts a crowd behind the device its port leads to, whichever end said so', () => {
    const neighbour = (name: string, local: string, remote: string, ip: string) => ({
      deviceId: name, shortName: name, addresses: [{ ip, interface: null, isManagement: true }], localInterface: local, remoteInterface: remote,
      platform: null, serial: null, capabilities: [], version: null, class: 'access-point', discoveredBy: 'lldp', chassisId: null, vendor: null,
    });
    const devices = [
      // The switch heard nothing on Port 3; the access point says that is where it is plugged in.
      { ...host('SW1', [...some(4, 'Port 3'), ...some(3, 'Gi0/2')]), address: '192.0.2.7', neighbors: [neighbour('AP-2', 'GigabitEthernet0/2', 'eth0', '192.0.2.22')] } as CrawledDevice,
      { ...host('AP-1', []), address: '192.0.2.21', class: 'access-point', reachedBy: 'reported', neighbors: [neighbour('SW1', 'eth0', 'Port 3', '192.0.2.7')] } as CrawledDevice,
    ];
    const chosen = selectAttached(devices, {});
    expect(inferredSwitches(chosen)).toEqual([]);
    const behind = (port: string) => [...new Set(chosen.filter((c) => c.device.port === port).map((c) => c.behind?.host))];
    expect(behind('Port 3')).toEqual(['AP-1']);
    expect(behind('Gi0/2')).toEqual(['AP-2']);
    // Where it was learned is still what the row says.
    expect(chosen.every((c) => c.host === 'SW1')).toBe(true);
  });

  it('lists no device the crawl knows, the firewall itself included, and nothing a firewall saw on no interface', () => {
    const devices = [
      firewall([
        thing({ mac: '02:5e:00:00:20:01', port: 'lan', portPopulation: 0, address: '192.0.2.1', hostname: 'FW1.example.net' }),
        thing({ mac: '02:5e:00:00:20:07', port: 'lan', portPopulation: 0, address: '192.0.2.7', hostname: null }),
        thing({ mac: '02:5e:00:00:20:99', port: 'lan', portPopulation: 0, address: '192.0.2.99', hostname: 'sw1.example.net' }),
        thing({ mac: '02:5e:00:00:20:50', port: 'lan', portPopulation: 0, address: '192.0.2.50', hostname: 'printer-2f' }),
        thing({ mac: '02:5e:00:00:20:77', port: '', portPopulation: 0, address: '203.0.113.77', hostname: null }),
      ]),
      { ...host('SW1', []), address: '192.0.2.7' } as CrawledDevice,
    ];
    expect(selectAttached(devices, {}).map((c) => c.device.hostname)).toEqual(['printer-2f']);
    expect(vendorCounts(devices)).toEqual([{ vendor: 'Ubiquiti', count: 1 }]);
  });
});

describe('a virtual-router address', () => {
  it('is read as the protocol and group it belongs to', () => {
    expect(virtualRouterOf('00:00:5e:00:01:2a')).toEqual({ protocol: 'VRRP', group: 42 });
    expect(virtualRouterOf('0000.5e00.0201')).toEqual({ protocol: 'VRRP', group: 1 });
    expect(virtualRouterOf('00-00-0C-07-AC-0A')).toEqual({ protocol: 'HSRP', group: 10 });
    expect(virtualRouterOf('0000.0c9f.f12c')).toEqual({ protocol: 'HSRP', group: 300 });
    expect(virtualRouterOf('0007.b400.0a02')).toEqual({ protocol: 'GLBP', group: 10 });
    expect(virtualRouterOf('02:5e:00:00:00:01')).toBeNull();
    // The documentation block is the registry's too, and no protocol's.
    expect(virtualRouterOf('00:00:5e:00:53:01')).toBeNull();
  });
});
