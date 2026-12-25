import { describe, expect, it } from 'vitest';

import { guessMapping, mapRows, type MappedDevices } from './columnMap';
import { parseCsv } from './csv';
import { matchLinkRows, uplinkRows } from './linkImport';
import { asBuiltCsv, asBuiltWorkbook, portsCsv, probeResultsCsv, vlansCsv } from './tableCsv';
import { unzipStored } from './xlsxReadBack';
import { asBuiltView } from './reportData';
import { ADDR_A, VERSION_A, sampleAsBuilt } from './asBuilt.fixture';
import { emptyDocument } from '../state/store';
import type { TopoEdge, TopoNode } from '../state/store';
import type { Probe } from '../types/domain';

const doc = () => {
  const d = emptyDocument();
  const sw = {
    id: 'sw', type: 'device', position: { x: 0, y: 0 },
    data: {
      label: 'ACCESS-SW7', deviceType: 'access-switch', tags: [], addresses: [],
      inventory: {
        collectedAt: 0, routes: [], spanningTree: [],
        vlans: [{ id: 20, name: 'PRINTERS' }, { id: 10, name: 'STAFF' }],
        ports: [
          { port: 'Gi0/1', status: 'connected', mode: 'trunk', vlan: 1, trunkVlans: '1,10,20', speed: '1000', duplex: 'full', errors: { input: 3, crc: 2, output: 0, collisions: 0, resets: 1, drops: 4 } },
          { port: 'Gi0/2', description: 'desk, 12', status: 'notconnect', mode: 'access', vlan: 10 },
          { port: 'Gi0/3', status: 'connected', mode: 'access', vlan: 10 },
        ],
      },
    },
  } as unknown as TopoNode;
  d.pages[0]!.nodes = [sw];
  d.probes = [{ id: 'p1', objectKind: 'node', objectId: 'sw', name: 'Ping', kind: 'tcp', target: '192.0.2.7', tcpPort: 22, enabled: true } as Probe];
  return d;
};

