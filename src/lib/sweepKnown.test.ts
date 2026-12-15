import { readText } from './sourceText.fixture';

import { describe, expect, it } from 'vitest';

import {
  gatewayGuess, gatewayOffer, KnownIndex, knownOnDiagram, machineSubnets, MAX_SWEEP_HOSTS, seedsFromHits, snmpTargets, sweepPatch,
  snmpSummary, sweptFacts, sweptMaker, withSnmp, type SweptHost,
} from './sweepKnown';
import type { SweepSnmpIdentity } from './ipc';

describe('a first guess at the gateway', () => {
  it('is the first usable address of the subnet', () => {
    expect(gatewayGuess('192.0.2.0/24')).toBe('192.0.2.1');
    expect(gatewayGuess('198.51.100.128/25')).toBe('198.51.100.129');
    expect(gatewayGuess('10.20.0.0/16')).toBe('10.20.0.1');
    // A host address inside the subnet, with stray spaces, still finds it.
    expect(gatewayGuess(' 192.0.2.77/24 ')).toBe('192.0.2.1');
  });

  it('is empty for anything that is not an IPv4 subnet with room for a router', () => {
    expect(gatewayGuess('')).toBe('');
    expect(gatewayGuess('192.0.2.0')).toBe('');
    expect(gatewayGuess('192.0.2.300/24')).toBe('');
    expect(gatewayGuess('192.0.2.1/32')).toBe('');
  });
});

describe('this machine\'s own networks, offered', () => {
  const nets = {
    gateway: '192.0.2.1',
    interfaces: [
      { subnet: '192.0.2.0/24', hosts: 254 },
      { subnet: '198.51.100.0/24', hosts: 254 },
      { subnet: '192.0.2.0/24', hosts: 254 },
    ],
  };

  it('offers the gateway as a seed only while nothing is typed', () => {
    expect(gatewayOffer(nets, '')).toBe('192.0.2.1');
    expect(gatewayOffer(nets, '   ')).toBe('192.0.2.1');
    expect(gatewayOffer(nets, '198.51.100.7'), 'what was typed would be replaced').toBeNull();
    expect(gatewayOffer(nets, 'core-sw1')).toBeNull();
  });

  it('offers nothing it cannot use', () => {
    expect(gatewayOffer(null, '')).toBeNull();
    expect(gatewayOffer({ gateway: null }, '')).toBeNull();
    expect(gatewayOffer({ gateway: '192.0.2.300' }, '')).toBeNull();
    expect(gatewayOffer({ gateway: 'fe80::1' }, '')).toBeNull();
  });

  it('lists the subnets for a sweep, in the order given, each once', () => {
    expect(machineSubnets(nets)).toEqual(['192.0.2.0/24', '198.51.100.0/24']);
    expect(machineSubnets(null)).toEqual([]);
    expect(machineSubnets({ interfaces: [] })).toEqual([]);
  });

  it('fills only as many subnets as one sweep may take together', () => {
    // A container bridge's /16 beside the subnet the default route uses:
    // both together are more than a sweep takes, and a fill that the Sweep
    // button then refuses is no help.
    const crowded = {
      interfaces: [
        { subnet: '192.0.2.0/24', hosts: 254 },
        { subnet: '172.17.0.0/16', hosts: 65534 },
        { subnet: '198.51.100.0/24', hosts: 254 },
      ],
    };
    expect(machineSubnets(crowded)).toEqual(['192.0.2.0/24', '198.51.100.0/24']);
    const total = (list: string[]) =>
      list.reduce((n, s) => n + (crowded.interfaces.find((i) => i.subnet === s)?.hosts ?? 0), 0);
    expect(total(machineSubnets(crowded))).toBeLessThanOrEqual(MAX_SWEEP_HOSTS);
    // The default route's subnet alone is always offered, whatever its size.
    expect(machineSubnets({ interfaces: [{ subnet: '10.0.0.0/16', hosts: 65534 }, { subnet: '192.0.2.0/24', hosts: 254 }] }))
      .toEqual(['10.0.0.0/16']);
  });

  it('holds to the limit the backend holds a sweep to', () => {
    const rust = readText(new URL('../../crates/corelens-probe/src/sweep.rs', import.meta.url));
    const m = /pub const MAX_SWEEP_HOSTS: u32 = ([\d_]+);/.exec(rust);
    const backend = m?.[1];
    expect(backend, 'the backend\'s limit was not found').toBeDefined();
    expect(Number((backend ?? '').replace(/_/g, ''))).toBe(MAX_SWEEP_HOSTS);
  });
});

