/**
 * Two devices that share a name are two devices.
 *
 * Two switches nobody has named yet are both `Switch`; the `cr1` of two
 * sites are both `cr1` once a name is cut at its first dot. Each was
 * logged in to, at its own address, and each has its own serial. Keyed by
 * name alone they were drawn as one device with both serials (it read as a
 * stack of two) carrying both sets of links; the second was never drawn
 * or monitored, and a cable between the two was dropped as a link from a
 * device to itself.
 *
 * One device seen under two names, or at two addresses, is still one.
 */
import { describe, expect, it } from 'vitest';

import { buildTopology, findDrawnNode } from './topology';
import { applyChanges, reconcile } from './reconcile';
import { keptIdentities, reviewable } from './reviewFilter';
import { resultRows } from './crawlRun';
import type { CrawledDevice, Neighbor } from './ipc';
import type { DeviceNodeData, LinkData } from '../types/domain';
import type { TopoEdge, TopoNode } from '../state/store';

const neighbor = (name: string, address: string, local: string, remote: string, over: Partial<Neighbor> = {}): Neighbor => ({
  deviceId: name, serial: null, shortName: name.split('.')[0] ?? name, addresses: address ? [{ ip: address, interface: null, isManagement: true }] : [],
  localInterface: local, remoteInterface: remote, platform: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null, ...over,
});
const device = (hostname: string, address: string, serial: string | null, neighbors: Neighbor[], over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, serial, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address,
  class: 'switch', platform: null, version: null, neighbors, hops: 1, reachedBy: 'ssh', attached: [], ...over,
});

/** A core and two switches still called `Switch`, each cabled to the core and to each other. */
const estate = () => ({
  devices: [
    device('CORE', '192.0.2.1', 'FAKECORE001', [neighbor('Switch', '192.0.2.11', 'Gi1/0/11', 'Gi0/1'), neighbor('Switch', '192.0.2.12', 'Gi1/0/12', 'Gi0/1')], { hops: 0 }),
    device('Switch', '192.0.2.11', 'FAKE00000AA', [neighbor('CORE', '192.0.2.1', 'Gi0/1', 'Gi1/0/11'), neighbor('Switch', '192.0.2.12', 'Gi0/2', 'Gi0/2')]),
    device('Switch', '192.0.2.12', 'FAKE00000BB', [neighbor('CORE', '192.0.2.1', 'Gi0/1', 'Gi1/0/12'), neighbor('Switch', '192.0.2.11', 'Gi0/2', 'Gi0/2')]),
  ],
  notVisited: [],
});

type Page = { nodes: TopoNode[]; edges: TopoEdge[] };
const data = (n: TopoNode) => n.data as DeviceNodeData;
const primary = (n: TopoNode) => data(n).addresses?.find((a) => a.isPrimary)?.address ?? data(n).addresses?.[0]?.address ?? '';
const summary = (nodes: TopoNode[]) => nodes.map((n) => `${data(n).label} ${primary(n)} ${data(n).serial ?? '-'}`).sort();
const at = (nodes: TopoNode[], address: string) => nodes.find((n) => primary(n) === address);
const joined = (edges: TopoEdge[], a: TopoNode | undefined, b: TopoNode | undefined) =>
  edges.filter((e) => a && b && ((e.source === a.id && e.target === b.id) || (e.source === b.id && e.target === a.id)));

function crawlOnto(page: Page, result: { devices: CrawledDevice[]; notVisited: Neighbor[] }, ticked?: { name: string; address: string }[]) {
  const topo = buildTopology(result, 'p', { existingNodes: page.nodes, existingEdges: page.edges });
  const changes = reconcile({ page, topo, devices: result.devices, inScope: null });
  // The table as the panel has it, and what is ticked in it.
  const table = resultRows(result, new Set());
  const offered = reviewable(changes, page, topo, keptIdentities(ticked ?? table.filter((r) => r.picked), table));
  const after = applyChanges(page, offered.filter((c) => c.accept));
  return { topo, offered, page: { nodes: after.nodes, edges: after.edges } };
}

