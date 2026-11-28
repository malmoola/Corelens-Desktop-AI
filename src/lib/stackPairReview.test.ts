/**
 * Both chassis of a pair reach the page.
 *
 * A StackWise Virtual or VSS pair answers on one address under one name
 * and is drawn as two chassis. The second has no address and a name of its
 * own, so no row ticked in the results carried anything that identified
 * it: the review dropped it, and with it the link between the two and
 * every link on the second chassis' ports. The next crawl, finding only
 * the first chassis on the page, offered the second's links on the first.
 */
import { describe, expect, it } from 'vitest';

import { buildTopology, identity } from './topology';
import { applyChanges, reconcile } from './reconcile';
import { reviewable } from './reviewFilter';
import type { CrawledDevice, Neighbor } from './ipc';
import type { DeviceNodeData, LinkData } from '../types/domain';
import type { TopoEdge, TopoNode } from '../state/store';

const neighbor = (name: string, local: string | null, remote: string | null, over: Partial<Neighbor> = {}): Neighbor => ({
  deviceId: name, serial: null, shortName: name, addresses: [{ ip: '', interface: null, isManagement: false }],
  localInterface: local, remoteInterface: remote, platform: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null, ...over,
});
const device = (hostname: string, address: string, neighbors: Neighbor[], over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, serial: null, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address,
  class: 'switch', platform: null, version: null, neighbors, hops: 0, reachedBy: 'ssh', attached: [], ...over,
});
const svl = {
  kind: 'stack-wise-virtual',
  members: [
    { id: '1', role: null, state: null, model: null, serial: 'FAKESERIAL1', mac: null, priority: null },
    { id: '2', role: null, state: null, model: null, serial: 'FAKESERIAL2', mac: null, priority: null },
  ],
  peer: null, interSwitchLink: 'HundredGigE1/0/25', peerReachable: null, unverified: true,
};
// The pair, and an access switch cabled to a port on the second chassis.
const crawl = () => ({
  devices: [
    device('CORE-SW', '192.0.2.1', [neighbor('ACC-SW1', 'Te2/0/1', 'Gi0/1')], { stack: svl } as never),
    device('ACC-SW1', '192.0.2.2', [neighbor('CORE-SW', 'Gi0/1', 'Te2/0/1')], { hops: 1 }),
  ],
  notVisited: [],
});
/** The rows ticked in the results table, as the panel turns them into identities. */
const ticked = (rows: [string, string][]) => new Set(rows.flatMap(([name, address]) => [identity(name, address), `a:${address}`]));
const everything = ticked([['CORE-SW', '192.0.2.1'], ['ACC-SW1', '192.0.2.2']]);

type Page = { nodes: TopoNode[]; edges: TopoEdge[] };
/** A crawl taken through the review, everything it offers ticked accepted, and applied. */
function crawlOnto(page: Page, keep: ReadonlySet<string>) {
  const result = crawl();
  const topo = buildTopology(result, 'p', { existingNodes: page.nodes, existingEdges: page.edges });
  const changes = reconcile({ page, topo, devices: result.devices, inScope: null });
  const offered = reviewable(changes, page, topo, keep);
  const after = applyChanges(page, offered.filter((c) => c.accept));
  return { offered, page: { nodes: after.nodes, edges: after.edges } };
}
const labelOf = (n: TopoNode) => (n.data as DeviceNodeData).label;
const labels = (page: Page) => page.nodes.map(labelOf).sort();
const named = (page: Page, label: string) => page.nodes.find((n) => labelOf(n) === label);
const linkOn = (page: Page, port: string) => page.edges.find((e) => [(e.data as Partial<LinkData>).sourcePortLabel, (e.data as Partial<LinkData>).targetPortLabel].includes(port));
const joins = (e: TopoEdge | undefined, a: TopoNode | undefined, b: TopoNode | undefined) =>
  Boolean(e && a && b && ((e.source === a.id && e.target === b.id) || (e.source === b.id && e.target === a.id)));

describe('a chassis pair taken through the review', () => {
  it('puts both chassis on the page, the link between them, and the second chassis\' links', () => {
    const { page } = crawlOnto({ nodes: [], edges: [] }, everything);
    expect(labels(page), 'the second chassis never reached the page').toEqual(['ACC-SW1', 'CORE-SW (1)', 'CORE-SW (2)']);
    const first = named(page, 'CORE-SW (1)');
    const second = named(page, 'CORE-SW (2)');
    const isl = page.edges.find((e) => (e.data as Partial<LinkData>).label === 'HundredGigE1/0/25');
    expect(joins(isl, first, second), 'the link that makes them a pair was left off').toBe(true);
    expect(joins(linkOn(page, 'Te2/0/1'), second, named(page, 'ACC-SW1')), 'the access switch was left unconnected').toBe(true);
  });

  it('leaves the second chassis out when its pair was not ticked', () => {
    const { page } = crawlOnto({ nodes: [], edges: [] }, ticked([['ACC-SW1', '192.0.2.2']]));
    expect(labels(page)).toEqual(['ACC-SW1']);
  });

  it('crawled again, lands the second chassis\' links on the second chassis, and offers nothing new', () => {
    const first = crawlOnto({ nodes: [], edges: [] }, everything);
    const again = crawlOnto(first.page, everything);
    const added = again.offered.filter((c) => c.kind === 'added');
    expect(added.map((c) => c.title), 'a pair already drawn was offered again').toEqual([]);
    expect(labels(again.page)).toEqual(['ACC-SW1', 'CORE-SW (1)', 'CORE-SW (2)']);
    expect(again.page.edges.length).toBe(first.page.edges.length);
  });

  it('crawled again onto a page that has only the first chassis, makes the second and lands its links there', () => {
    // A page as the fault left it: the first chassis, and the access switch
    // with no link.
    const whole = crawlOnto({ nodes: [], edges: [] }, everything).page;
    const firstOnly = named(whole, 'CORE-SW (1)')!;
    const access = named(whole, 'ACC-SW1')!;
    const again = crawlOnto({ nodes: [firstOnly, access], edges: [] }, everything);
    expect(labels(again.page)).toEqual(['ACC-SW1', 'CORE-SW (1)', 'CORE-SW (2)']);
    const second = named(again.page, 'CORE-SW (2)');
    const uplink = linkOn(again.page, 'Te2/0/1');
    expect(joins(uplink, second, access), "the second chassis' link was drawn on the first").toBe(true);
    expect(joins(again.page.edges.find((e) => (e.data as Partial<LinkData>).label === 'HundredGigE1/0/25'), named(again.page, 'CORE-SW (1)'), second)).toBe(true);
    // And the first chassis is still the one node it was.
    expect(again.page.nodes.filter((n) => labelOf(n) === 'CORE-SW (1)').length).toBe(1);
    expect(named(again.page, 'CORE-SW (1)')!.id).toBe(firstOnly.id);
  });
});