// Invented names, RFC 5737 addresses, and a made-up MAC.
const host = (over: Partial<SweptHost> = {}): SweptHost => ({
  ip: '192.0.2.7', hostname: null, mac: null, vendor: null, ports: [], ...over,
});

const node = (id: string, data: Record<string, unknown>) => ({
  id,
  type: 'device',
  position: { x: 0, y: 0 },
  data: { tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...data },
});

const nodes = [
  node('sw', {
    label: 'LAB-CORE-SW', hostname: 'LAB-CORE-SW', model: 'C2960CX', serial: 'FOC0000TEST',
    discoveredVia: 'SSH login',
    addresses: [{ id: 'a', label: 'Mgmt', address: '192.0.2.7', isPrimary: true }],
  }),
  node('desk', {
    label: 'DESK-PC-1', mac: '02:00:5e:00:00:01', switchPort: 'LAB-CORE-SW Gi1/0/11',
    discoveredVia: 'Seen on a switch port',
  }),
];

describe('what the diagram knows about a swept host', () => {
  it('finds a crawled device by address and returns what the crawl learned', () => {
    // The cast mirrors how the panel passes page nodes; the shape is a node.
    const k = knownOnDiagram(nodes as never, host());
    expect(k).toMatchObject({
      nodeId: 'sw', label: 'LAB-CORE-SW', model: 'C2960CX', serial: 'FOC0000TEST', discoveredVia: 'SSH login',
    });
  });

  it('finds one by MAC under a different label, with its switch port', () => {
    const k = knownOnDiagram(nodes as never, host({ ip: '192.0.2.129', mac: '02-00-5E-00-00-01', hostname: 'LabDesktop01' }));
    expect(k?.nodeId).toBe('desk');
    expect(k?.switchPort).toBe('LAB-CORE-SW Gi1/0/11');
  });

  it('says nothing about a host that is not drawn', () => {
    expect(knownOnDiagram(nodes as never, host({ ip: '192.0.2.99' }))).toBeNull();
    expect(knownOnDiagram([], host())).toBeNull();
  });
});

describe('what the diagram knows, as rows keep arriving', () => {
  it('is worked out once per row while the diagram is the same', () => {
    const index = new KnownIndex();
    const doc1 = {};
    let reads = 0;
    const nodesOf = () => {
      reads += 1;
      return nodes as never;
    };
    const first = index.lookup(doc1, nodesOf, [host()]);
    const second = index.lookup(doc1, nodesOf, [host(), host({ ip: '192.0.2.99' })]);
    expect(reads, 'the diagram was read again for a new row').toBe(1);
    expect(second.get('192.0.2.7'), 'a row already looked up was looked up again').toBe(first.get('192.0.2.7'));
    expect(second.get('192.0.2.7')?.nodeId).toBe('sw');
    expect(second.get('192.0.2.99')).toBeNull();
  });

  it('is looked up again when the diagram changes, or a row learns its MAC', () => {
    const index = new KnownIndex();
    const doc1 = {};
    const before = index.lookup(doc1, () => nodes as never, [host({ ip: '192.0.2.129' })]);
    expect(before.get('192.0.2.129')).toBeNull();
    // The gateway's ARP table gave this row a MAC the diagram knows.
    const withMac = index.lookup(doc1, () => nodes as never, [host({ ip: '192.0.2.129', mac: '02:00:5e:00:00:01' })]);
    expect(withMac.get('192.0.2.129')?.nodeId).toBe('desk');
    // The device deleted from the diagram.
    const after = index.lookup({}, () => [] as never, [host({ ip: '192.0.2.129', mac: '02:00:5e:00:00:01' })]);
    expect(after.get('192.0.2.129')).toBeNull();
  });
});

describe('seeds for Discover devices from the sweep', () => {
  const row = (ip: string, ports: number[], picked = true) =>
    ({ ...host({ ip, ports: ports.map((port) => ({ port, service: '' })) }), picked });

  it('are the ticked rows with SSH or Telnet open, each once, in the table\'s order', () => {
    expect(seedsFromHits([
      row('192.0.2.1', [22, 53]),
      row('192.0.2.7', [23, 80]),
      row('192.0.2.9', [80, 443]),
      row('192.0.2.11', [22], false),
      row('192.0.2.1', [22]),
      row('198.51.100.4', [161]),
      row('198.51.100.5', []),
    ])).toEqual(['192.0.2.1', '192.0.2.7']);
  });

  it('are none when nothing ticked can be logged in to', () => {
    expect(seedsFromHits([])).toEqual([]);
    expect(seedsFromHits([row('192.0.2.9', [443])])).toEqual([]);
  });
});

