/**
 * What a discovery draws is arranged by the layout the Arrange by layer
 * button runs. Each of the nine invented topologies is crawled the least a
 * crawl can: every router, firewall and switch logged in to from a seed,
 * each naming its neighbours and the port at each end, and everything else
 * seen only as a neighbour. No platform, no spanning tree and no role is
 * given, so the layers come from the cabling and the seed alone.
 */
import { describe, expect, it } from 'vitest';

import { applied } from './layoutChecks.fixture';
import { LAYOUT_FIXTURES, type LayoutFixture } from './layoutFixtures';
import { footprintBox } from './layoutFootprint';
import { layoutReport } from './layoutRules';
import { arrangePage, footprintsOf } from './layoutScope';
import { tierLayout } from './tierLayout';
import { buildTopology, type TopologySource } from './topology';
import type { TopoEdge, TopoNode } from '../state/store';

const CLASS: Record<string, string> = {
  firewall: 'firewall', router: 'router', 'core-switch': 'switch', 'distribution-switch': 'switch', 'access-switch': 'switch',
  'l2-switch': 'switch', 'access-point': 'access-point', server: 'server', 'wireless-controller': 'wireless-controller',
};
const LOGGED_IN = new Set(['firewall', 'router', 'switch']);

/** A crawl of a topology from its first core, hub or spine. */
function crawlOf(f: LayoutFixture): TopologySource {
  const nodes = f.nodes.filter((n) => CLASS[n.data.deviceType]);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const klass = (id: string) => CLASS[byId.get(id)!.data.deviceType]!;
  const address = (id: string) => byId.get(id)!.data.addresses[0]?.address ?? '';
  const adj = new Map<string, { other: string; local: string; remote: string }[]>(nodes.map((n) => [n.id, []]));
  const ports = new Map<string, number>();
  const port = (id: string, kind: string) => {
    ports.set(id, (ports.get(id) ?? 0) + 1);
    return `${kind}1/0/${ports.get(id)}`;
  };
  for (const e of f.edges) {
    if (!byId.has(e.source) || !byId.has(e.target)) continue;
    const local = e.data.sourcePortLabel || port(e.source, 'Te');
    const remote = e.data.targetPortLabel || port(e.target, 'Gi');
    adj.get(e.source)!.push({ other: e.target, local, remote });
    adj.get(e.target)!.push({ other: e.source, local: remote, remote: local });
  }
  const seed = (['core-switch', 'router', 'distribution-switch', 'access-switch', 'l2-switch'] as const)
    .map((kind) => nodes.find((n) => n.data.deviceType === kind))
    .find(Boolean)!.id;
  const hops = new Map<string, number>([[seed, 0]]);
  const queue = [seed];
  for (let i = 0; i < queue.length; i += 1) {
    for (const l of adj.get(queue[i]!)!) {
      if (hops.has(l.other) || !LOGGED_IN.has(klass(l.other))) continue;
      hops.set(l.other, hops.get(queue[i]!)! + 1);
      queue.push(l.other);
    }
  }
  const neighbor = (l: { other: string; local: string; remote: string }) => ({
    deviceId: byId.get(l.other)!.data.label, serial: null, shortName: byId.get(l.other)!.data.label,
    addresses: [{ ip: address(l.other), interface: null, isManagement: true }],
    localInterface: l.local, remoteInterface: l.remote, platform: null, capabilities: [], version: null,
    class: klass(l.other), discoveredBy: 'lldp', chassisId: null, vendor: null,
  });
  const devices = nodes.filter((n) => hops.has(n.id)).map((n) => ({
    hostname: n.data.label, serial: null, address: address(n.id), addresses: [{ ip: address(n.id), interface: null, isManagement: true }],
    probeTarget: address(n.id), class: klass(n.id), platform: null, version: null, hops: hops.get(n.id)!, reachedBy: 'ssh', attached: [],
    neighbors: adj.get(n.id)!.map(neighbor),
  }));
  const notVisited = nodes.filter((n) => hops.has(n.id)).flatMap((n) => adj.get(n.id)!.filter((l) => !hops.has(l.other)).map(neighbor));
  return { devices, notVisited } as unknown as TopologySource;
}

