import { describe, expect, it } from 'vitest';

import { cables, endpointSource, graphSummary, graphSummaryLine, managedHow, managedRelations, nodeKindLabel, waysOut } from './collectionGraph';
import type { TopologyBuilt } from './ipc';
import { readText } from './sourceText.fixture';
import { topologyCsv, topologyMarkdown } from './topologyExport';

// What the topology builder gives for a firewall cabled to one switch,
// with a default route to a public next hop, a switch it manages over
// FortiLink with no port named and an access point only its controller
// lists. Invented names, documentation addresses.
const built = JSON.parse(readText(new URL('./fixtures/collection-view.json', import.meta.url))) as TopologyBuilt;
const g = built.graph;

describe('a collection graph with a way out and managed devices', () => {
  it('counts as links only what is a cable', () => {
    expect(g.links.map((l) => l.kind).sort()).toEqual(['default_route', 'lldp']);
    expect(cables(g).map((l) => l.kind)).toEqual(['lldp']);
    expect(graphSummary(g)).toMatchObject({ devices: 4, links: 1, both: 0, inferred: 0, waysOut: 1, managed: 2 });
  });

  it('says how many ways out and managed devices there are, apart from the links', () => {
    const line = graphSummaryLine(g);
    expect(line).toContain('4 devices, 1 link (0 seen from both ends');
    expect(line).toContain('1 way out named by a default route');
    expect(line).toContain('2 devices managed with no port named');
    // A graph with neither says nothing of them.
    expect(graphSummaryLine({ ...g, nodes: g.nodes.filter((n) => n.kind !== 'way_out'), links: cables(g), managed: [] })).not.toMatch(/way out|managed/);
  });

  it('lists each way out by the device, the port its route leaves by and the next hop', () => {
    expect(waysOut(g).map((w) => [w.device, w.port, w.address])).toEqual([['FW-A', 'wan1', '203.0.113.1']]);
    expect(waysOut(g)[0]!.evidence[0]!.note).toContain('default route');
  });

  it('lists what each controller manages, and how, by name', () => {
    expect(managedRelations(g).map((m) => [m.controller, m.device, m.how, m.via])).toEqual([
      ['FW-A', 'FSWFAKE0000001', managedHow('fortilink'), 'fortilink'],
      ['FW-A', 'AP-EAST', managedHow('controller'), null],
    ]);
    expect(managedHow('fortilink')).toBe('FortiLink');
    // A graph built before the list existed has none.
    expect(managedRelations({ ...g, managed: undefined })).toEqual([]);
  });

  it('names a way out for what it is wherever a node kind is shown', () => {
    expect(nodeKindLabel('way_out')).toBe('way out (the next hop of a default route, not collected)');
    expect(nodeKindLabel('collected')).toBe('collected');
  });

  it('writes the CSV with the way out and the managed devices under kinds of their own', () => {
    const rows = topologyCsv(g).trim().split('\n').slice(1);
    expect(rows.filter((r) => r.includes(',lldp,'))).toHaveLength(1);
    expect(rows.find((r) => r.startsWith('FW-A,wan1,203.0.113.1,,default_route,'))).toBeTruthy();
    // No port on either end: the controller's logical interface is no port.
    expect(rows.find((r) => r.startsWith('FW-A,,FSWFAKE0000001,,managed_fortilink,'))).toBeTruthy();
    expect(rows.find((r) => r.startsWith('FW-A,,AP-EAST,,managed_controller,'))).toBeTruthy();
    expect(rows).toHaveLength(4);
  });

  it('writes the Markdown with the links, the ways out and the managed devices apart', () => {
    const md = topologyMarkdown(g, 'col-1');
    const section = (title: string) => md.split(/^## /m).find((s) => s.startsWith(`${title}\n`)) ?? '';
    expect(section('Links')).toContain('| SW-C GigabitEthernet0/1 | FW-A lan2 | lldp | 0.7 |');
    expect(section('Links')).not.toContain('203.0.113.1');
    expect(section('Ways out')).toContain('| FW-A wan1 | 203.0.113.1 |');
    expect(section('Managed with no port named')).toContain('| FW-A | FSWFAKE0000001 | FortiLink | fortilink |');
    expect(section('Managed with no port named')).toContain('| FW-A | AP-EAST | its controller\'s list |  |');
    expect(section('Devices')).toContain('| 203.0.113.1 | way out (the next hop of a default route, not collected) |  | 203.0.113.1 |');
  });
});

describe('how a host of a collection graph was placed', () => {
  it('reads the words it knows, a graph from before the word as a forwarding table, and no other word as one of them', () => {
    const at = (source?: string) => endpointSource({ source });
    expect(['mac_table', 'arp', 'wireless', 'device_list'].map(at)).toEqual(['mac_table', 'arp', 'wireless', 'device_list']);
    expect(at(undefined)).toBe('mac_table');
    expect(at('lease_list')).toBe('other');
    // And the table an address came from is typed on the graph.
    const withTable: TopologyBuilt['graph'] = { ...g, arp_addresses: { 'n:sw-c': { device: 'FW-A', command: 'get system arp', note: 'by its MAC', source: 'mac_table' } } };
    expect(withTable.arp_addresses!['n:sw-c']!.source).toBe('mac_table');
  });
});