describe('what a sweep may write onto a drawn device', () => {
  const ports = [{ port: 22, service: 'SSH' }, { port: 443, service: 'HTTPS' }];

  it('keeps how the crawl found the device, and the name it gave', () => {
    const patch = sweepPatch(
      { label: 'LAB-CORE-SW', hostname: 'LAB-CORE-SW', discoveredVia: 'SSH login' },
      host({ hostname: 'lab-core-sw.local', ports }),
    );
    expect(patch.discoveredVia).toBeUndefined();
    expect(patch.hostname).toBeUndefined();
    expect(patch.openPorts).toBe('22/SSH, 443/HTTPS');
  });

  it('fills only what the device lacks', () => {
    const patch = sweepPatch(
      { mac: '02:00:5e:00:00:01', discoveredVia: 'Seen on a switch port' },
      host({ mac: '02:00:5e:00:00:01', vendor: 'Example Maker', hostname: 'LabDesktop01' }),
    );
    expect(patch).toEqual({ vendor: 'Example Maker', hostname: 'LabDesktop01' });
  });

  it('claims a device nothing else has claimed', () => {
    expect(sweepPatch({}, host()).discoveredVia).toBe('Ping sweep');
    expect(sweepPatch({ discoveredVia: '   ' }, host()).discoveredVia).toBe('Ping sweep');
  });

  it('fills a missing serial from a certificate but never replaces one', () => {
    expect(sweepPatch({}, host({ serial: 'FOC0000TEST' })).serial).toBe('FOC0000TEST');
    expect(sweepPatch({ serial: 'FOC1111TEST' }, host({ serial: 'FOC0000TEST' }))).not.toHaveProperty('serial');
  });

  it('leaves open ports alone when the sweep found none', () => {
    expect(sweepPatch({ openPorts: '22/SSH' }, host())).not.toHaveProperty('openPorts');
  });
});