describe('two devices logged in to under one name', () => {
  it('are two devices, each with its own serial and its own links', () => {
    const t = buildTopology(estate(), 'p');
    expect(summary(t.nodes), 'the two were drawn as one').toEqual(['CORE 192.0.2.1 FAKECORE001', 'Switch 192.0.2.11 FAKE00000AA', 'Switch 192.0.2.12 FAKE00000BB']);
    const core = at(t.nodes, '192.0.2.1');
    const first = at(t.nodes, '192.0.2.11');
    const second = at(t.nodes, '192.0.2.12');
    expect(joined(t.edges, core, first).map((e) => (e.data as LinkData).sourcePortLabel + '/' + (e.data as LinkData).targetPortLabel).length).toBe(1);
    expect(joined(t.edges, core, second).length).toBe(1);
    expect(joined(t.edges, first, second).length, 'the cable between the two was dropped as a link to itself').toBe(1);
    expect(t.edges.length).toBe(3);
  });

  it('are two rows of the results table', () => {
    const rows = resultRows(estate(), new Set());
    expect(rows.map((r) => `${r.name} ${r.address}`)).toEqual(['CORE 192.0.2.1', 'Switch 192.0.2.11', 'Switch 192.0.2.12']);
    expect(new Set(rows.map((r) => r.key)).size, 'two rows under one key').toBe(3);
  });

  it('go through the review as two, and one can be left out', () => {
    const all = crawlOnto({ nodes: [], edges: [] }, estate());
    expect(summary(all.page.nodes)).toEqual(['CORE 192.0.2.1 FAKECORE001', 'Switch 192.0.2.11 FAKE00000AA', 'Switch 192.0.2.12 FAKE00000BB']);
    expect(all.page.edges.length).toBe(3);
    // Only the second ticked, with the core: the first is not drawn for sharing its name.
    const one = crawlOnto({ nodes: [], edges: [] }, estate(), [{ name: 'CORE', address: '192.0.2.1' }, { name: 'Switch', address: '192.0.2.12' }]);
    expect(summary(one.page.nodes), 'ticking one of the two drew both').toEqual(['CORE 192.0.2.1 FAKECORE001', 'Switch 192.0.2.12 FAKE00000BB']);
  });

  it('crawled again onto the page they are on, are found again as themselves', () => {
    const first = crawlOnto({ nodes: [], edges: [] }, estate());
    const again = crawlOnto(first.page, estate());
    expect(again.offered.filter((c) => c.kind === 'added').map((c) => c.title), 'a device already drawn was offered again').toEqual([]);
    expect(summary(again.page.nodes), 'a serial or an address crossed from one to the other').toEqual(summary(first.page.nodes));
    expect(again.page.edges.length).toBe(3);
  });

  it('crawled onto a page that has only the first of them, add the second beside it', () => {
    // Last month only one of the two answered.
    const before = crawlOnto({ nodes: [], edges: [] }, { devices: [device('Switch', '192.0.2.11', 'FAKE00000AA', [], { hops: 0 })], notVisited: [] }).page;
    const drawn = before.nodes[0]!;
    const today = crawlOnto(before, estate());
    expect(summary(today.page.nodes), 'the second was folded into the one already drawn').toEqual(['CORE 192.0.2.1 FAKECORE001', 'Switch 192.0.2.11 FAKE00000AA', 'Switch 192.0.2.12 FAKE00000BB']);
    expect(at(today.page.nodes, '192.0.2.11')?.id, 'the one already drawn is still that node').toBe(drawn.id);
  });

  it('differing only after the first dot of their names are two as well', () => {
    const t = buildTopology(
      { devices: [device('cr1.lon1', '192.0.2.21', 'FAKELON0001', []), device('cr1.ams1', '192.0.2.22', 'FAKEAMS0001', [])], notVisited: [] },
      'p',
    );
    expect(summary(t.nodes)).toEqual(['cr1.ams1 192.0.2.22 FAKEAMS0001', 'cr1.lon1 192.0.2.21 FAKELON0001']);
  });
});