describe('table CSVs', () => {
  it('lists every port with its counters', () => {
    const rows = parseCsv(portsCsv(doc()));
    expect(rows[0]!.slice(0, 3)).toEqual(['Device', 'Page', 'Port']);
    expect(rows).toHaveLength(4);
    expect(rows[1]).toEqual(['ACCESS-SW7', 'Page 1', 'Gi0/1', '', 'connected', '1000', 'full', 'trunk', '1', '1,10,20', '3', '2', '0', '0', '4', '1']);
    expect(rows[2]![3]).toBe('desk, 12');
  });

  it('lists VLANs in number order with their access ports', () => {
    expect(parseCsv(vlansCsv(doc())).slice(1)).toEqual([
      ['10', 'STAFF', 'ACCESS-SW7', 'Page 1', '2'],
      ['20', 'PRINTERS', 'ACCESS-SW7', 'Page 1', '0'],
    ]);
  });

  it('lists what every probe last found, and its availability over the samples held', () => {
    const runtime = new Map([['p1', { probeId: 'p1', status: 'warning' as const, lastRttMs: 12.5, lastSuccessMs: 86_400_000, lastFailureMs: null, lastSummary: 'slow', consecutiveFailures: 0, failureThreshold: 3 }]]);
    const samples = new Map([['p1', [{ timestampMs: 1, status: 'healthy', rttMs: 1 }, { timestampMs: 2, status: 'down', rttMs: null }]]]);
    const rows = parseCsv(probeResultsCsv(doc(), runtime, samples));
    expect(rows[1]).toEqual(['ACCESS-SW7', 'Ping', 'tcp', '192.0.2.7:22', 'yes', 'warning', '12.5', '1970-01-02T00:00:00.000Z', '', '0', '50', '2', 'slow']);
  });

  it('lists each device once for an as-built, with where it is and what it is cabled to', () => {
    const d = doc();
    const sw = d.pages[0]!.nodes[0]!;
    Object.assign(sw.data, {
      hostname: 'access-sw7.example', role: 'Access', vendor: 'Example', model: 'EX-48', serial: 'SN-0007', assetTag: 'A-7',
      osVersion: '1.2.3', site: 'Site B', rack: 'R2', rackU: 12, rackUnits: 1, notes: 'Floor 2, east',
      stackKind: 'stack', stackMembers: '1: SN-0007\n2: SN-0008',
      addresses: [
        { id: 'a1', label: 'Loopback0', address: '198.51.100.7', isPrimary: false },
        { id: 'a2', label: 'Management', address: '192.0.2.7', isPrimary: true },
      ],
    });
    const core = { id: 'core', type: 'device', position: { x: 0, y: 0 }, data: { label: 'CORE-1', deviceType: 'core-switch', tags: [], addresses: [], site: 'Site A' } } as unknown as TopoNode;
    const zone = { id: 'z', type: 'device', position: { x: 0, y: 0 }, data: { label: 'DMZ', deviceType: 'zone', tags: [], addresses: [] } } as unknown as TopoNode;
    const note = { id: 'n', type: 'note', position: { x: 0, y: 0 }, data: { body: 'x' } } as unknown as TopoNode;
    d.pages[0]!.nodes.push(core, zone, note);
    d.pages[0]!.edges = [
      { id: 'e1', source: 'sw', target: 'core', data: { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Te1/1' } },
      { id: 'e2', source: 'core', target: 'sw', data: { sourcePortLabel: '', targetPortLabel: '' } },
      { id: 'e3', source: 'n', target: 'sw', data: { kind: 'leader' } },
    ] as unknown as TopoEdge[];

    const rows = parseCsv(asBuiltCsv(d));
    expect(rows[0]).toEqual([
      'Device', 'Hostname', 'Type', 'Role', 'Vendor', 'Model', 'Serial number', 'Asset tag',
      'Software', 'Management IP', 'Other addresses', 'MAC address', 'Site', 'Rack', 'Rack U', 'Height (U)',
      'Stack', 'Stack members', 'Ports in use', 'VLANs', 'Connects to', 'Last read', 'Page', 'Notes',
    ]);
    // Site A before Site B; the zone and the note are not devices.
    expect(rows.slice(1).map((r) => r[0])).toEqual(['CORE-1', 'ACCESS-SW7']);
    expect(rows[1]![20]).toBe('Te1/1 to ACCESS-SW7 Gi0/1; ACCESS-SW7');
    expect(rows[2]).toEqual([
      'ACCESS-SW7', 'access-sw7.example', 'access-switch', 'Access', 'Example', 'EX-48', 'SN-0007', 'A-7',
      '1.2.3', '192.0.2.7', 'Loopback0: 198.51.100.7', '', 'Site B', 'R2', '12', '1',
      'stack', '1: SN-0007; 2: SN-0008', '2 of 3', '10,20', 'Gi0/1 to CORE-1 Te1/1; CORE-1', '', 'Page 1', 'Floor 2, east',
    ]);
  });

  it('puts the as-built tables in one workbook, a tab each', () => {
    const d = doc();
    d.pages[0]!.nodes.push({ id: 'c', type: 'device', position: { x: 0, y: 0 }, data: { label: 'CORE-1', deviceType: 'core-switch', tags: [], rackU: 4 } } as unknown as TopoNode);
    d.pages[0]!.edges = [{ id: 'e', source: 'c', target: 'sw', data: { sourcePortLabel: 'Te1/1', targetPortLabel: 'Gi0/1', cableType: 'fiber-mm' } }] as unknown as TopoEdge[];
    const files = unzipStored(asBuiltWorkbook(d));
    const tabs = [...files.get('xl/workbook.xml')!.matchAll(/<sheet name="([^"]+)"/g)].map((m) => m[1]);
    expect(tabs).toEqual(['Devices', 'Links', 'Ports', 'VLANs', 'Addresses']);
    expect(files.get('xl/worksheets/sheet1.xml')).toContain('>ACCESS-SW7<');
    // A rack unit is a number in the sheet, not text that looks like one.
    expect(files.get('xl/worksheets/sheet1.xml')).toMatch(/<c r="O\d+"><v>4<\/v><\/c>/);
    expect(files.get('xl/worksheets/sheet2.xml')).toContain('>Te1/1<');
    expect(files.get('xl/worksheets/sheet2.xml')).toContain('>fiber-mm<');
    expect(files.get('xl/worksheets/sheet3.xml')).toContain('>Gi0/2<');
    expect(files.get('xl/worksheets/sheet4.xml')).toContain('>PRINTERS<');
  });

  it("adds a collection run's tables, every row with its source", () => {
    const files = unzipStored(asBuiltWorkbook(doc(), new Date(0), asBuiltView(sampleAsBuilt())));
    const tabs = [...files.get('xl/workbook.xml')!.matchAll(/<sheet name="([^"]+)"/g)].map((m) => m[1]);
    expect(tabs).toEqual(['Devices', 'Links', 'Ports', 'VLANs', 'Addresses', 'Run inventory', 'Run HA and stacks', 'Run addresses', 'Run VRFs', 'Run configuration', 'Run citations', 'Run gaps']);
    const sheet = (name: string) => files.get(`xl/worksheets/sheet${tabs.indexOf(name) + 1}.xml`)!;
    const inventory = sheet('Run inventory');
    expect(inventory).toContain('>Source<');
    expect(inventory).toContain(`>show version on EDGE-SW1, log line 1, 2026-11-30 09:00:01 UTC (${VERSION_A.handle})<`);
    // A device's own parts are one tab, the device named on each row; a
    // withheld part is a row saying so.
    const addresses = sheet('Run addresses');
    expect(addresses).toContain('>Device<');
    expect(addresses).toContain('>192.0.2.1/24<');
    expect(addresses).toContain(`(${ADDR_A.handle})<`);
    expect(addresses).toContain('>withheld: Addresses: EDGE-SW2 held something that looks like a secret<');
    expect(sheet('Run citations')).toContain('>show access-lists<');
    const gaps = sheet('Run gaps');
    expect(gaps).toContain('>None found by show switch at 2026-11-30 09:00:04 UTC<');
    expect(gaps).toContain('>show ip route failed (timeout): no prompt after 30 s<');
  });

  it('is the drawing alone without a run', () => {
    const files = unzipStored(asBuiltWorkbook(doc(), new Date(0)));
    expect([...files.get('xl/workbook.xml')!.matchAll(/<sheet name="([^"]+)"/g)]).toHaveLength(5);
  });
});

describe('the as-built device list read back by the application', () => {
  const dev = (id: string, label: string, over: Record<string, unknown> = {}) =>
    ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'access-switch', tags: [], addresses: [], ...over } }) as unknown as TopoNode;
  const cable = (id: string, source: string, target: string, s = '', t = '') =>
    ({ id, source, target, type: 'live', data: { sourcePortLabel: s, targetPortLabel: t } }) as unknown as TopoEdge;
  const page = () => {
    const d = emptyDocument();
    d.pages[0]!.nodes = [
      dev('d1', 'DIST-1', { rack: 'R1', rackU: 12, rackUnits: 2 }), dev('a1', 'ACC-1'), dev('a2', 'ACC 2 to 4'), dev('ap', 'AP-1'), dev('x', 'ALONE'),
    ];
    d.pages[0]!.edges = [
      cable('e1', 'd1', 'a1', 'Gi1/0/1', 'Gi1/0/49'), cable('e2', 'd1', 'a2', 'Gi1/0/2', 'Gi1/0/49'), cable('e3', 'a1', 'ap', 'Gi1/0/1', 'eth0'),
      // Two cables side by side, their ports not named; and one named at one end.
      cable('e4', 'a1', 'a2'), cable('e5', 'a1', 'a2'), cable('e6', 'ap', 'a2', '', 'Gi1/0/9'),
    ];
    return d;
  };
  const read = () => {
    const grid = parseCsv(asBuiltCsv(page()));
    const mapping = guessMapping(grid[0]!, 'devices');
    return { header: grid[0]!, mapping, rows: (mapRows(grid, mapping, 'devices') as MappedDevices).rows };
  };

  it('its Height (U) is the field of that name', () => {
    const { header, mapping, rows } = read();
    expect(mapping.rackUnits).toBe(header.indexOf('Height (U)'));
    expect(rows.find((r) => r.name === 'DIST-1')).toMatchObject({ rack: 'R1', rackU: 12, rackUnits: 2 });
  });

  it('its Connects to column gives back every cable once, with its ports', () => {
    const { rows } = read();
    const out = uplinkRows(rows, []);
    const told = out.links.map((l) => [[l.source, l.sourcePort], [l.target, l.targetPort]].map((e) => e.join(' ').trim()).sort().join(' - ')).sort();
    expect(told).toEqual([
      'ACC 2 to 4 - ACC-1', 'ACC 2 to 4 - ACC-1', 'ACC 2 to 4 Gi1/0/49 - DIST-1 Gi1/0/2', 'ACC 2 to 4 Gi1/0/9 - AP-1',
      'ACC-1 Gi1/0/1 - AP-1 eth0', 'ACC-1 Gi1/0/49 - DIST-1 Gi1/0/1',
    ]);
    // Every device that has a cable is counted as naming one; none is left over.
    expect([out.named, out.unnamed]).toEqual([4, 0]);
  });

  it('a cell that names nobody there is is promised no link', () => {
    const rows = read().rows.slice(0, 1).map((r) => ({ ...r, uplink: 'Gi1/0/1 to SOMEWHERE eth0' }));
    const out = uplinkRows(rows, ['ACC-9']);
    expect([out.named, out.unnamed]).toEqual([0, 1]);
    expect(out.links.map((l) => l.target)).toEqual(['Gi1/0/1 to SOMEWHERE eth0']);
    expect(uplinkRows([{ ...rows[0]!, uplink: 'acc-9' }], ['ACC-9']).links.map((l) => l.target)).toEqual(['ACC-9']);
  });

  /** What a cell of this text on a row for FW-1 comes to, with these devices there. */
  const cell = (uplink: string, ...there: string[]) => {
    const row = { ...read().rows[0]!, name: 'FW-1', page: undefined };
    const out = uplinkRows([{ ...row, uplink }], there);
    return { links: out.links.filter((l) => there.includes(l.target)).map((l) => [l.sourcePort, l.target, l.targetPort].join('|')), left: out.links.filter((l) => !there.includes(l.target)).map((l) => l.target), counts: [out.named, out.unnamed] };
  };

  it.each(['SW-1 / SW-2', 'SW-1/SW-2', 'SW-1 and SW-2', 'SW-1, SW-2', 'SW-1 & SW-2', 'SW-1\nSW-2', 'SW-1; SW-2'])('a cell that lists two devices, %j, is a link to each', (text) => {
    expect(cell(text, 'SW-1', 'SW-2')).toEqual({ links: ['|SW-1|', '|SW-2|'], left: [], counts: [1, 0] });
  });

  it('what a list names that is nowhere is said, and the rest linked', () => {
    expect(cell('SW-1 and SW-9', 'SW-1')).toEqual({ links: ['|SW-1|'], left: ['SW-9'], counts: [1, 1] });
    expect(cell('Gi1/0/1 to SW-1 Gi1/0/2; Gi1/0/3 to SW-9 Gi1/0/2', 'SW-1')).toEqual({ links: ['Gi1/0/1|SW-1|Gi1/0/2'], left: ['Gi1/0/3 to SW-9 Gi1/0/2'], counts: [1, 1] });
  });

  it('a cell that only starts with a name is no link to it, unless a port follows', () => {
    for (const text of ['Core switch room 2', 'Core 2', 'Core and more']) expect(cell(text, 'Core').links, text).toEqual(text === 'Core and more' ? ['|Core|'] : []);
    expect(cell('Core switch room 2', 'Core')).toMatchObject({ left: ['Core switch room 2'], counts: [0, 1] });
    expect(cell('DIST-1 Gi1/0/1', 'DIST-1').links).toEqual(['|DIST-1|Gi1/0/1']);
    expect(cell('DIST-1 port 3', 'DIST-1').links).toEqual(['|DIST-1|port 3']);
  });

  it('a port called what a device is called is the port', () => {
    expect(cell('wan1 to ISP-A', 'ISP-A', 'WAN1')).toEqual({ links: ['wan1|ISP-A|'], left: [], counts: [1, 0] });
    // A name with a word of a list in it, and a port that is a bundle's.
    expect(cell('Gi1 to HQ and Lab Gi2', 'HQ', 'Lab', 'HQ and Lab').links).toEqual(['Gi1|HQ and Lab|Gi2']);
    expect(cell('Po1 (Gi1, Gi2) to SW-2 Po7 (Gi3, Gi4)', 'SW-2').links).toEqual(['Po1 (Gi1, Gi2)|SW-2|Po7 (Gi3, Gi4)']);
    expect(cell('LAN A to SW-2 HA link', 'SW-2').links).toEqual(['LAN A|SW-2|HA link']);
  });

  it('a page and its copy, with the same names, have each cable once each', () => {
    const d = page();
    const copy = { ...d.pages[0]!, id: 'copy', name: 'Copy of it' };
    copy.nodes = copy.nodes.map((n) => ({ ...n, id: `c-${n.id}` }));
    copy.edges = copy.edges.map((e) => ({ ...e, id: `c-${e.id}`, source: `c-${e.source}`, target: `c-${e.target}` }));
    d.pages.push(copy);
    const grid = parseCsv(asBuiltCsv(d));
    const mapping = guessMapping(grid[0]!, 'devices');
    const rows = (mapRows(grid, mapping, 'devices') as MappedDevices).rows;
    const at = new Map(rows.map((r, i) => [i, r.page]));
    const { links } = uplinkRows(rows, rows.map((r) => r.name));
    expect(links).toHaveLength(12);
    const ids = rows.map((_, i) => `n${i}`);
    const { matched } = matchLinkRows(links, new Map(), ids);
    expect(matched).toHaveLength(12);
    for (const m of matched) expect(at.get(ids.indexOf(m.source))).toBe(at.get(ids.indexOf(m.target)));
    expect(new Set(matched.map((m) => [m.source, m.row.sourcePort, m.target, m.row.targetPort].join())).size).toBe(10);

    // Without the column, each pair of the two still has its own.
    const plain = uplinkRows(rows.map((r) => ({ ...r, page: undefined })), []).links.filter((l) => l.sourcePort && l.targetPort);
    expect(plain).toHaveLength(6);
    expect(new Set(plain.flatMap((l) => [`${l.sourceRow} ${l.sourcePort}`, `${l.targetRow} ${l.targetPort}`])).size).toBe(12);
  });
});