describe('what a host said over SNMP', () => {
  // System-group answers in the shapes devices give, with invented names.
  const said = (ip: string, over: Partial<SweepSnmpIdentity> = {}): SweepSnmpIdentity => ({
    ip, name: 'LAB-ACCESS-SW', description: 'Cisco IOS Software, C2960CX Software', objectId: '1.3.6.1.4.1.9.1.2191',
    vendor: 'Cisco', model: 'WS-C2960CX-8PC-L', serial: 'FOC0000TEST', class: 'switch', ...over,
  });

  it('is asked of the ticked rows only, each once, in the table\'s order', () => {
    const rows = [
      { ...host({ ip: '192.0.2.9' }), picked: true },
      { ...host({ ip: '192.0.2.1' }), picked: false },
      { ...host({ ip: '192.0.2.3' }), picked: true },
      { ...host({ ip: '192.0.2.9' }), picked: true },
    ];
    expect(snmpTargets(rows)).toEqual(['192.0.2.9', '192.0.2.3']);
    expect(snmpTargets(rows.map((r) => ({ ...r, picked: false })))).toEqual([]);
  });

  it('is attached to the rows it names and leaves the others as they were', () => {
    const rows = [host({ ip: '192.0.2.7' }), host({ ip: '192.0.2.8', hostname: 'printer.example.test' })];
    const out = withSnmp(rows, [said('192.0.2.7')]);
    expect(out[0]!.snmp).toEqual({ name: 'LAB-ACCESS-SW', vendor: 'Cisco', model: 'WS-C2960CX-8PC-L', serial: 'FOC0000TEST', class: 'switch' });
    expect(out[1]).toBe(rows[1]);
  });

  it('fills what the sweep did not learn, and never what it did', () => {
    const quiet = withSnmp([host({ ip: '192.0.2.7' })], [said('192.0.2.7')])[0]!;
    expect(sweptFacts(quiet)).toEqual({ name: 'LAB-ACCESS-SW', vendor: 'Cisco', serial: 'FOC0000TEST', model: 'WS-C2960CX-8PC-L', klass: 'switch' });
    const known = withSnmp([host({
      ip: '192.0.2.7', hostname: 'lab-access-sw.example.test', vendor: 'Cisco Systems', serial: 'FOC2222TEST',
    })], [said('192.0.2.7')])[0]!;
    expect(sweptFacts(known)).toEqual({
      name: 'lab-access-sw.example.test', vendor: 'Cisco Systems', serial: 'FOC2222TEST', model: 'WS-C2960CX-8PC-L', klass: 'switch',
    });
    // A host SNMP could not classify claims no class.
    const linux = withSnmp([host()], [said('192.0.2.7', { class: 'unknown', vendor: null, model: null, serial: null })])[0]!;
    expect(sweptFacts(linux)).toEqual({ name: 'LAB-ACCESS-SW' });
  });

  it('says a virtual router\'s MAC is one, and names no maker from it', () => {
    // The sweep sends no maker for a virtual router's MAC: its prefix is the
    // protocol's, registered to whoever keeps the block.
    const vrrp = host({ mac: '00:00:5e:00:01:0a', vendor: null });
    expect(sweptMaker(vrrp)).toEqual({ text: 'Virtual router (VRRP group 10)', from: 'virtual' });
    expect(sweptFacts(vrrp).vendor).toBeUndefined();
    // A maker a result still carries for such a MAC is the registry's, not the router's.
    const stale = host({ mac: '00-00-0C-07-AC-05', vendor: 'Cisco Systems' });
    expect(sweptMaker(stale)).toEqual({ text: 'Virtual router (HSRP group 5)', from: 'virtual' });
    expect(sweptFacts(stale).vendor).toBeUndefined();
    // What the router answering there says of itself over SNMP still holds.
    const asked = withSnmp([host({ ip: '192.0.2.7', mac: '00:00:5e:00:01:0a', vendor: null })], [said('192.0.2.7')])[0]!;
    expect(sweptMaker(asked)).toEqual({ text: 'Virtual router (VRRP group 10) · Cisco', from: 'virtual' });
    expect(sweptFacts(asked).vendor).toBe('Cisco');
    // Any other MAC: the maker its prefix names, then the one SNMP names, then nothing.
    expect(sweptMaker(host({ mac: '02:5e:00:00:00:01', vendor: 'Example Maker' }))).toEqual({ text: 'Example Maker', from: 'mac' });
    expect(sweptMaker(withSnmp([host({ ip: '192.0.2.7', mac: '02:5e:00:00:00:01', vendor: null })], [said('192.0.2.7')])[0]!)).toEqual({ text: 'Cisco', from: 'snmp' });
    expect(sweptMaker(host({ mac: null, vendor: null }))).toBeNull();
  });

  it('fills a drawn device\'s gaps and replaces nothing a crawl wrote', () => {
    const h = withSnmp([host()], [said('192.0.2.7')])[0]!;
    expect(sweepPatch({}, h)).toMatchObject({ hostname: 'LAB-ACCESS-SW', vendor: 'Cisco', serial: 'FOC0000TEST', model: 'WS-C2960CX-8PC-L' });
    const crawled = sweepPatch({ hostname: 'CORE', vendor: 'Cisco Systems', serial: 'FOC1111TEST', model: 'C9300-48P', discoveredVia: 'SSH login' }, h);
    expect(crawled).toEqual({});
  });

  it('makes a host Discover devices can reach, though it has no login port open', () => {
    const rows = withSnmp([
      { ...host({ ip: '192.0.2.20' }), picked: true },
      { ...host({ ip: '192.0.2.21' }), picked: true },
      { ...host({ ip: '192.0.2.22' }), picked: false },
    ], [said('192.0.2.20'), said('192.0.2.22')]);
    expect(seedsFromHits(rows)).toEqual(['192.0.2.20']);
  });

  // A stopped identification used to be reported as though every ticked
  // host had been asked.
  it('says what came of it, and that it was stopped where it was', () => {
    const one = [said('192.0.2.7')];
    expect(snmpSummary(7, { identified: one, refused: 1, silent: 5 }))
      .toBe('Asked 7 hosts over SNMP: 1 said what they are, 1 refused the credential, 5 gave no answer.');
    expect(snmpSummary(7, { identified: one, refused: 1, silent: 5, stopped: false }))
      .toBe('Asked 7 hosts over SNMP: 1 said what they are, 1 refused the credential, 5 gave no answer.');
    expect(snmpSummary(40, { identified: one, refused: 0, silent: 2, stopped: true }))
      .toBe('Stopped. Of 40 hosts ticked, 1 said what they are, 0 refused the credential and 2 gave no answer before Stop.');
  });
});