/** The counts of a drawn crawl, by the names the topology gave its devices. */
function counted(f: LayoutFixture, nodes: TopoNode[], edges: TopoEdge[]) {
  const idOf = new Map(nodes.map((n) => [String((n.data as { label?: string }).label).toLowerCase(), n.id]));
  const level: Record<string, number> = {};
  for (const [id, l] of Object.entries(f.facts.level)) if (idOf.has(id)) level[idOf.get(id)!] = l;
  const pairs = f.facts.pairs.filter(([a, b]) => idOf.has(a) && idOf.has(b)).map(([a, b]) => [idOf.get(a)!, idOf.get(b)!] as const);
  const feet = footprintsOf(nodes, edges);
  return layoutReport({ devices: nodes.map((n) => ({ id: n.id, x: n.position.x, y: n.position.y, foot: feet.get(n.id)! })), links: edges, pairs, level });
}

describe('a discovery onto an empty page', () => {
  for (const build of LAYOUT_FIXTURES) {
    const f = build();
    it(`${f.key}: nothing on anything else, every link from a layer to the next pointing down, pairs side by side`, () => {
      const built = buildTopology(crawlOf(f), 'p');
      expect(built.nodes.length).toBeGreaterThanOrEqual(f.nodes.filter((n) => CLASS[n.data.deviceType]).length);
      const r = counted(f, built.nodes, built.edges);
      expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice], r.sample.join(' | ')).toEqual([0, 0, 0]);
      expect(r.wrongFeeds, r.sample.join(' | ')).toBe(0);
      expect(r.pairsSideBySide).toBe(r.pairs);
      // Placed by the layout, at whole pixels, from the page's corner.
      for (const n of built.nodes) {
        expect((n.data as { placedBy?: string }).placedBy).toBe('layout');
        expect(Number.isInteger(n.position.x) && Number.isInteger(n.position.y)).toBe(true);
      }
      expect(Math.min(...built.nodes.map((n) => n.position.y))).toBe(80);
      // The same crawl, the same picture.
      const again = buildTopology(crawlOf(f), 'p');
      const places = (nodes: TopoNode[]) => nodes.map((n) => [(n.data as { label?: string }).label, n.position.x, n.position.y]);
      expect(places(again.nodes)).toEqual(places(built.nodes));
    });
  }
});

describe('a discovery onto a page that has devices', () => {
  it('moves none of them, and puts what it found under them with no footprint on one of theirs', () => {
    // A ring of switches, arranged, with no addresses a crawl could take for its own.
    const ring = LAYOUT_FIXTURES.map((b) => b()).find((f) => f.key === '7-ring')!;
    const bare = (ring.nodes as unknown as TopoNode[]).map((n) => ({ ...n, data: { ...n.data, addresses: [] } }) as TopoNode);
    const existing = applied(bare, arrangePage(bare, ring.edges as unknown as TopoEdge[], tierLayout));
    const before = existing.map((n) => [n.id, n.position.x, n.position.y]);
    const campus = LAYOUT_FIXTURES.map((b) => b()).find((f) => f.key === '2-campus')!;
    const built = buildTopology(crawlOf(campus), 'p', { existingNodes: existing, existingEdges: ring.edges as unknown as TopoEdge[] });
    expect(existing.map((n) => [n.id, n.position.x, n.position.y])).toEqual(before);
    expect(Array.isArray(built.updated) ? built.updated.length : Object.keys(built.updated).length).toBe(0);
    expect(built.nodes.length).toBe(72);

    const oldFeet = footprintsOf(existing, ring.edges as unknown as TopoEdge[]);
    const newFeet = footprintsOf(built.nodes, built.edges);
    const old = existing.map((n) => footprintBox(n.position, oldFeet.get(n.id)!));
    const fresh = built.nodes.map((n) => footprintBox(n.position, newFeet.get(n.id)!));
    const lowest = Math.max(...old.map((b) => b.y + b.h));
    const left = Math.min(...old.map((b) => b.x));
    // A block of its own: 160 px under the lowest footprint, from the drawing's left edge.
    expect(Math.min(...fresh.map((b) => b.y))).toBe(Math.round(lowest + 160));
    expect(Math.min(...built.nodes.map((n) => n.position.x))).toBeGreaterThanOrEqual(Math.round(left));
    for (const a of fresh) for (const b of old) {
      expect(a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h).toBe(false);
    }
    const r = counted(campus, built.nodes, built.edges);
    expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice, r.wrongFeeds]).toEqual([0, 0, 0, 0]);
  });
});