describe('one device is still one device', () => {
  it('reached at two addresses with the same serial', () => {
    const t = buildTopology({ devices: [device('CORE', '192.0.2.1', 'FAKECORE001', []), device('CORE', '198.51.100.1', 'FAKECORE001', [])], notVisited: [] }, 'p');
    expect(t.nodes.length).toBe(1);
  });

  it('reached at two addresses with no serial read from either', () => {
    const t = buildTopology({ devices: [device('CORE', '192.0.2.1', null, []), device('CORE', '198.51.100.1', null, [])], notVisited: [] }, 'p');
    expect(t.nodes.length, 'with nothing to say they differ, a name is still one device').toBe(1);
  });

  it('a stack that answers with every member\'s serial, seen again with one', () => {
    const t = buildTopology({ devices: [device('STACK', '192.0.2.5', 'FAKEMEMBER1, FAKEMEMBER2', []), device('STACK', '192.0.2.6', 'FAKEMEMBER2', [])], notVisited: [] }, 'p');
    expect(t.nodes.length).toBe(1);
  });

  it('reported by a neighbour under the name of a device that was logged in to', () => {
    // The core says "ACCESS" at an address; ACCESS was reached at another of its addresses.
    const t = buildTopology(
      { devices: [device('CORE', '192.0.2.1', 'FAKECORE001', [neighbor('ACCESS', '192.0.2.99', 'Gi1/0/1', 'Gi0/1')], { hops: 0 }), device('ACCESS', '192.0.2.7', 'FAKEACC0001', [])], notVisited: [] },
      'p',
    );
    expect(summary(t.nodes)).toEqual(['ACCESS 192.0.2.7 FAKEACC0001', 'CORE 192.0.2.1 FAKECORE001']);
    expect(t.edges.length).toBe(1);
  });
});

describe('a device on the page, and another of its name found by a later crawl', () => {
  // Site 1 was crawled last month: its `Switch` is on the page.
  const site1 = () => crawlOnto({ nodes: [], edges: [] }, { devices: [device('Switch', '192.0.2.11', 'FAKE00000AA', [], { hops: 0 })], notVisited: [] }).page;

  it('is not taken for it: the drawn device keeps its address and its serial', () => {
    const page = site1();
    const drawn = page.nodes[0]!;
    // Today, site 2: another switch nobody has named.
    const today = crawlOnto(page, { devices: [device('Switch', '198.51.100.11', 'FAKE00000ZZ', [], { hops: 0 })], notVisited: [] });
    expect(summary(today.page.nodes), "another site's device was written over the one drawn").toEqual(['Switch 192.0.2.11 FAKE00000AA', 'Switch 198.51.100.11 FAKE00000ZZ']);
    expect(today.page.nodes.find((n) => n.id === drawn.id) && primary(today.page.nodes.find((n) => n.id === drawn.id)!)).toBe('192.0.2.11');
  });

  it('is still found again as itself when it is the same one, moved to a new address', () => {
    const page = site1();
    const today = crawlOnto(page, { devices: [device('Switch', '192.0.2.50', 'FAKE00000AA', [], { hops: 0 })], notVisited: [] });
    expect(today.page.nodes.length, 'a device found again by name and serial was drawn twice').toBe(1);
  });
});

describe('a swept host with the name of a device already drawn', () => {
  const drawn = (id: string, label: string, address: string, mac?: string) =>
    ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'access-switch', tags: [], addresses: [{ id: `${id}-a`, label: 'Management', address, isPrimary: true }], ...(mac ? { mac } : {}) } }) as never as TopoNode;

  it('is that device when nothing says otherwise, as before', () => {
    expect(findDrawnNode([drawn('n1', 'Switch', '192.0.2.11')], { name: 'Switch', address: '192.0.2.50' })).toBe('n1');
    expect(findDrawnNode([drawn('n1', 'Switch', '192.0.2.11', '00:00:5e:00:53:01')], { name: 'switch.example.net', address: '192.0.2.50', mac: '00:00:5E:00:53:01' })).toBe('n1');
  });

  it('is another device when its MAC is not the drawn one\'s', () => {
    // A MAC is assigned once at the factory: two of them are two devices,
    // whatever both are called.
    expect(findDrawnNode([drawn('n1', 'Switch', '192.0.2.11', '00:00:5e:00:53:01')], { name: 'Switch', address: '192.0.2.12', mac: '00:00:5e:00:53:02' }), 'another switch of the same name was taken for the one drawn').toBeUndefined();
    // Its own address still finds it, whatever was read of its MAC.
    expect(findDrawnNode([drawn('n1', 'Switch', '192.0.2.11', '00:00:5e:00:53:01')], { name: 'Switch', address: '192.0.2.11', mac: '00:00:5e:00:53:02' })).toBe('n1');
  });
});