describe('a device that completes a pair already drawn', () => {
  const at = (id: string, label: string, x: number, y: number, over: Record<string, unknown> = {}) =>
    ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label, hostname: label, deviceType: 'firewall', tags: ['discovered'], addresses: [], locked: false, maintenance: false, showDetails: false, placedBy: 'hand', ...over } }) as unknown as TopoNode;
  const met = (hostname: string, address: string, over: Record<string, unknown> = {}) => ({
    hostname, serial: null, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address, class: 'firewall',
    platform: null, version: null, hops: 0, reachedBy: 'ssh', attached: [], neighbors: [], ...over,
  });
  const cluster = (peer: string) => ({ ha: { kind: 'ha_cluster', name: 'fw', peers: [peer] } });
  const crawl = (devices: unknown[]) => ({ devices, notVisited: [] }) as unknown as TopologySource;
  const byLabel = (nodes: readonly TopoNode[], label: string) => nodes.find((n) => (n.data as { label?: string }).label === label)!;

  it('stands beside its partner, on the side that has room, with nothing drawn moved and the rest of the run under the page', () => {
    for (const taken of [false, true]) {
      const page = [at('fw1', 'FW-1', 300, 200), at('sw', 'SW-1', 300, 500, { deviceType: 'access-switch' }), ...(taken ? [at('next', 'PROXY', 450, 200)] : [])];
      const before = page.map((n) => ({ ...n.position }));
      const built = buildTopology(crawl([met('FW-1', '192.0.2.1', cluster('FW-2')), met('FW-2', '192.0.2.2', cluster('FW-1')), met('RTR-9', '192.0.2.9', { class: 'router' })]), 'p', { existingNodes: page, existingEdges: [] });
      expect(page.map((n) => n.position)).toEqual(before);
      const second = byLabel(built.nodes, 'FW-2');
      expect(second.position.y).toBe(200);
      expect(Math.sign(second.position.x - 300)).toBe(taken ? -1 : 1);
      expect(Math.abs(second.position.x - 300)).toBeLessThan(260);
      expect((second.data as { placedBy?: string }).placedBy).toBe('layout');
      expect(byLabel(built.nodes, 'RTR-9').position.y).toBeGreaterThan(576);
    }
  });

  it('is the second chassis of a pair that had one of them read', () => {
    const stack = {
      kind: 'stack-wise-virtual', peer: null, interSwitchLink: 'Hu1/0/25', peerReachable: null, unverified: true,
      members: ['1', '2'].map((id) => ({ id, role: null, state: null, model: null, serial: `FAKE-${id}`, mac: null, priority: null })),
    };
    const first = buildTopology(crawl([met('CORE', '192.0.2.5', { class: 'switch', stack })]), 'p').nodes;
    const one = { ...byLabel(first, 'CORE (1)'), position: { x: 640, y: 320 } } as TopoNode;
    const built = buildTopology(crawl([met('CORE', '192.0.2.5', { class: 'switch', stack })]), 'p', { existingNodes: [one], existingEdges: [] });
    const two = byLabel(built.nodes, 'CORE (2)');
    expect(two.position.y).toBe(320);
    expect(two.position.x).toBeGreaterThan(640);
    expect(two.position.x - 640).toBeLessThan(260);
  });
});
