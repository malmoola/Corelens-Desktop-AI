import { describe, expect, it } from 'vitest';

import {
  buildTopology,
  chassisOfPort,
  findDrawnNode,
  identity,
  identitiesOfNode,
  macKey,
  stackFields,
  shortInterface,
  CLASS_GLYPH,
  glyphFor,
} from './topology';
import type { CrawledDevice, DeviceClassName, Neighbor } from './ipc';
import { inferredSwitches, selectAttached } from './attached';
import { pagesAsRead } from './migrate';
import type { DeviceNodeData, LinkData, VirtualAddress } from '../types/domain';
import { drawsStacked } from './stacked';
import { kindOf, strokeFor } from './linkStyle';
import { ROLE_TYPE } from './roles';
import { inventoryRows } from './inventoryTable';
import { anyOverlap } from './layoutPieces';
import { footprintsOf } from './layoutScope';
import { reconcile } from './reconcile';
import type { TopoEdge } from '../state/store';

const neighbor = (
  name: string,
  local: string | null,
  remote: string | null,
  over: Partial<Neighbor> = {},
): Neighbor => ({
  deviceId: name,
  serial: null,
  shortName: name.split('.')[0] ?? name,
  addresses: over.addresses ?? [{ ip: '', interface: null, isManagement: false }],
  localInterface: local,
  remoteInterface: remote,
  platform: null,
  capabilities: [],
  version: null,
  class: 'switch',
  discoveredBy: 'cdp',
  chassisId: null,
  vendor: null,
  ...over,
});

const device = (
  hostname: string,
  address: string,
  neighbors: Neighbor[],
  over: Partial<CrawledDevice> = {},
): CrawledDevice => ({
  hostname,
  serial: null,
  address,
  addresses: [{ ip: address, interface: null, isManagement: true }],
  probeTarget: address,
  class: 'switch',
  platform: null,
  version: null,
  neighbors,
  hops: 0,
  reachedBy: 'ssh',
  attached: [],
  ...over,
});

/** A device node as the ping sweep leaves it on the canvas. */
const sweptNode = (
  id: string,
  label: string,
  address: string,
  mac?: string,
): { id: string; type: string; position: { x: number; y: number }; data: DeviceNodeData } => ({
  id,
  type: 'device',
  position: { x: 100, y: 400 },
  data: {
    label,
    deviceType: 'generic',
    tags: [],
    addresses: [{ id: `${id}-a`, label: 'Discovered', address, isPrimary: true }],
    locked: false,
    maintenance: false,
    showDetails: true,
    ...(mac ? { mac } : {}),
  } as DeviceNodeData,
});

/** A MAC on a switch port, as the crawler reports one. */
const attached = (mac: string, port: string, over: Record<string, unknown> = {}) => ({
  mac,
  port,
  address: null,
  vendor: null,
  hostname: null,
  class: null,
  portPopulation: 1,
  vlan: null,
  ...over,
});

const labels = (t: ReturnType<typeof buildTopology>) =>
  t.nodes.map((n) => (n.data as DeviceNodeData).label).sort();
const ports = (t: ReturnType<typeof buildTopology>) =>
  t.edges.map((e) => {
    const d = e.data as LinkData;
    return `${d.sourcePortLabel}<->${d.targetPortLabel}`;
  });

describe('buildTopology', () => {
  /**
   * A discovered diagram arrives arranged, and nothing already drawn
   * moves. Stands — what it protects is a drawing somebody made, and a
   * device arriving for the first time was never placed by anyone.
   */
  it('arranges what it adds and never moves what is already there', () => {
    const src = {
      devices: [
        device('CORE', '10.0.0.1', [neighbor('A', 'Gi1/0/1', 'Gi0/1'), neighbor('B', 'Gi1/0/2', 'Gi0/1')], { hops: 0 }),
        device('A', '10.0.0.2', [], { hops: 1 }),
        device('B', '10.0.0.3', [], { hops: 1 }),
      ],
      notVisited: [],
    };
    // Something the operator placed by hand, well away from the origin.
    const placed = {
      id: 'mine',
      type: 'device',
      position: { x: 4000, y: 5000 },
      width: 176,
      height: 96,
      data: { label: 'HAND-PLACED', deviceType: 'router', tags: [] },
    };

    const t = buildTopology(src, 'p', { existingNodes: [placed as never] });
    // Untouched, to the pixel.
    expect(placed.position).toEqual({ x: 4000, y: 5000 });
    // The new devices are tiered by distance from the seed, not stacked.
    const y = (label: string) =>
      t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.position.y;
    expect(y('CORE')).toBeLessThan(y('A'));
    expect(y('A')).toBe(y('B'));
    // And they land clear of the drawing that was already there, rather than
    // on top of it.
    expect(Math.min(...t.nodes.map((n) => n.position.y))).toBeGreaterThan(5000);
  });

  /**
   * The boxes never overlapped; the labels did. A discovered node
   * carries three lines under a 176x96 glyph, so the gap that matters is the
   * one a label needs, not the one the box needs.
   */
  it.each([
    { nodeStyle: 'card', width: 176, height: 96, clear: 96 },
    { nodeStyle: 'glyph', width: 76, height: 76, clear: 30 },
  ] as const)('leaves room for the label, not just the glyph: $nodeStyle', ({ nodeStyle, width, height, clear }) => {
    const src = {
      devices: [
        device('CORE', '10.0.0.1', [
          neighbor('EXAMPLE-FSW-1', 'Gi1/0/1', 'port24'),
          neighbor('EXAMPLE-AP-1', 'Gi1/0/2', 'eth1'),
          neighbor('EXAMPLE-PC-1', 'Gi1/0/3', 'eth0'),
        ], { hops: 0 }),
        device('EXAMPLE-FSW-1', '10.0.0.2', [], { hops: 1 }),
        device('EXAMPLE-AP-1', '10.0.0.3', [], { hops: 1 }),
        device('EXAMPLE-PC-1', '10.0.0.4', [], { hops: 1 }),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p', { nodeStyle });
    const at = (label: string) =>
      t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.position;
    for (const n of t.nodes) expect([n.width, n.height]).toEqual([width, height]);

    // Each of the three has room for its own name: no name on another
    // name or on another device, and two in one row a symbol and its
    // clear space apart.
    const leaves = ['EXAMPLE-FSW-1', 'EXAMPLE-AP-1', 'EXAMPLE-PC-1'];
    const feet = footprintsOf(t.nodes, t.edges, nodeStyle);
    expect(anyOverlap(t.nodes.map((n) => ({ at: n.position, foot: feet.get(n.id)! })))).toBe(false);
    for (const a of leaves) {
      for (const b of leaves) {
        if (a !== b && at(a).y === at(b).y) expect(Math.abs(at(a).x - at(b).x)).toBeGreaterThanOrEqual(width + clear);
      }
    }
    // And the row below the seed clears the seed's own lines of label.
    const seed = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'CORE')!;
    expect(at('EXAMPLE-FSW-1').y).toBeGreaterThan(seed.position.y + height + feet.get(seed.id)!.labelH + 12);
  });

  it('stores every device it draws at the size the page draws one: a symbol, unless the page draws cards', () => {
    // One logged in to, one only a neighbour names, a switch inferred from a
    // crowd on a port, and the silent devices behind it.
    const crowd = ['02:5e:00:00:71:01', '02:5e:00:00:71:02', '02:5e:00:00:71:03'].map((mac) => attached(mac, 'Gi0/5', { portPopulation: 3 }));
    const src = { devices: [device('SW1', '192.0.2.7', [neighbor('SW2', 'Gi0/1', 'Gi0/24')], { attached: crowd })], notVisited: [] };
    const chosen = crowd.map((d) => ({ device: d, host: 'SW1' }));
    const built = (nodeStyle?: 'glyph' | 'card') => buildTopology(src, 'p', { attached: chosen, inferred: inferredSwitches(chosen), nodeStyle });
    const sizes = (t: ReturnType<typeof buildTopology>) => [...new Set(t.nodes.map((n) => `${n.width}x${n.height}`))];
    expect(built().nodes.length).toBe(6);
    expect(sizes(built())).toEqual(['76x76']);
    expect(sizes(built('glyph'))).toEqual(['76x76']);
    expect(sizes(built('card'))).toEqual(['176x96']);
    // Read again as a project is opened, nothing of it is changed.
    for (const style of ['glyph', 'card'] as const) {
      const nodes = built(style).nodes;
      const page = { id: 'p1', name: 'Page 1', nodes, edges: [], canvas: { nodeStyle: style } } as never;
      expect(pagesAsRead([page]).squared).toBe(0);
    }
  });

  it('a link read from a description or entered by hand is marked on the diagram', () => {
    const src = {
      devices: [
        device('SW1', '192.0.2.1', [
          neighbor('SW2', 'Gi1/0/24', 'Gi1/0/1', { discoveredBy: 'description' }),
          neighbor('SW3', 'Gi1/0/2', 'Gi1/0/2', { discoveredBy: 'manual' }),
          neighbor('SW4', 'Gi1/0/3', 'Gi1/0/3', { discoveredBy: 'lldp' }),
        ], { hops: 0 }),
        device('SW2', '192.0.2.2', [neighbor('SW1', 'Gi1/0/1', 'Gi1/0/24', { discoveredBy: 'description' })], { hops: 1 }),
        device('SW3', '192.0.2.3', [], { hops: 1 }),
        device('SW4', '192.0.2.4', [], { hops: 1 }),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p');
    const idOf = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.id;
    const linkTo = (label: string) => t.edges.find((e) => e.source === idOf(label) || e.target === idOf(label))!.data as LinkData;
    expect(t.edges.filter((e) => e.source === idOf('SW2') || e.target === idOf('SW2'))).toHaveLength(1);
    expect(linkTo('SW2').label).toBe('From description');
    expect(linkTo('SW2').notes).toMatch(/^Discovered: .*interface description/);
    expect(linkTo('SW3').label).toBe('Entered by hand');
    expect(linkTo('SW3').notes).toMatch(/entered by hand/);
    expect(linkTo('SW4').label).toBe('');
  });

  it('a single discovered device needs no arranging and gets none', () => {
    const t = buildTopology(
      { devices: [device('ONLY', '10.0.0.1', [], { hops: 0 })], notVisited: [] },
      'p',
    );
    expect(t.nodes).toHaveLength(1);
    expect(t.nodes[0]!.position).toEqual({ x: 80, y: 80 });
  });

  /**
   * A role is for layout, a class is what the device said it is. Where
   * both have an opinion the more specific one draws the glyph.
   */
  it('draws each class with its own glyph, and lets a role refine only what it can', () => {
    expect(glyphFor('access-point', 'wireless')).toBe('access-point');
    expect(glyphFor('wireless-controller', 'wireless')).toBe('wireless-controller');
    expect(glyphFor('firewall', 'firewall')).toBe('firewall');
    expect(glyphFor('printer', undefined)).toBe('printer');
    // A role genuinely refines these: a switch becomes a core, distribution or
    // access switch, and a box nothing identified becomes what its position
    // argues for.
    expect(glyphFor('switch', 'core')).toBe(ROLE_TYPE.core);
    expect(glyphFor('switch', 'access')).toBe(ROLE_TYPE.access);
    expect(glyphFor('unknown', 'distribution')).toBe(ROLE_TYPE.distribution);
    expect(glyphFor('router', 'edge')).toBe(ROLE_TYPE.edge);
    // With no role at all the class still decides.
    expect(glyphFor('switch', undefined)).toBe('core-switch');
    expect(glyphFor('unknown', undefined)).toBe('generic');
  });

  /**
   * Reported from a real crawl: an access point appeared twice — once
   * reached at the address its controller gave, and once as a switch's LLDP
   * neighbour at an address it had since moved off, where ARP now fails.
   *
   * It turns out the diagram was never wrong. `identity` folds on the short
   * name exactly so that CDP's `SW1.example.com`, LLDP's
   * `SW1` and a prompt's `sw1` are one device, and a reached sighting beats a
   * neighbour's report of the same name. What showed two of them was the
   * console example, which prints reached devices and each device's
   * neighbours as two separate lists — by design.
   *
   * This pins the behaviour so a future change to `identity` cannot quietly
   * bring the duplicate back.
   */
  it('folds an access point reached at one address and reported at another', () => {
    const src = {
      devices: [
        device('LAB-ACCESS-SW1', '192.0.2.11', [
          // The switch's neighbour table still advertises the old address.
          neighbor('LAB-AP-1', 'Gi0/8', 'lan1', {
            addresses: [{ ip: '192.0.2.114', interface: null, isManagement: false }],
          }),
        ]),
        // The controller reports the same access point where it actually is.
        device('LAB-AP-1', '192.0.2.23', [], { hops: 1, class: 'access-point' }),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p');
    expect(labels(t)).toEqual(['LAB-ACCESS-SW1', 'LAB-AP-1']);
    const ap = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'LAB-AP-1')!;
    // The reached sighting wins: the address drawn is the one that answered.
    expect((ap.data as DeviceNodeData).addresses?.[0]?.address).toBe('192.0.2.23');
    expect((ap.data as DeviceNodeData).deviceType).toBe('access-point');
    // And the cable the switch reported is still drawn to it.
    expect(t.edges).toHaveLength(1);
  });

  it('draws a tunnel as a dashed overlay edge on the logical view, once per pair', () => {
    const tunnel = (peer: string, remote: string) => ({ kind: 'ipsec', name: 'Tunnel10', local: null, remote, peer });
    const src = {
      devices: [
        device('HQ-R1', '198.51.100.1', [], { tunnels: [tunnel('BRANCH-R1', '203.0.113.1')] }),
        // The far end lists the same tunnel back: still one edge.
        device('BRANCH-R1', '203.0.113.1', [], { hops: 1, tunnels: [tunnel('HQ-R1', '198.51.100.1')] }),
        // A crawl's own VXLAN peer, found by the far VTEP's address.
        device('LEAF-1', '192.0.2.11', [], { hops: 1, overlay: { vtep: '192.0.2.11', segments: [], peers: [{ address: '192.0.2.12', vnis: [10010] }], learned: [] } }),
        device('LEAF-2', '192.0.2.12', [], { hops: 1 }),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p', { views: { physical: 'phys', logical: 'logi' } });
    const overlays = t.edges.filter((e) => (e.data as LinkData).overlay);
    expect(overlays.map((e) => (e.data as LinkData).label).sort()).toEqual(['IPsec Tunnel10', 'VXLAN VNI 10010']);
    for (const e of overlays) {
      const d = e.data as LinkData;
      // Dashed because it is a tunnel, whatever its health.
      expect(d.lineStyle).toBeUndefined();
      expect(strokeFor(d, 'healthy').dash).toBe('6 4');
      expect(d.layers).toEqual(['logi']);
    }
    // Drawn again onto the same diagram: nothing doubled.
    const again = buildTopology(src, 'p', { views: { physical: 'phys', logical: 'logi' }, existingNodes: t.nodes, existingEdges: t.edges });
    expect(again.edges.filter((e) => (e.data as LinkData).overlay)).toHaveLength(0);
  });

  it('says on a layer-3 hop drawn already that a default route goes by it, where the run found one', () => {
    const route = (prefix: string, hop: string) => ({ family: 4 as const, prefix, code: 'S', protocol: 'static', nextHops: [hop], interface: null, distance: 1, metric: 0 });
    const run = (...prefixes: string[]) => ({ devices: [device('BRANCH', '192.0.2.2', [], { routes: prefixes.map((p) => route(p, '192.0.2.1')) }), device('PROVIDER', '192.0.2.1', [], { hops: 1 })], notVisited: [] });
    const opts = { views: { physical: 'phys', logical: 'logi' } };
    const src = run('198.51.100.0/26', '198.51.100.64/26', '198.51.100.128/26', '0.0.0.0/0');
    const t = buildTopology(src, 'p', opts);
    const l3 = t.edges.find((e) => (e.data as LinkData).layer3)!;
    const again = (e: TopoEdge, now = src) => buildTopology(now, 'p', { ...opts, existingNodes: t.nodes, existingEdges: [e] }).linkUpdates;
    expect(l3.data).toMatchObject({ direction: 'forward', defaultRoute: true });
    expect(again(l3)).toEqual([]);
    // As an earlier version drew it, its note too short to name the route.
    const old = { ...l3, data: { ...l3.data, defaultRoute: undefined } } as TopoEdge;
    const [said] = again(old);
    expect(said!.edge.id).toBe(l3.id);
    expect(said!.edge.data).toMatchObject({ direction: 'forward', defaultRoute: true });
    // Drawn from the other end, by a route to some networks: the arrow turns.
    const turned = { ...old, source: old.target, target: old.source, data: { ...old.data, notes: 'Mine' } } as TopoEdge;
    expect(again(turned)[0]!.edge.data).toMatchObject({ direction: 'reverse', defaultRoute: true, notes: 'Mine' });
    // Nothing to say where the run found no default route, or each routes by the other.
    expect(again(old, run('198.51.100.0/26'))).toEqual([]);
    expect(again({ ...old, data: { ...old.data, direction: 'both' } } as TopoEdge)).toEqual([]);
    // And the review says what is new of the link.
    const page = { nodes: t.nodes, edges: [old] };
    const review = reconcile({ page, topo: buildTopology(src, 'p', { ...opts, existingNodes: t.nodes, existingEdges: [old] }), devices: src.devices, inScope: () => true });
    const change = review.find((c) => c.id === `change-link:${l3.id}`)!;
    expect(change.accept).toBe(true);
    expect(change.details).toEqual(['The default route of BRANCH goes by it: its other end is the way out, and stands above BRANCH when the page is arranged']);
  });

  it('draws cables on the physical view and layer-3 hops on the logical one', () => {
    const route = (prefix: string, hop: string) => ({ family: 4 as const, prefix, code: 'O', protocol: 'ospf', nextHops: [hop], interface: null, distance: 110, metric: 2 });
    const src = {
      devices: [
        device('CORE', '10.0.0.1', [neighbor('DIST', 'Gi1/0/1', 'Gi0/1')], { routes: [route('10.9.0.0/16', '10.0.0.2')] }),
        device('DIST', '10.0.0.2', [], { hops: 1, routes: [route('0.0.0.0/0', '10.0.0.1'), route('10.8.0.0/16', '10.0.0.1')] }),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p', { views: { physical: 'phys', logical: 'logi' } });
    const cable = t.edges.find((e) => !(e.data as LinkData).layer3)!;
    const l3 = t.edges.filter((e) => (e.data as LinkData).layer3);
    expect((cable.data as LinkData).layers).toEqual(['phys']);
    expect(l3).toHaveLength(1);
    const d = l3[0]!.data as LinkData;
    expect(d.layers).toEqual(['logi']);
    expect(d.direction).toBe('both');
    // Dotted because it is a logical hop, not a cable.
    expect(d.lineStyle).toBeUndefined();
    expect(strokeFor(d, 'healthy').dash).toBe('1.5 3');
    expect(d.notes).toMatch(/via this device/);

    // Found again, the hop is not drawn twice; with no Logical view, not at all.
    const again = buildTopology(src, 'p', { views: { physical: 'phys', logical: 'logi' }, existingNodes: t.nodes, existingEdges: t.edges });
    expect(again.edges.filter((e) => (e.data as LinkData).layer3)).toHaveLength(0);
    expect(buildTopology(src, 'p').edges.filter((e) => (e.data as LinkData).layer3)).toHaveLength(0);
  });

  it('draws a switch by the role the evidence gives it, and never overwrites a role someone wrote', () => {
    const hosts = [1, 2, 3, 4, 5].map((i) => ({ mac: `0000.5e00.53${i}0`, port: `Gi0/${i}`, address: null, vendor: null, hostname: null, class: null, portPopulation: 1 }));
    const t = buildTopology({ devices: [device('ACC-SW9', '10.0.0.9', [], { attached: hosts })], notVisited: [] }, 'p');
    const data = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'ACC-SW9')!.data as DeviceNodeData;
    expect(data.deviceType).toBe('access-switch');
    expect(data.role).toBe('Access');
    expect(data.roleEvidence).toMatch(/5 hosts plugged straight in/);

    const drawn = { ...t.nodes.find((n) => (n.data as DeviceNodeData).label === 'ACC-SW9')!, data: { ...data, role: 'Lab bench' } };
    const again = buildTopology({ devices: [device('ACC-SW9', '10.0.0.9', [], { attached: hosts })], notVisited: [] }, 'p', { existingNodes: [drawn as never] });
    expect(again.updated.find((u) => u.id === drawn.id)?.data.role).toBeUndefined();
  });

  it('draws a crowded port as the switch it must be, with the crowd behind it', () => {
    // Six addresses on one port, and nothing on that port answered LLDP or
    // CDP — the crawler already excluded every port that did. Hanging six
    // things off one socket says something untrue about the cabling.
    const behind = [1, 2, 3, 4, 5, 6].map((i) => ({
      mac: `0000.5e00.53${i}0`, port: 'Gi0/11', address: null, vendor: null,
      hostname: null, class: null, portPopulation: 6,
    }));
    const attached = behind.map((device) => ({ device, host: 'ACC-SW9' }));
    const inferred = [{ host: 'ACC-SW9', port: 'Gi0/11', macs: behind.map((b) => b.mac) }];
    const t = buildTopology(
      { devices: [device('ACC-SW9', '10.0.0.9', [], { attached: behind })], notVisited: [] },
      'p',
      { attached, inferred },
    );

    const box = t.nodes.find((n) => (n.data as DeviceNodeData).label?.startsWith('Unmanaged switch'));
    expect(box, 'an inferred switch should be drawn').toBeTruthy();
    const data = box!.data as DeviceNodeData;
    expect(data.tags).toContain('inferred');
    expect(data.discoveredVia).toBe('Inferred from the MAC table');
    // It says what is known and what is not.
    expect(data.notes).toMatch(/6 addresses/);
    expect(data.notes).toMatch(/What it is was not discovered/);

    // One cable up to the real port, and six down to the crowd.
    const up = t.edges.filter((e) => e.target === box!.id);
    expect(up).toHaveLength(1);
    expect((up[0]!.data as LinkData).sourcePortLabel).toBe('Gi0/11');
    expect(t.edges.filter((e) => e.source === box!.id)).toHaveLength(6);
    // And nothing hangs off the switch's own port any more.
    const onSwitch = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'ACC-SW9')!;
    expect(t.edges.filter((e) => e.source === onSwitch.id && e.target !== box!.id)).toHaveLength(0);
  });

  it('draws no inferred switch when the crowd was not placed', () => {
    // Deduced but filtered out: a node for an empty deduction is a claim
    // about a network nobody is looking at.
    const inferred = [{ host: 'ACC-SW9', port: 'Gi0/11', macs: ['0000.5e00.5310'] }];
    const t = buildTopology(
      { devices: [device('ACC-SW9', '10.0.0.9', [], { attached: [] })], notVisited: [] },
      'p',
      { attached: [], inferred },
    );
    expect(t.nodes.some((n) => (n.data as DeviceNodeData).label?.startsWith('Unmanaged switch'))).toBe(false);
  });

  it('puts what a crawl read about a device on its node, new or already drawn', () => {
    const read = device('CORE-SW', '10.0.0.1', [], {
      uptimeSeconds: 600,
      routes: [{ family: 4, prefix: '0.0.0.0/0', code: 'S*', protocol: 'static', nextHops: ['10.0.0.254'], interface: null, distance: 1, metric: 0 }],
    });
    const fresh = buildTopology({ devices: [read], notVisited: [] }, 'p', { collectedAt: 7 });
    const inv = (fresh.nodes[0]!.data as DeviceNodeData).inventory!;
    expect(inv.collectedAt).toBe(7);
    expect(inv.uptimeSeconds).toBe(600);
    expect(inv.routes[0]!.nextHops).toEqual(['10.0.0.254']);

    const again = buildTopology({ devices: [{ ...read, uptimeSeconds: 900 }], notVisited: [] }, 'p', {
      existingNodes: fresh.nodes,
      collectedAt: 8,
    });
    expect(again.nodes).toHaveLength(0);
    const patch = again.updated.find((u) => u.id === fresh.nodes[0]!.id)!.data;
    expect(patch.inventory).toMatchObject({ collectedAt: 8, uptimeSeconds: 900 });
  });

  it('links the devices it discovered, with the interface at each end', () => {
    // The whole point: discovery already knows who is plugged into what.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1')]),
          device('ACC-SW1', '10.0.0.2', [], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(labels(t)).toEqual(['ACC-SW1', 'CORE-SW']);
    expect(t.edges).toHaveLength(1);
    expect(ports(t)).toEqual(['Gi1/0/1<->Gi0/1']);
    // The name as reported survives on the link, not only its short form.
    expect((t.edges[0]!.data as LinkData).notes).toContain('Gi1/0/1');
  });

  it('collapses a cable reported from both ends into one link', () => {
    // Both switches report the same cable. Drawn twice it looks like a
    // redundant pair that does not exist.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1')]),
          device('ACC-SW1', '10.0.0.2', [neighbor('CORE-SW', 'Gi0/1', 'Gi1/0/1')], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(t.edges).toHaveLength(1);
  });

  it('keeps two cables between the same pair as two links', () => {
    // The opposite mistake: keying only on the pair would merge a real
    // dual-homed pair into a single line.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [
            neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1'),
            neighbor('ACC-SW1', 'Gi1/0/2', 'Gi0/2'),
          ]),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(t.edges).toHaveLength(2);
    expect(ports(t).sort()).toEqual(['Gi1/0/1<->Gi0/1', 'Gi1/0/2<->Gi0/2']);
  });

  it('folds the same device seen under different names into one node', () => {
    // CDP says SW1.example.com, LLDP says SW1, the prompt says sw1. Three
    // nodes with a third of the links each is not a diagram of anything.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('SW1.example.com', 'Gi1/0/1', 'Gi0/1')]),
          device('sw1', '10.0.0.2', [], { hops: 1 }),
        ],
        notVisited: [neighbor('SW1', null, null)],
      },
      'p',
    );
    expect(t.nodes).toHaveLength(2);
  });

  it('places devices that were only seen, never logged into', () => {
    // Phones, printers and endpoints are most of a real diagram and are never
    // logged into.
    const t = buildTopology(
      {
        devices: [
          device('ACC-SW1', '10.0.0.2', [
            neighbor('SEP001122334455', 'Gi1/0/5', 'Port 1', { class: 'phone' }),
            neighbor('HP-LaserJet', 'Gi1/0/6', 'eth0', { class: 'printer' }),
          ]),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(labels(t)).toEqual(['ACC-SW1', 'HP-LaserJet', 'SEP001122334455']);
    expect(t.edges).toHaveLength(2);
  });

  it('gives a phone and a camera their own glyphs', () => {
    // These mapped to 'endpoint-client' and 'camera-iot', which are not device
    // types; both fell through to the generic box.
    const t = buildTopology(
      {
        devices: [
          device('SW', '10.0.0.1', [
            neighbor('PHONE', 'Gi1/0/5', 'P1', { class: 'phone' }),
            neighbor('CAM', 'Gi1/0/6', 'eth0', { class: 'camera' }),
          ]),
        ],
        notVisited: [],
      },
      'p',
    );
    const types = t.nodes.map((n) => (n.data as DeviceNodeData).deviceType);
    expect(types).toContain('endpoint');
    expect(types).toContain('camera');
    expect(types).not.toContain('generic');
  });

  it('leaves out classes that were not asked for, and counts the links that lost an end', () => {
    const t = buildTopology(
      {
        devices: [
          device('SW', '10.0.0.1', [
            neighbor('PHONE', 'Gi1/0/5', 'P1', { class: 'phone' }),
            neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1'),
          ]),
        ],
        notVisited: [],
      },
      'p',
      { include: ['switch'] },
    );
    expect(labels(t)).toEqual(['ACC-SW1', 'SW']);
    expect(t.edges).toHaveLength(1);
    expect(t.danglingLinks).toBe(1);
  });

  it('lays devices out by distance from the seed, not in a grid', () => {
    const t = buildTopology(
      {
        devices: [
          device('CORE', '10.0.0.1', [neighbor('A', 'Gi1/0/1', 'Gi0/1')], { hops: 0 }),
          device('A', '10.0.0.2', [neighbor('B', 'Gi0/2', 'Gi0/1')], { hops: 1 }),
          device('B', '10.0.0.3', [], { hops: 2 }),
        ],
        notVisited: [],
      },
      'p',
    );
    const y = (label: string) =>
      t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.position.y;
    expect(y('CORE')).toBeLessThan(y('A'));
    expect(y('A')).toBeLessThan(y('B'));
  });

  it('never links a device to itself', () => {
    // A device that reports itself as its own neighbour, which happens on
    // stacks and with some LLDP implementations.
    const t = buildTopology(
      { devices: [device('SW', '10.0.0.1', [neighbor('SW', 'Gi1/0/1', 'Gi1/0/2')])], notVisited: [] },
      'p',
    );
    expect(t.edges).toHaveLength(0);
  });

  it('handles a crawl that reached nothing', () => {
    const t = buildTopology({ devices: [], notVisited: [] }, 'p');
    expect(t.nodes).toEqual([]);
    expect(t.edges).toEqual([]);
  });
});

describe('one device reported under two names', () => {
  it('folds an SNMP sysName and an LLDP name that share an address', () => {
    // A switch reached over SNMP reports its sysName, which is not always the
    // name it advertises over LLDP. Two names, one address, one device.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [
            neighbor('LAB-ACC-SW', 'Gi1/0/1', 'Port 1', {
              addresses: [{ ip: '10.0.0.2', interface: null, isManagement: true }],
            }),
          ]),
          // The same switch, reached over SNMP, calling itself something else.
          device('USW-Lite-8-PoE', '10.0.0.2', [], { hops: 1, reachedBy: 'snmp' }),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(t.nodes).toHaveLength(2);
    // The reached device wins, because it knows more about itself.
    expect(labels(t)).toEqual(['CORE-SW', 'USW-Lite-8-PoE']);
    // And the link follows the fold rather than dangling.
    expect(t.edges).toHaveLength(1);
    expect(t.danglingLinks).toBe(0);
  });

  it('keeps two devices that merely have no address apart', () => {
    // Folding on a missing address would collapse every unaddressed device
    // into one.
    const t = buildTopology(
      {
        devices: [
          device('SW', '10.0.0.1', [
            neighbor('PHONE-A', 'Gi1/0/5', 'P1', { class: 'phone', addresses: [] }),
            neighbor('PHONE-B', 'Gi1/0/6', 'P1', { class: 'phone', addresses: [] }),
          ]),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(t.nodes).toHaveLength(3);
  });
});

describe('a device whose only name is a MAC', () => {
  it('is drawn as its maker rather than as hex', () => {
    // A chassis id of 7456.3c00.0001 on a switch port tells an operator
    // nothing. "Ubiquiti device" tells them what they are looking at.
    const t = buildTopology(
      {
        devices: [
          device('SW', '10.0.0.1', [
            neighbor('7456.3c00.0001', 'Gi1/0/7', 'eth0', {
              shortName: '7456.3c00.0001',
              vendor: 'Ubiquiti',
              class: 'unknown',
            }),
          ]),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(labels(t)).toContain('Ubiquiti device');
  });

  it('still counts two devices from one maker as two devices', () => {
    // The label changes; the identity must not, or a network full of one
    // vendor's kit collapses into a single node.
    const t = buildTopology(
      {
        devices: [
          device('SW', '10.0.0.1', [
            neighbor('7456.3c00.0001', 'Gi1/0/7', 'eth0', {
              shortName: '7456.3c00.0001', vendor: 'Ubiquiti', class: 'unknown',
            }),
            neighbor('7456.3c00.ffff', 'Gi1/0/8', 'eth0', {
              shortName: '7456.3c00.ffff', vendor: 'Ubiquiti', class: 'unknown',
            }),
          ]),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(t.nodes).toHaveLength(3);
    expect(t.edges).toHaveLength(2);
  });

  it('leaves a real name alone', () => {
    const t = buildTopology(
      {
        devices: [device('SW', '10.0.0.1', [
          neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1', { vendor: 'Cisco Systems' }),
        ])],
        notVisited: [],
      },
      'p',
    );
    expect(labels(t)).toContain('ACC-SW1');
  });
});

describe('drawing what a switch has learned', () => {
  const attached = (over = {}) => ({
    device: {
      mac: 'aabbccddeeff',
      port: 'GigabitEthernet1/0/7',
      address: '10.0.0.50',
      vendor: 'Axis Communications',
      hostname: null,
      class: null,
      portPopulation: 1,
      ...over,
    },
    host: 'CORE-SW',
  });

  // The final pass sets every new node's row from its depth, and a
  // device hung off a port had none — so it was given the seed's row.
  it('lays devices seen on switch ports under their switch, never on the seed\'s row', () => {
    const hosts = Array.from({ length: 5 }, (_, i) => ({ device: attached({ mac: `0000.5e00.53${10 + i}`, address: `10.0.0.${20 + i}` }).device, host: 'ACC' }));
    const t = buildTopology(
      {
        devices: [
          device('CORE', '10.0.0.1', [neighbor('ACC', 'Gi1/0/1', 'Gi0/1')], { hops: 0 }),
          device('ACC', '10.0.0.2', [], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
      { attached: hosts },
    );
    const y = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.position.y;
    const seen = t.nodes.filter((n) => (n.data as DeviceNodeData).tags?.includes('attached'));
    expect(seen).toHaveLength(5);
    for (const n of seen) {
      expect(n.position.y, `${(n.data as DeviceNodeData).label} is below ACC`).toBeGreaterThan(y('ACC'));
      expect(n.position.y, `${(n.data as DeviceNodeData).label} is not on CORE's row`).not.toBe(y('CORE'));
    }
  });

  it('hangs a silent device off the port it was learned on', () => {
    const t = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [])], notVisited: [] },
      'p',
      { attached: [attached()] },
    );
    expect(labels(t)).toContain('Axis Communications device');
    expect(t.edges).toHaveLength(1);
    // The port is on the link, written the way a diagram writes it.
    expect((t.edges[0]!.data as { sourcePortLabel: string }).sourcePortLabel).toBe('Gi1/0/7');
  });

  it('draws nothing when nothing was asked for', () => {
    // A flat /24 can hold two hundred of these; they appear only on request.
    const t = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [])], notVisited: [] },
      'p',
    );
    expect(t.nodes).toHaveLength(1);
    expect(t.edges).toHaveLength(0);
  });

  it('prefers a name the device gave over the maker of its chip', () => {
    // "HPLJ-3rdfloor" can be found on a floor. "Axis Communications device"
    // cannot, and there may be forty of them.
    const t = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [])], notVisited: [] },
      'p',
      { attached: [attached({ hostname: 'HPLJ-3rdfloor' })] },
    );
    expect(labels(t)).toContain('HPLJ-3rdfloor');
    expect(labels(t)).not.toContain('Axis Communications device');
  });

  it('draws the glyph only when something could actually tell us', () => {
    const known = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [])], notVisited: [] },
      'p',
      { attached: [attached({ class: 'printer' })] },
    );
    const printer = known.nodes.find((n) => n.data.label !== 'CORE-SW');
    expect(printer?.data.deviceType).toBe('printer');

    // With no class, an OUI is not evidence of a role: a plain box is right.
    const guessed = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [])], notVisited: [] },
      'p',
      { attached: [attached()] },
    );
    const box = guessed.nodes.find((n) => n.data.label !== 'CORE-SW');
    expect(box?.data.deviceType).toBe('generic');
  });

  it('falls back to the MAC when the maker is unknown', () => {
    const t = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [])], notVisited: [] },
      'p',
      { attached: [attached({ vendor: null })] },
    );
    expect(labels(t)).toContain('aabbccddeeff');
  });

  it('skips one whose switch is not on the diagram', () => {
    // Filtered out, or never reached — either way there is nothing to hang it
    // from, and a floating node says less than no node.
    const t = buildTopology(
      { devices: [device('OTHER-SW', '10.0.0.9', [])], notVisited: [] },
      'p',
      { attached: [attached()] },
    );
    expect(t.nodes).toHaveLength(1);
    expect(t.edges).toHaveLength(0);
  });
});

describe('re-crawling a diagram that already exists', () => {
  const source = {
    devices: [
      device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1')]),
      device('ACC-SW1', '10.0.0.2', [], { hops: 1 }),
    ],
    notVisited: [],
  };

  it('keeps a device that is already drawn, and the position it was put in', () => {
    // Without this a second crawl draws the whole network again beside the
    // first, which makes discovery something you do once.
    const first = buildTopology(source, 'p');
    const arranged = first.nodes.map((n) => ({ ...n, position: { x: 999, y: 777 } }));

    const second = buildTopology(source, 'p', {
      existingNodes: arranged,
      existingEdges: first.edges,
    });

    expect(second.nodes).toHaveLength(0);
    expect(second.edges).toHaveLength(0);
    expect(second.updated).toHaveLength(2);
    // The ids are the ones already on the diagram, so nothing is replaced.
    expect(second.updated.map((u) => u.id).sort()).toEqual(arranged.map((n) => n.id).sort());
  });

  it('never unticks HA someone ticked by hand', () => {
    const first = buildTopology(source, 'p');
    const ticked = first.nodes.map((n) => ({ ...n, data: { ...n.data, ha: true } }) as typeof n);
    const second = buildTopology(source, 'p', { existingNodes: ticked, existingEdges: first.edges });
    expect(second.updated.length).toBeGreaterThan(0);
    for (const u of second.updated) expect('ha' in u.data).toBe(false);
  });

  it('routes a link across when the operator has put the devices side by side', () => {
    // Build-time routing earns its keep on a re-crawl: the first draw is
    // tiered, but by the second the diagram has been arranged by hand, and a
    // link that still dives under two devices standing in a row is wrong.
    const first = buildTopology(source, 'p');
    const sideBySide = first.nodes.map((n, i) => ({
      ...n,
      position: { x: i * 600, y: 200 },
    }));
    // The same crawl again, but with no existing edges, so the link between
    // the two arranged devices is drawn afresh against their real positions.
    const second = buildTopology(source, 'p', {
      existingNodes: sideBySide,
      existingEdges: [],
    });

    expect(second.edges).toHaveLength(1);
    expect(second.edges[0]!.sourceHandle).toBe('r');
    expect(second.edges[0]!.targetHandle).toBe('l');
  });

  it('still routes down when the diagram is drawn in tiers', () => {
    // The common case, and the one the previous check must not have broken.
    const first = buildTopology(source, 'p');
    const tiered = first.nodes.map((n, i) => ({ ...n, position: { x: 0, y: i * 400 } }));
    const second = buildTopology(source, 'p', { existingNodes: tiered, existingEdges: [] });
    expect(second.edges[0]!.sourceHandle).toBe('b');
    expect(second.edges[0]!.targetHandle).toBe('t');
  });

  it('adds only what is new', () => {
    const first = buildTopology(source, 'p');
    const grown = {
      devices: [
        device('CORE-SW', '10.0.0.1', [
          neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1'),
          neighbor('ACC-SW2', 'Gi1/0/2', 'Gi0/1'),
        ]),
        device('ACC-SW1', '10.0.0.2', [], { hops: 1 }),
        device('ACC-SW2', '10.0.0.3', [], { hops: 1 }),
      ],
      notVisited: [],
    };

    const second = buildTopology(grown, 'p', {
      existingNodes: first.nodes,
      existingEdges: first.edges,
    });

    expect(labels(second)).toEqual(['ACC-SW2']);
    expect(second.edges).toHaveLength(1);
  });

  it('does not redraw a cable it already drew', () => {
    const first = buildTopology(source, 'p');
    const second = buildTopology(source, 'p', {
      existingNodes: first.nodes,
      existingEdges: first.edges,
    });
    expect(second.edges).toHaveLength(0);
  });

  it('never writes over the label', () => {
    // The crawl writes what it can newly establish. A name somebody corrected
    // by hand is not that.
    const first = buildTopology(source, 'p');
    const second = buildTopology(source, 'p', {
      existingNodes: first.nodes,
      existingEdges: first.edges,
    });
    expect(second.updated.length).toBeGreaterThan(0);
    for (const u of second.updated) expect(u.data.label).toBeUndefined();
  });
});

describe('shortInterface', () => {
  it('writes interfaces the way a diagram does', () => {
    expect(shortInterface('GigabitEthernet0/1')).toBe('Gi0/1');
    expect(shortInterface('TenGigabitEthernet1/0/48')).toBe('Te1/0/48');
    expect(shortInterface('FastEthernet0/24')).toBe('Fa0/24');
    expect(shortInterface('Port-channel10')).toBe('Po10');
    expect(shortInterface('Vlan100')).toBe('Vl100');
  });

  it('writes Nexus ports the way NX-OS does', () => {
    // Every Nexus port is an "Ethernet" whatever its speed, and the switch
    // itself calls them Eth1/1.
    expect(shortInterface('Ethernet1/1')).toBe('Eth1/1');
    expect(shortInterface('Ethernet1/49')).toBe('Eth1/49');
    expect(shortInterface('port-channel10')).toBe('Po10');
    expect(shortInterface('mgmt0')).toBe('mgmt0');
  });

  it('does not shorten TenGigabitEthernet to Etn', () => {
    // The Ethernet rule matches inside the longer name if tried first.
    expect(shortInterface('TenGigabitEthernet1/1')).toBe('Te1/1');
  });

  it('leaves alone what it does not recognise', () => {
    // Non-Cisco ports, and forms that are already short.
    expect(shortInterface('Gi0/1')).toBe('Gi0/1');
    expect(shortInterface('Port 4')).toBe('Port 4');
    expect(shortInterface('eth1')).toBe('eth1');
    expect(shortInterface('7456.3c00.0001')).toBe('7456.3c00.0001');
  });
});

describe('identity', () => {
  it('ignores the domain and the case', () => {
    expect(identity('SW1.example.com', '')).toBe(identity('sw1', ''));
  });

  it('does not cut a MAC at its first dot', () => {
    // Stripping a domain suffix mangles a Cisco-style MAC: 7456.3c00.0001
    // becomes 7456, which every device from that vendor shares.
    expect(identity('7456.3c00.0001', '')).not.toBe(identity('7456.3c00.ffff', ''));
    expect(identity('7456.3c00.0001', '')).toBe(identity('7456.3C00.0001', ''));
  });

  it('falls back to the address when there is no usable name', () => {
    expect(identity('', '10.0.0.9')).toBe('a:10.0.0.9');
    expect(identity('unknown', '10.0.0.9')).toBe('a:10.0.0.9');
  });
});

describe('CLASS_GLYPH', () => {
  it('maps every class to a real device type', () => {
    const classes: DeviceClassName[] = [
      'router', 'switch', 'firewall', 'wireless-controller', 'access-point',
      'phone', 'camera', 'printer', 'server', 'endpoint', 'unknown',
    ];
    for (const c of classes) expect(CLASS_GLYPH[c]).toBeTruthy();
  });
});

describe('port-channels fold into one link', () => {
  const po1 = { name: 'Po1', protocol: 'LACP', members: ['Gi1/0/11', 'Gi1/0/12'] };
  const at = (ip: string) => ({ addresses: [{ ip, interface: null, isManagement: true }] });
  const pair = (a: Partial<CrawledDevice>, b: Partial<CrawledDevice>) => [
    device('9300-LAB', '192.168.77.20', [
      neighbor('Cisco-Rack1-3850', 'GigabitEthernet1/0/11', 'GigabitEthernet1/0/11', at('192.168.77.111')),
      neighbor('Cisco-Rack1-3850', 'GigabitEthernet1/0/12', 'GigabitEthernet1/0/12', at('192.168.77.111')),
    ], a),
    device('Cisco-Rack1-3850', '192.168.77.111', [
      neighbor('9300-LAB', 'GigabitEthernet1/0/11', 'GigabitEthernet1/0/11', at('192.168.77.20')),
      neighbor('9300-LAB', 'GigabitEthernet1/0/12', 'GigabitEthernet1/0/12', at('192.168.77.20')),
    ], b),
  ];

  it('two bundled cables draw as one Po link, members in the notes', () => {
    // The lab, verbatim: Po1 over Gi1/0/11 + Gi1/0/12 on both switches.
    const built = buildTopology(
      { devices: pair({ portChannels: [po1] }, { portChannels: [po1] }), notVisited: [] },
      'p1',
    );
    expect(built.edges).toHaveLength(1);
    const d = built.edges[0]!.data!;
    expect(d.sourcePortLabel).toBe('Po1');
    expect(d.targetPortLabel).toBe('Po1');
    expect(d.notes).toContain('Gi1/0/11');
    expect(d.notes).toContain('Gi1/0/12');
    expect(d.notes).toContain('2 bundled ports');
  });

  it('one side reporting the bundle is enough — the other was not crawled', () => {
    const built = buildTopology(
      { devices: pair({ portChannels: [po1] }, {}), notVisited: [] },
      'p1',
    );
    expect(built.edges).toHaveLength(1);
    const edge = built.edges[0]!;
    const near = built.nodes.find((n) => (n.data as DeviceNodeData).label === '9300-LAB')!.id;
    const [mine, other] = edge.source === near ? (['source', 'target'] as const) : (['target', 'source'] as const);
    expect(edge.data![`${mine}PortLabel`]).toBe('Po1');
    // The other switch numbers its own port-channels, and nothing said how:
    // it is not given this one's name. Its ports are known and kept.
    expect(edge.data![`${other}PortLabel`]).toBe('');
    expect((edge.data as LinkData).bundle).toEqual({ source: ['Gi1/0/11', 'Gi1/0/12'], target: ['Gi1/0/11', 'Gi1/0/12'] });
    expect(edge.data!.notes).toMatch(/2 bundled ports: Gi1\/0\/11, Gi1\/0\/12$/);
  });

  it('unbundled parallel cables still draw as two links', () => {
    // the line: never infer a bundle. No etherchannel data, no folding.
    const built = buildTopology({ devices: pair({}, {}), notVisited: [] }, 'p1');
    expect(built.edges).toHaveLength(2);
  });

});

/**
 * Joining a sweep to a crawl.
 *
 * Reported as "the cdp/lldp crowler and the sweep don't really build the
 * diagram like they are disconnected". A sweep places hosts it knows by name
 * and address; a crawl learns which switch port each MAC sits on. Keyed on a
 * single canonical string the two never met, so the crawl drew a second box
 * and left the swept one floating.
 */
describe('one device is one identity', () => {
  it('does not give every address-labelled host the same identity', () => {
    // `identity` strips a domain by cutting at the first dot, and an address
    // has dots — so a whole subnet of swept hosts collapsed into `n:192`.
    const a = identity('192.168.77.7', '192.168.77.7');
    const b = identity('192.168.77.129', '192.168.77.129');
    expect(a).not.toBe(b);
    // And an address is not a name, so it keys on the address.
    expect(a).toBe('a:192.168.77.7');
  });

  it('still strips a domain from a real hostname', () => {
    expect(identity('SW1.example.com', '10.0.0.1')).toBe('n:sw1');
    // A generic first label is still that host's name, not every host's.
    expect(identity('host.docker.internal', '10.0.0.9')).toBe('n:host');
  });

  it('recognises a crawled device as the host the sweep already drew', () => {
    // The report this comes from: `host.docker.internal (192.168.77.129)`
    // listed as gone and `LABDESKTOP01 (192.168.77.129)` as new. One machine,
    // one address, two boxes. The names genuinely differ — the address is the
    // only thing the two sightings share, so it has to be enough.
    const swept = sweptNode('h', 'host.docker.internal', '192.168.77.129');
    const t = buildTopology(
      { devices: [device('LABDESKTOP01', '192.168.77.129', [])], notVisited: [] },
      'p',
      { existingNodes: [swept] as never },
    );
    expect(labels(t)).toEqual([]);
    expect(t.updated.map((u) => u.id)).toEqual(['h']);
  });

  it('recognises a crawled switch as the address the sweep drew', () => {
    // A sweep that found no name labels the node with the address itself.
    const swept = sweptNode('sw', '192.168.77.7', '192.168.77.7');
    const t = buildTopology(
      { devices: [device('LAB-CORE-SW1', '192.168.77.7', [])], notVisited: [] },
      'p',
      { existingNodes: [swept] as never },
    );
    expect(labels(t)).toEqual([]);
    expect(t.updated.map((u) => u.id)).toEqual(['sw']);
  });

  it('anchors attached devices to a switch that was already on the diagram', () => {
    // The moment a crawled switch could be an existing node, the anchor
    // lookup — which only searched the nodes this run created — found
    // nothing, and every port on that switch went unlinked.
    const swept = sweptNode('sw', '192.168.77.7', '192.168.77.7');
    const a = attached('aabb.ccdd.eeff', 'Gi1/0/9', { hostname: 'NEW-BOX' });
    const t = buildTopology(
      { devices: [device('LAB-CORE-SW1', '192.168.77.7', [], { attached: [a] })], notVisited: [] },
      'p',
      { attached: [{ device: a, host: 'LAB-CORE-SW1' }], existingNodes: [swept] as never },
    );
    expect(labels(t)).toEqual(['NEW-BOX']);
    const cable = t.edges.find((e) => e.source === 'sw' || e.target === 'sw');
    expect(cable, `nothing anchored to the existing switch: ${JSON.stringify(t.edges)}`).toBeTruthy();
    expect((cable!.data as Partial<LinkData>).sourcePortLabel).toBe('Gi1/0/9');
  });

  it('keeps two genuinely different devices apart', () => {
    // The join must not over-merge: different address, different name.
    const swept = sweptNode('a', '192.168.77.7', '192.168.77.7');
    const t = buildTopology(
      { devices: [device('OTHER-SW', '192.168.77.8', [])], notVisited: [] },
      'p',
      { existingNodes: [swept] as never },
    );
    expect(labels(t)).toEqual(['OTHER-SW']);
  });
});

describe('a stack is visible on the device', () => {
  const member = (id: string, role: string, serial: string | null) => ({
    id, role, state: null, model: null, serial, mac: null, priority: null,
  });
  const stackOf = (kind: string, members: ReturnType<typeof member>[], unverified = true) => ({
    kind, members, peer: null, interSwitchLink: null, peerReachable: null, unverified,
  });

  it('puts every member and its serial on the device', () => {
    // A stack is one device on a diagram and four boxes an RMA is raised
    // against, so each member has to keep its own number.
    const got = stackFields(
      stackOf('stack-wise', [
        member('1', 'active', 'FOC0000TEST'),
        member('2', 'standby', 'FOC0000TES2'),
      ]) as never,
    );
    expect(got.stackKind).toBe('StackWise');
    expect(got.stackMembers).toBe('1 active FOC0000TEST\n2 standby FOC0000TES2');
    expect(got.stackUnverified).toBe(true);
  });

  it('names each technology the way its vendor does', () => {
    const kind = (k: string) => stackFields(stackOf(k, [member('1', 'a', null)]) as never).stackKind;
    expect(kind('vsx')).toBe('VSX');
    expect(kind('vsf')).toBe('VSF');
    expect(kind('stack-wise-virtual')).toBe('StackWise Virtual');
    expect(kind('virtual-chassis')).toBe('Virtual Chassis');
    expect(kind('forti-link-stack')).toBe('FortiLink stack');
  });

  it('still lists members whose serial it could not read', () => {
    // "Two chassis and I could not read their serials" is a different and
    // more useful statement than nothing at all.
    const got = stackFields(
      stackOf('vsx', [member('local', 'primary', null), member('peer', 'secondary', null)]) as never,
    );
    expect(got.stackMembers).toBe('local primary\npeer secondary');
  });

  it('says nothing at all for a device that is one box', () => {
    // Which is most of them, and an empty badge on every switch would be
    // worse than no badge.
    expect(stackFields(null)).toEqual({});
    expect(stackFields(undefined)).toEqual({});
    expect(stackFields(stackOf('stack-wise', []) as never)).toEqual({});
  });

  it('carries the unverified flag through, because the parsers are guesses', () => {
    // Every stacking parser was written from vendor documentation and
    // has met no hardware. The interface must be able to say so.
    const unverified = stackFields(stackOf('vsf', [member('1', 'conductor', null)], true) as never);
    const proven = stackFields(stackOf('vsf', [member('1', 'conductor', null)], false) as never);
    expect(unverified.stackUnverified).toBe(true);
    expect(proven.stackUnverified).toBe(false);
  });

  it('reaches the device through a crawl', () => {
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [], {
            stack: stackOf('stack-wise', [
              member('1', 'active', 'FOC1'),
              member('2', 'member', 'FOC2'),
            ]),
          } as never),
        ],
        notVisited: [],
      },
      'p',
    );
    const d = t.nodes[0]!.data as DeviceNodeData;
    expect(d.stackKind).toBe('StackWise');
    expect(d.stackMembers).toContain('FOC2');
    expect(d.stackUnverified).toBe(true);
  });
});

describe('a chassis pair draws as two chassis', () => {
  const svl = {
    kind: 'stack-wise-virtual',
    members: [{ id: '1', role: null, state: null, model: null, serial: 'FOC1', mac: null, priority: null },
              { id: '2', role: null, state: null, model: null, serial: 'FOC2', mac: null, priority: null }],
    peer: null,
    interSwitchLink: 'HundredGigE1/0/25',
    peerReachable: null,
    unverified: true,
  };

  it('splits one crawled device into two switches joined by the SVL', () => {
    const t = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [], { stack: svl } as never)], notVisited: [] },
      'p',
    );
    // One management plane, two chassis.
    expect(labels(t)).toEqual(['CORE-SW (1)', 'CORE-SW (2)']);
    const isl = t.edges.find((e) => (e.data as Partial<LinkData>).label === 'HundredGigE1/0/25');
    expect(isl, `no ISL drawn: ${JSON.stringify(t.edges)}`).toBeTruthy();
  });

  it('gives the second chassis no address of its own', () => {
    // The pair answers on one address. Two probes on one box would call a
    // dead chassis healthy.
    const t = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [], { stack: svl } as never)], notVisited: [] },
      'p',
    );
    const second = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'CORE-SW (2)');
    expect((second!.data as DeviceNodeData).addresses).toEqual([]);
    expect((second!.data as DeviceNodeData).serial).toBe('FOC2');
  });

  it('lands a downstream link on the chassis whose port it is really on', () => {
    // Cisco numbers a port by its member, which is the only non-guesswork
    // way to say which half a cable is plugged into.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Te2/0/1', 'Gi0/1')], {
            stack: svl,
          } as never),
          device('ACC-SW1', '10.0.0.2', [], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
    );
    const second = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'CORE-SW (2)')!;
    const downstream = t.edges.find(
      (e) => (e.data as Partial<LinkData>).sourcePortLabel === 'Te2/0/1',
    );
    expect(downstream, 'the neighbour link was not drawn').toBeTruthy();
    expect(
      downstream!.source === second.id || downstream!.target === second.id,
      'the link landed on the wrong chassis',
    ).toBe(true);
  });

  it('reads the member number out of an interface name', () => {
    expect(chassisOfPort('HundredGigE1/0/25')).toBe('1');
    expect(chassisOfPort('TenGigabitEthernet2/0/1')).toBe('2');
    expect(chassisOfPort('Gi1/0/11')).toBe('1');
    // No member number in these, so nothing may be inferred.
    expect(chassisOfPort('Port 4')).toBeNull();
    expect(chassisOfPort('lag1')).toBeNull();
    expect(chassisOfPort(null)).toBeNull();
  });

  it('does not split a VSX pair, which is already two devices', () => {
    // Each half of a VSX pair is its own SSH target, so a crawl reached them
    // separately. Splitting would invent two more switches.
    const vsx = { ...svl, kind: 'vsx', interSwitchLink: 'lag256' };
    const t = buildTopology(
      { devices: [device('AGG-1', '10.0.0.1', [], { stack: vsx } as never)], notVisited: [] },
      'p',
    );
    expect(labels(t)).toEqual(['AGG-1']);
  });

  it('does not split a plain stack, which really is one switch', () => {
    const stack = { ...svl, kind: 'stack-wise' };
    const t = buildTopology(
      { devices: [device('ACC-SW', '10.0.0.1', [], { stack } as never)], notVisited: [] },
      'p',
    );
    expect(labels(t)).toEqual(['ACC-SW']);
  });

  it('draws each half of a split pair as one box, and a plain stack as stacked', () => {
    const t = buildTopology(
      { devices: [device('CORE-SW', '10.0.0.1', [], { stack: svl } as never)], notVisited: [] },
      'p',
    );
    expect(t.nodes).toHaveLength(2);
    for (const n of t.nodes) expect(drawsStacked(n.data as DeviceNodeData)).toBe(false);
    // Each half still lists the pair's members.
    for (const n of t.nodes) expect((n.data as DeviceNodeData).stackMembers).toBeTruthy();

    const plain = buildTopology(
      { devices: [device('ACC-SW', '10.0.0.1', [], { stack: { ...svl, kind: 'stack-wise' } } as never)], notVisited: [] },
      'p',
    );
    expect(drawsStacked(plain.nodes[0]!.data as DeviceNodeData)).toBe(true);
  });

  it('draws each box of an HA cluster as one of a pair, naming the other, and leaves the hand-ticked HA alone', () => {
    const ha = (peer: string) => ({ ha: { kind: 'ha_cluster', name: 'HA A-P', peers: [peer] } }) as never;
    const t = buildTopology(
      { devices: [device('FW-A', '10.0.0.1', [], ha('FW-B')), device('FW-B', '10.0.0.2', [], ha('FW-A'))], notVisited: [] },
      'p',
    );
    expect(t.nodes).toHaveLength(2);
    for (const n of t.nodes) {
      const d = n.data as DeviceNodeData;
      expect(drawsStacked(d)).toBe(true);
      expect(d.haPair).toEqual({ kind: 'ha_cluster', name: 'HA A-P', peers: [d.label === 'FW-A' ? 'FW-B' : 'FW-A'] });
      expect(d.ha).toBeUndefined();
    }
    const alone = buildTopology({ devices: [device('FW-C', '10.0.0.3', [])], notVisited: [] }, 'p');
    expect((alone.nodes[0]!.data as DeviceNodeData).haPair).toBeUndefined();
    expect(drawsStacked(alone.nodes[0]!.data as DeviceNodeData)).toBe(false);
  });
});

describe('direction comes from the default route', () => {
  it('points a link the way the device says it forwards', () => {
    // ACC-SW1 sends unknown traffic to 10.0.0.1, which is CORE-SW. So the
    // arrow leaves the access switch towards the core, which is what an
    // operator draws by hand.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1')]),
          device('ACC-SW1', '10.0.0.2', [], { hops: 1, defaultNextHop: '10.0.0.1' } as never),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(t.edges).toHaveLength(1);
    const d = t.edges[0]!.data as Partial<LinkData>;
    // The link is drawn CORE-SW -> ACC-SW1, so traffic flowing the other way
    // is 'reverse'.
    expect(d.direction).toBe('reverse');
  });

  it('leaves a link undirected when nothing said which way is out', () => {
    // A guessed arrow is worse than none: it reads as fact.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1')]),
          device('ACC-SW1', '10.0.0.2', [], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
    );
    expect((t.edges[0]!.data as Partial<LinkData>).direction).toBeUndefined();
  });

  it('ignores a next hop that is not a device on the diagram', () => {
    // A next hop nothing in the result stands for: a private gateway that
    // was not followed, or a result kept from before a crawl named the way
    // out. No device answers to the address, so no link can point at it.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1')], {
            defaultNextHop: '203.0.113.1',
          } as never),
          device('ACC-SW1', '10.0.0.2', [], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
    );
    expect((t.edges[0]!.data as Partial<LinkData>).direction).toBeUndefined();
  });

  it('points at a neighbour that was heard and not logged in to, where the default route names its address', () => {
    const t = buildTopology(
      {
        devices: [
          device('ACC-SW1', '192.0.2.2', [neighbor('EDGE-RTR', 'Gi0/24', 'Gi0/0', { class: 'router', addresses: [{ ip: '192.0.2.1', interface: null, isManagement: true }] })], {
            defaultNextHop: '192.0.2.1',
          }),
        ],
        notVisited: [],
      },
      'p',
    );
    expect(t.edges).toHaveLength(1);
    const e = t.edges[0]!;
    const label = (id: string) => (t.nodes.find((n) => n.id === id)!.data as DeviceNodeData).label;
    expect([label(e.source), label(e.target), (e.data as Partial<LinkData>).direction]).toEqual(['ACC-SW1', 'EDGE-RTR', 'forward']);
  });
});

describe('a default route with two next hops', () => {
  const hops = [{ address: '192.0.2.1', interface: 'Gi0/23' }, { address: '192.0.2.5', interface: 'Gi0/24' }];
  const edge = (other: string) => neighbor(other, other === 'EDGE-A' ? 'Gi0/23' : 'Gi0/24', 'Gi0/0', { class: 'router', addresses: [{ ip: other === 'EDGE-A' ? '192.0.2.1' : '192.0.2.5', interface: null, isManagement: true }] });

  it('points each link the way the device forwards, the second way out as well as the first', () => {
    const t = buildTopology(
      { devices: [device('CORE-SW', '192.0.2.2', [edge('EDGE-A'), edge('EDGE-B')], { defaultNextHop: '192.0.2.1', defaultNextHops: hops })], notVisited: [] },
      'p',
    );
    const label = (id: string) => (t.nodes.find((n) => n.id === id)!.data as DeviceNodeData).label;
    expect(t.edges.map((e) => [label(e.source), label(e.target), (e.data as Partial<LinkData>).direction]).sort()).toEqual([
      ['CORE-SW', 'EDGE-A', 'forward'],
      ['CORE-SW', 'EDGE-B', 'forward'],
    ]);
  });

  it('calls a silent host at either next hop the gateway', () => {
    const seen = [
      { device: attached('02:5e:00:00:70:01', 'Gi0/23', { address: '192.0.2.1' }), host: 'CORE-SW' },
      { device: attached('02:5e:00:00:70:02', 'Gi0/24', { address: '192.0.2.5' }), host: 'CORE-SW' },
    ];
    const t = buildTopology({ devices: [device('CORE-SW', '192.0.2.2', [], { defaultNextHop: '192.0.2.1', defaultNextHops: hops })], notVisited: [] }, 'p', { attached: seen });
    expect(labels(t)).toEqual(['CORE-SW', 'Gateway on Gi0/23', 'Gateway on Gi0/24']);
  });
});

describe('a device a run read in part', () => {
  const cut = { reason: 'time-limit' as const, notRead: ['routes', 'MAC table'] };
  const port = (p: string) => ({ port: p, description: '', status: 'connected', vlan: '1', duplex: '', speed: '', media: '' });

  it('is drawn with what cut it short and what was not read', () => {
    const t = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { incomplete: cut }), device('SW2', '192.0.2.8', [])], notVisited: [] }, 'p');
    const data = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.data as DeviceNodeData;
    expect(data('SW1').readInPart).toEqual(cut);
    expect(data('SW2').readInPart).toBeUndefined();
    expect(t.readInPart).toEqual([t.nodes.find((n) => (n.data as DeviceNodeData).label === 'SW1')!.id]);
  });

  it('does not put a cut reading over a fuller one an earlier run made, and takes one that lost nothing', () => {
    const first = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { ports: [port('Gi0/1')], vlans: [{ id: 10, name: 'users' }] as never })], notVisited: [] }, 'p', { collectedAt: 1 });
    // Cut before the VLANs: the earlier reading stays whole.
    const less = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { ports: [port('Gi0/1'), port('Gi0/2')], incomplete: cut })], notVisited: [] }, 'p', { existingNodes: first.nodes, collectedAt: 2 });
    // The earlier tables stay as they were, with their own time; the run's
    // time is kept beside them.
    expect(less.updated[0]!.data.inventory).toEqual({ ...(first.nodes[0]!.data as DeviceNodeData).inventory, readAt: 2 });
    expect(less.updated[0]!.data.readInPart).toEqual({ ...cut, keptEarlier: true });
    // Cut after everything the earlier run had: this reading is the newer one.
    const same = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { ports: [port('Gi0/1'), port('Gi0/2')], vlans: [{ id: 10, name: 'users' }] as never, incomplete: cut })], notVisited: [] }, 'p', { existingNodes: first.nodes });
    expect(same.updated[0]!.data.inventory?.ports).toHaveLength(2);
    expect(same.updated[0]!.data.readInPart).toEqual(cut);
  });

  it('takes the tables a whole reading brought and keeps the ones it came back without, each under its own time', () => {
    const vlans = [{ id: 10, name: 'users' }] as never;
    const route = (prefix: string, hop: string) => ({ family: 4 as const, prefix, code: 'S', protocol: 'static', nextHops: [hop], interface: null, distance: 1, metric: 0 });
    const first = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { ports: [port('Gi0/1')], vlans })], notVisited: [] }, 'p', { collectedAt: 1 });
    const had = (first.nodes[0]!.data as DeviceNodeData).inventory!;
    // A reading that was not cut short and holds only routes: an engine
    // whose view of a device carries no ports is no word that it has none.
    const routesOnly = { devices: [device('SW1', '192.0.2.7', [], { routes: [route('198.51.100.0/24', '192.0.2.254')] })], notVisited: [] };
    const second = buildTopology(routesOnly, 'p', { existingNodes: first.nodes, collectedAt: 2 });
    const merged = second.updated[0]!.data.inventory!;
    expect(merged.collectedAt).toBe(2);
    expect(merged.routes.map((r) => r.prefix)).toEqual(['198.51.100.0/24']);
    expect(merged.ports).toEqual(had.ports);
    expect(merged.vlans).toEqual(had.vlans);
    expect(merged.tableAt).toEqual({ ports: 1, vlans: 1 });
    expect(second.updated[0]!.data.readInPart).toBeUndefined();
    // Held, the same reading compared again is the reading the device holds.
    const held = first.nodes.map((n) => ({ ...n, data: { ...(n.data as DeviceNodeData), ...second.updated[0]!.data } })) as typeof first.nodes;
    const again = buildTopology(routesOnly, 'p', { existingNodes: held, collectedAt: 2 });
    expect(JSON.stringify(again.updated[0]?.data.inventory ?? merged)).toBe(JSON.stringify(merged));
    // A later reading that brings the ports replaces them; the VLANs it
    // came back without keep the time they were read, not the routes'.
    const third = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { ports: [port('Gi0/1'), port('Gi0/2')] })], notVisited: [] }, 'p', { existingNodes: held, collectedAt: 3 });
    const last = third.updated[0]!.data.inventory!;
    expect(last.ports).toHaveLength(2);
    expect(last.collectedAt).toBe(3);
    expect(last.tableAt).toEqual({ vlans: 1, routes: 2 });
    // One that brings every table the device holds carries no time but its own.
    const whole = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { ports: [port('Gi0/1')], vlans, routes: [route('198.51.100.0/24', '192.0.2.254')] })], notVisited: [] }, 'p', { existingNodes: held, collectedAt: 4 });
    expect(whole.updated[0]!.data.inventory?.tableAt).toBeUndefined();
  });

  describe('and the addresses it answers for and does not own', () => {
    const nat = { address: '203.0.113.12', kind: 'nat', name: 'WEB', own: true };
    const pool = { address: '203.0.113.20', to: '203.0.113.29', kind: 'nat', own: true };
    const group = { address: '192.0.2.1', kind: 'hsrp', group: '10', interface: 'Vlan10', own: true };
    const heard = { address: '192.0.2.129', kind: 'vrrp', group: '7', own: false };
    const routes = [{ family: 4 as const, prefix: '192.0.2.0/25', code: 'C', protocol: 'connected', nextHops: [], interface: 'Vlan10', distance: 0, metric: 0 }];
    type Said = Partial<CrawledDevice>;
    const all = ['arp', 'fhrp', 'nat_rule', 'tunnel'];
    const whole: Said = { routes, virtualAddresses: [group, nat, pool, heard], virtualTablesRead: all };
    /** What the first device holds after each run in turn. */
    const after = (...runs: (Said | Said[])[]) => {
      let nodes: ReturnType<typeof buildTopology>['nodes'] | undefined;
      runs.forEach((run, i) => {
        const devices = [run].flat().map((over, n) => device(`SW${n + 1}`, `192.0.2.${n + 7}`, [], over));
        const built = buildTopology({ devices, notVisited: [] }, 'p', { ...(nodes ? { existingNodes: nodes } : {}), collectedAt: i + 1 });
        nodes = nodes
          ? nodes.map((n) => ({ ...n, data: { ...(n.data as DeviceNodeData), ...built.updated.find((u) => u.id === n.id)?.data } })) as typeof built.nodes
          : built.nodes;
      });
      const found = nodes!.find((n) => (n.data as DeviceNodeData).label === 'SW1')!;
      return ((found.data as DeviceNodeData).inventory?.virtualAddresses ?? []).map((v) => `${v.address} ${v.kind} ${v.own ? 'own' : 'heard'}`).sort();
    };
    const sorted = (...v: VirtualAddress[]) => v.map((x) => `${x.address} ${x.kind} ${x.own ? 'own' : 'heard'}`).sort();

    it('keeps those of the tables a later run did not read', () => {
      expect(after(whole)).toEqual(sorted(group, nat, pool, heard));
      // The classic crawler: the routes, and what its ARP table names.
      const other = { ...heard, address: '192.0.2.130' };
      const crawl: Said = { routes, virtualAddresses: [{ ...group, own: false }, other], virtualTablesRead: ['arp'] };
      expect(after(whole, crawl)).toEqual(sorted(group, nat, pool, other));
      expect(after(whole, crawl, crawl)).toEqual(sorted(group, nat, pool, other));
      // One that heard nothing, and one that does not say what it read.
      expect(after(whole, { routes, virtualTablesRead: ['arp'] })).toEqual(sorted(group, nat, pool));
      expect(after(whole, { routes })).toEqual(sorted(group, nat, pool, heard));
    });

    it('keeps those of a reading that was cut short before their tables, and takes what it did read', () => {
      expect(after(whole, { routes, incomplete: cut, virtualTablesRead: ['arp'] })).toEqual(sorted(group, nat, pool));
      // Cut before the routes too: the earlier tables stay, and the groups
      // it had read by then are the newer ones.
      const moved = { ...group, address: '192.0.2.126' };
      expect(after(whole, { incomplete: cut, virtualAddresses: [moved], virtualTablesRead: ['fhrp'] })).toEqual(sorted(moved, nat, pool, heard));
    });

    it('drops one that is gone from a table that was read, whatever else was not', () => {
      expect(after(whole, { routes, virtualAddresses: [pool], virtualTablesRead: all })).toEqual(sorted(pool));
      expect(after(whole, { virtualTablesRead: all })).toEqual([]);
    });

    it('keeps an anycast address the device still has, unless a run had both devices and did not call it one', () => {
      const anycast = { address: '198.51.100.1', kind: 'anycast-gateway', interface: 'Vlan100', own: true };
      const at = (ip: string) => ({ ip, interface: 'Vlan100', isManagement: false });
      const leaf = (n: number, over: Said = {}): Said => ({ routes, addresses: [{ ip: `192.0.2.${n + 6}`, interface: 'mgmt0', isManagement: true }, at('198.51.100.1')], virtualTablesRead: all, ...over });
      const both = [leaf(1, { virtualAddresses: [anycast] }), leaf(2, { virtualAddresses: [anycast] })];
      expect(after(both)).toEqual(sorted(anycast));
      // One leaf read again alone: with one, no address is shared.
      expect(after(both, [leaf(1)])).toEqual(sorted(anycast));
      // Both, by a crawl that reads no tunnels.
      expect(after(both, [leaf(1, { virtualTablesRead: ['arp'] }), leaf(2, { virtualTablesRead: ['arp'] })])).toEqual(sorted(anycast));
      // Both, with their tunnels: the VLAN is in no segment any more.
      expect(after(both, [leaf(1), leaf(2)])).toEqual([]);
    });
  });

  it('loses the note when a later run reads it in full, and not because a neighbour merely names it', () => {
    const first = buildTopology({ devices: [device('SW1', '192.0.2.7', [], { incomplete: cut })], notVisited: [] }, 'p');
    const heard = buildTopology({ devices: [device('SW2', '192.0.2.8', [neighbor('SW1', 'Gi0/1', 'Gi0/2', { addresses: [{ ip: '192.0.2.7', interface: null, isManagement: true }] })])], notVisited: [] }, 'p', { existingNodes: first.nodes });
    expect(heard.updated.some((u) => 'readInPart' in u.data)).toBe(false);
    const whole = buildTopology({ devices: [device('SW1', '192.0.2.7', [])], notVisited: [] }, 'p', { existingNodes: first.nodes });
    const patch = whole.updated.find((u) => u.id === first.nodes[0]!.id)!.data;
    expect('readInPart' in patch && patch.readInPart === undefined).toBe(true);
    expect(whole.readInPart).toEqual([]);
  });
});

describe('the way out a default route names', () => {
  const wayOut = (address: string, local: string | null, over: Partial<Neighbor> = {}) =>
    neighbor(address, local, null, { shortName: address, class: 'router', discoveredBy: 'defaultRoute', addresses: [{ ip: address, interface: null, isManagement: false }], ...over });
  const source = () => ({
    devices: [
      device('FW1', '192.0.2.1', [neighbor('SW1', 'internal1', 'Gi0/1'), wayOut('203.0.113.1', 'wan1', { chassisId: '02:5e:00:00:50:01', vendor: 'Example Carrier' })], {
        class: 'firewall',
        defaultNextHop: '203.0.113.1',
      }),
      device('SW1', '192.0.2.7', [neighbor('FW1', 'Gi0/1', 'internal1', { class: 'firewall' })], { hops: 1 }),
    ],
    notVisited: [wayOut('203.0.113.1', 'wan1')],
  });

  it('is drawn as the way out, above the device, with the link pointing at it', () => {
    const t = buildTopology(source(), 'p');
    expect(labels(t)).toEqual(['203.0.113.1', 'FW1', 'SW1']);
    const node = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!;
    const out = node('203.0.113.1').data as DeviceNodeData;
    // The cloud the palette draws a provider with, not a router somebody logged in to.
    expect(out.deviceType).toBe('internet');
    expect(out.tags).toEqual(['seen-only']);
    expect(out.discoveredVia).toBe('Named by a default route');
    expect(out.role).toBe('Way out');
    expect(out.roleEvidence).toBe('the next hop of the default route of FW1');
    expect(out.evidence?.addresses).toMatchObject({ source: 'default-route', seenBy: 'FW1' });
    expect(node('203.0.113.1').position.y).toBeLessThan(node('FW1').position.y);

    const link = t.edges.find((e) => e.target === node('203.0.113.1').id || e.source === node('203.0.113.1').id)!;
    const d = link.data as Partial<LinkData>;
    expect([link.source, link.target]).toEqual([node('FW1').id, node('203.0.113.1').id]);
    expect(d).toMatchObject({ sourcePortLabel: 'wan1', targetPortLabel: '', direction: 'forward', relation: 'wayOut', cableType: 'wan' });
    // A carrier circuit in the stroke, and no claim that a protocol heard it.
    expect(kindOf(d)).toBe('transit');
    expect(d.notes).not.toMatch(/^Discovered:/);
    expect(d.notes).toMatch(/default route/);
  });

  it('is not a link left hanging where the page shows only some kinds of device', () => {
    const t = buildTopology(source(), 'p', { include: ['firewall', 'switch'] });
    expect(labels(t)).toEqual(['FW1', 'SW1']);
    expect(t.danglingLinks).toBe(0);
  });

  it('is found again and not drawn twice', () => {
    const first = buildTopology(source(), 'p');
    const again = buildTopology(source(), 'p', { existingNodes: first.nodes, existingEdges: first.edges });
    expect(labels(again)).toEqual([]);
    expect(again.edges).toEqual([]);
    // And a drawn device that address belongs to keeps what it is known by.
    const out = first.nodes.find((n) => (n.data as DeviceNodeData).label === '203.0.113.1')!;
    const patch = again.updated.find((u) => u.id === out.id)?.data ?? {};
    expect(patch.discoveredVia).toBeUndefined();
    expect(patch.deviceType).toBeUndefined();
  });

  it('gives way to what a protocol said of the same address', () => {
    // Another device hears the router at that address by name: it is that router.
    const src = source();
    src.devices[1]!.neighbors.push(neighbor('ISP-CPE', 'Gi0/24', 'ge-0/0/1', { class: 'router', addresses: [{ ip: '203.0.113.1', interface: null, isManagement: true }] }));
    const t = buildTopology(src, 'p');
    expect(labels(t)).toEqual(['FW1', 'ISP-CPE', 'SW1']);
    const cpe = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'ISP-CPE')!;
    expect((cpe.data as DeviceNodeData).deviceType).toBe('router');
    // The firewall's default route still points at it.
    const fw = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'FW1')!;
    const out = t.edges.find((e) => e.source === fw.id && e.target === cpe.id)!;
    expect((out.data as Partial<LinkData>).direction).toBe('forward');
  });
});

describe('a device another one manages over the network', () => {
  const managed = (name: string, ip: string, over: Partial<Neighbor> = {}) =>
    neighbor(name, null, null, { discoveredBy: 'fortiLink', addresses: [{ ip, interface: null, isManagement: true }], ...over });
  const firewall = (over: Partial<CrawledDevice> = {}) =>
    device('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed('FSW-1', '192.0.2.8')], ...over });

  it('is joined to it by a management line, never by a cable', () => {
    const src = { devices: [firewall()], notVisited: [managed('FSW-1', '192.0.2.8')] };
    const t = buildTopology(src, 'p', { views: { physical: 'phys', logical: 'logi' } });
    expect(labels(t)).toEqual(['FSW-1', 'FW1']);
    expect(t.edges).toHaveLength(1);
    const d = t.edges[0]!.data as Partial<LinkData>;
    expect(d).toMatchObject({ relation: 'managed', linkKind: 'management', lineStyle: 'dashed', sourcePortLabel: '', targetPortLabel: '', label: 'Managed' });
    expect(d.notes).toBe('FW1 manages FSW-1 over the network (FortiLink). Neither named a port, so no cable between them is known.');
    // Not a cable of the physical view only: it shows wherever its two ends do.
    expect(d.layers).toBeUndefined();
    const fsw = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'FSW-1')!;
    expect((fsw.data as DeviceNodeData).managedBy).toBe('FW1');

    // Drawn again, nothing is added.
    const again = buildTopology(src, 'p', { existingNodes: t.nodes, existingEdges: t.edges });
    expect(labels(again)).toEqual([]);
    expect(again.edges).toEqual([]);
    expect(again.updated.some((u) => u.data.managedBy !== undefined)).toBe(false);
  });

  it('is drawn even where nothing else names it', () => {
    const t = buildTopology({ devices: [firewall()], notVisited: [] }, 'p');
    expect(labels(t)).toEqual(['FSW-1', 'FW1']);
  });

  it('is not also joined by a management line where a cable to it is known', () => {
    // The switch was logged in to and hears the firewall on a port.
    const src = {
      devices: [
        firewall(),
        device('FSW-1', '192.0.2.8', [neighbor('FW1', 'port24', 'internal5', { class: 'firewall', discoveredBy: 'lldp' })], { hops: 1 }),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p');
    expect(ports(t)).toEqual(['port24<->internal5']);
    expect((t.edges[0]!.data as Partial<LinkData>).relation).toBeUndefined();
    // The relation is still said, on the device.
    const fsw = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'FSW-1')!;
    expect((fsw.data as DeviceNodeData).managedBy).toBe('FW1');
  });

  it('draws no management line to a managed device that has a cable to anything on the page', () => {
    // The controller lists its access point; a switch hears the same access
    // point on a port. The cable shows how it joins the network, and the
    // access point still says who manages it.
    const ap = managed('AP-HALL', '192.0.2.31', { class: 'access-point', discoveredBy: 'controller' });
    const src = {
      devices: [
        device('WLC-1', '192.0.2.5', [], { class: 'wireless-controller', managed: [ap] }),
        device('SW1', '192.0.2.7', [neighbor('AP-HALL', 'Gi0/2', 'eth0', { class: 'access-point', discoveredBy: 'lldp', addresses: [{ ip: '192.0.2.31', interface: null, isManagement: true }] })], { hops: 1 }),
      ],
      notVisited: [ap],
    };
    const t = buildTopology(src, 'p');
    expect(ports(t)).toEqual(['Gi0/2<->eth0']);
    expect(t.edges.map((e) => (e.data as Partial<LinkData>).relation)).toEqual([undefined]);
    const node = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!;
    expect((node('AP-HALL').data as DeviceNodeData).managedBy).toBe('WLC-1');

    // A cable somebody drew to it counts the same: no line is added beside it.
    const alone = buildTopology({ devices: [src.devices[0]!], notVisited: [ap] }, 'p');
    expect(alone.edges.map((e) => (e.data as Partial<LinkData>).relation)).toEqual(['managed']);
    const drawnAp = alone.nodes.find((n) => (n.data as DeviceNodeData).label === 'AP-HALL')!;
    const sw = { ...drawnAp, id: 'sw-by-hand', data: { ...drawnAp.data, label: 'SW-BY-HAND', addresses: [], tags: [] } } as typeof drawnAp;
    const byHand = { id: 'cable-by-hand', source: 'sw-by-hand', target: drawnAp.id, type: 'live', data: { sourcePortLabel: '7', targetPortLabel: '', label: '' } } as never;
    const again = buildTopology({ devices: [src.devices[0]!], notVisited: [ap] }, 'p', { existingNodes: [...alone.nodes, sw], existingEdges: [byHand] });
    expect(again.edges).toEqual([]);
  });

  it('still draws the management line to a managed device that only has hosts hanging off it', () => {
    // What is learned behind a managed switch says nothing of how the
    // switch itself joins the network.
    const src = { devices: [firewall()], notVisited: [managed('FSW-1', '192.0.2.8')] };
    const seen = [1, 2].map((i) => ({
      device: attached(`02:5e:00:00:52:0${i}`, '', { portKind: 'switch_port', portPopulation: 0, hostname: `till-${i}` }),
      host: 'FW1',
      place: 'behind' as const,
      behind: { host: 'FSW-1', hostAddress: '192.0.2.8' },
    }));
    const t = buildTopology(src, 'p', { attached: seen });
    expect(labels(t)).toEqual(['FSW-1', 'FW1', 'till-1', 'till-2']);
    const fsw = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'FSW-1')!;
    expect(t.edges.filter((e) => e.source === fsw.id)).toHaveLength(2);
    expect(t.edges.filter((e) => (e.data as Partial<LinkData>).relation === 'managed').map((e) => e.target)).toEqual([fsw.id]);
  });

  it('keeps access points of one default name apart, each managed by its controller', () => {
    const aps = [
      managed('AP', '192.0.2.31', { class: 'access-point', discoveredBy: 'controller', chassisId: '02:5e:00:00:51:01' }),
      managed('AP', '192.0.2.32', { class: 'access-point', discoveredBy: 'controller', chassisId: '02:5e:00:00:51:02' }),
    ];
    const t = buildTopology({ devices: [device('WLC-1', '192.0.2.5', [], { class: 'wireless-controller', managed: aps })], notVisited: aps }, 'p');
    expect(labels(t)).toEqual(['AP', 'AP', 'WLC-1']);
    expect(t.edges.map((e) => (e.data as Partial<LinkData>).relation)).toEqual(['managed', 'managed']);
    expect(new Set(t.edges.map((e) => e.target)).size).toBe(2);
  });
});

describe('what a silent device was seen as', () => {
  const src = () => ({
    devices: [
      device('FW1', '192.0.2.1', [], { class: 'firewall', managed: [neighbor('AP-YARD', null, null, { class: 'access-point', discoveredBy: 'controller', addresses: [{ ip: '192.0.2.31', interface: null, isManagement: true }] })] }),
      device('SW1', '192.0.2.7', [], { hops: 1 }),
      device('RTR1', '192.0.2.9', [], { class: 'router', hops: 1 }),
    ],
    notVisited: [],
  });
  const seen = [
    { device: attached('02:5e:00:00:60:01', 'Gi0/3', { portKind: 'switch_port', hostname: 'printer-1' }), host: 'SW1' },
    { device: attached('02:5e:00:00:60:02', 'dmz', { portKind: 'l3_interface', portPopulation: 0, hostname: 'web-1' }), host: 'FW1' },
    { device: attached('02:5e:00:00:60:03', 'Gi0/0/1', { portKind: 'l3_interface', hostname: 'nas-1' }), host: 'RTR1' },
    { device: attached('02:5e:00:00:60:04', 'guest', { portKind: 'ssid', portPopulation: 0, hostname: 'phone-1' }), host: 'FW1' },
    { device: attached('02:5e:00:00:60:05', 'staff', { portKind: 'ssid', portPopulation: 0, hostname: 'laptop-1', accessPoint: 'AP-YARD' }), host: 'FW1', place: 'radio' as const, behind: { host: 'AP-YARD', hostAddress: '192.0.2.31' } },
  ];
  const via = (t: ReturnType<typeof buildTopology>) =>
    Object.fromEntries(t.nodes.filter((n) => (n.data as DeviceNodeData).tags?.includes('attached')).map((n) => [(n.data as DeviceNodeData).label, (n.data as DeviceNodeData).discoveredVia]));

  it('says a switch port, a firewall or routed interface, a wireless network or an access point', () => {
    const t = buildTopology(src(), 'p', { attached: seen });
    expect(via(t)).toEqual({
      'printer-1': 'Seen on a switch port',
      'web-1': 'Seen on a firewall interface',
      'nas-1': 'Seen on a routed interface',
      'phone-1': 'A client of a wireless network',
      'laptop-1': 'A client of an access point',
    });
    const data = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.data as DeviceNodeData;
    // The access point's client hangs off the access point, and says through whom it is known.
    expect(data('laptop-1').switchPort).toBe('AP-YARD');
    expect(data('laptop-1').notes).toBe('A client of AP-YARD on the wireless network staff, as FW1 lists it; MAC 02:5e:00:00:60:05');
    const ap = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'AP-YARD')!;
    const laptop = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'laptop-1')!;
    expect(t.edges.some((e) => e.source === ap.id && e.target === laptop.id)).toBe(true);
    expect(data('phone-1').switchPort).toBe('FW1 guest');
  });

  it('writes the same on a host already drawn', () => {
    const swept = sweptNode('h1', 'web-1', '192.0.2.200', '02:5e:00:00:60:02');
    const t = buildTopology(src(), 'p', { attached: [seen[1]!], existingNodes: [swept as never] });
    expect(t.updated.find((u) => u.id === 'h1')?.data.discoveredVia).toBe('Seen on a firewall interface');
  });

  it('hangs a client off an access point that is only on the page, and off where it was seen when the page has none', () => {
    const client = { device: attached('02:5e:00:00:60:06', 'staff', { portKind: 'ssid', portPopulation: 0, hostname: 'tablet-1', accessPoint: 'AP-HALL' }), host: 'FW1' };
    const none = buildTopology(src(), 'p', { attached: [client] });
    const tablet = (t: ReturnType<typeof buildTopology>) => t.nodes.find((n) => (n.data as DeviceNodeData).label === 'tablet-1')!;
    expect((tablet(none).data as DeviceNodeData).switchPort).toBe('FW1 staff');
    expect((tablet(none).data as DeviceNodeData).discoveredVia).toBe('A client of a wireless network');

    const drawnAp = sweptNode('ap-hall', 'AP-HALL', '192.0.2.40');
    const one = buildTopology(src(), 'p', { attached: [client], existingNodes: [drawnAp as never] });
    expect((tablet(one).data as DeviceNodeData).switchPort).toBe('AP-HALL');
    expect(one.edges.some((e) => e.source === 'ap-hall' && e.target === tablet(one).id)).toBe(true);

    // Two drawn under that name name neither.
    const two = buildTopology(src(), 'p', { attached: [client], existingNodes: [drawnAp as never, sweptNode('ap-hall-2', 'AP-HALL', '192.0.2.41') as never] });
    expect((tablet(two).data as DeviceNodeData).switchPort).toBe('FW1 staff');
  });
});

describe('a reported device keeps its chassis MAC', () => {
  const ap = () => neighbor('AP-LOBBY', 'Gi0/8', 'eth0', { class: 'access-point', chassisId: '025e.0000.0121', addresses: [{ ip: '192.0.2.21', interface: null, isManagement: true }] });
  const first = () => buildTopology({ devices: [device('SW1', '192.0.2.7', [ap()])], notVisited: [] }, 'p');

  it('apart from the MAC an interface of it answers with', () => {
    const node = first().nodes.find((n) => (n.data as DeviceNodeData).label === 'AP-LOBBY')!;
    const d = node.data as DeviceNodeData;
    expect(macKey(d.chassisMac)).toBe('025e00000121');
    expect(d.mac).toBeUndefined();
    // A sweep that finds it by name, with the MAC of an interface, still takes it for the drawn device.
    expect(findDrawnNode(first().nodes, { mac: '02:5e:00:00:01:99', name: 'ap-lobby' })).toBeDefined();
  });

  it('so a later run that has only its MAC on a port does not draw it again', () => {
    const drawn = first();
    // Another switch, another day: nothing heard, the access point's MAC in a crowd of three on a port.
    const crowd = ['02:5e:00:00:01:21', '02:5e:00:00:70:02', '02:5e:00:00:70:03'].map((mac) => attached(mac, 'Gi0/5', { portPopulation: 3 }));
    const later = { devices: [device('SW2', '192.0.2.9', [], { attached: crowd })], notVisited: [] };
    const chosen = selectAttached(later.devices, {});
    const t = buildTopology(later, 'p', { attached: chosen, inferred: inferredSwitches(chosen), existingNodes: drawn.nodes, existingEdges: drawn.edges });
    const labelsNow = labels(t);
    expect(labelsNow).toContain('SW2');
    expect(labelsNow.filter((l) => l.includes('02:5e:00:00:01:21'))).toEqual([]);
    const apNode = drawn.nodes.find((n) => (n.data as DeviceNodeData).label === 'AP-LOBBY')!;
    expect(t.updated.find((u) => u.id === apNode.id)?.data.switchPort).toBeUndefined();
  });

  it('and one drawn before the MAC was kept gains it when it is reported again', () => {
    const drawn = first();
    const apNode = drawn.nodes.find((n) => (n.data as DeviceNodeData).label === 'AP-LOBBY')!;
    const without = drawn.nodes.map((n) => (n.id === apNode.id ? { ...n, data: { ...n.data, chassisMac: undefined } } : n));
    const again = buildTopology({ devices: [device('SW1', '192.0.2.7', [ap()])], notVisited: [] }, 'p', { existingNodes: without as never, existingEdges: drawn.edges });
    expect(macKey(again.updated.find((u) => u.id === apNode.id)?.data.chassisMac)).toBe('025e00000121');
  });
});

describe('link style is the document default', () => {
  it('a discovered link names no path type, so the default reaches it', () => {
    // Naming it here is exactly how every crawled link came out smooth-step
    // however the document default was set. `store.addEdge` fills these in.
    const t = buildTopology(
      {
        devices: [
          device('CORE-SW', '10.0.0.1', [neighbor('ACC-SW1', 'Gi1/0/1', 'Gi0/1')]),
          device('ACC-SW1', '10.0.0.2', [], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
    );
    const d = t.edges[0]!.data as Partial<LinkData>;
    expect(d.pathType).toBeUndefined();
    expect(d.direction).toBeUndefined();
    expect(d.color).toBeUndefined();
    // What the link actually means is still stated.
    expect(d.sourcePortLabel).toBe('Gi1/0/1');
    expect(d.healthRule).toEqual({ type: 'both-endpoints' });
  });

  it('an attached-device link leaves its style to the default too', () => {
    const a = attached('aabb.ccdd.eeff', 'Gi1/0/9', { hostname: 'NEW-BOX' });
    const t = buildTopology(
      { devices: [device('ACC-SW1', '10.0.0.2', [], { attached: [a] })], notVisited: [] },
      'p',
      { attached: [{ device: a, host: 'ACC-SW1' }], existingNodes: [] },
    );
    const cable = t.edges.find((e) => (e.data as Partial<LinkData>).sourcePortLabel === 'Gi1/0/9');
    expect(cable).toBeTruthy();
    expect((cable!.data as Partial<LinkData>).pathType).toBeUndefined();
  });
});

describe('joining a sweep to a crawl', () => {
  // ---------------------------------------------------------------- 
  //
  // The CDP/LLDP crawler and the sweep used to build the diagram as if they
  // were disconnected. A sweep places hosts; a
  // crawl learns which switch port each MAC is on; the two never met, so the
  // crawl drew a second box and left the swept one floating.

  it('wires a host the sweep already placed to the port the switch learned it on', () => {
    const swept = sweptNode('host-1', 'LabDesktop01', '192.168.77.129', '74:56:3c:00:00:01');
    const t = buildTopology(
      {
        devices: [
          device('ACC-SW1', '192.168.77.7', [], {
            // Cisco's spelling of the same address the sweep read as colons.
            attached: [attached('7456.3c00.0001', 'GigabitEthernet1/0/11')],
          }),
        ],
        notVisited: [],
      },
      'p',
      {
        attached: [{ device: attached('7456.3c00.0001', 'GigabitEthernet1/0/11'), host: 'ACC-SW1' }],
        existingNodes: [swept] as never,
      },
    );

    // No second box for a host that is already on the diagram.
    expect(labels(t)).toEqual(['ACC-SW1']);

    // And it is now cabled to the port it is really on.
    const cable = t.edges.find((e) => e.target === 'host-1' || e.source === 'host-1');
    expect(cable, `no link to the swept host: ${JSON.stringify(t.edges)}`).toBeTruthy();
    expect((cable!.data as LinkData).sourcePortLabel).toBe('Gi1/0/11');
  });

  it('matches on the address when the sweep never learned a MAC', () => {
    // A host behind a router has no ARP entry here, so the sweep has no MAC
    // for it — the address is then the strongest thing the two share.
    const swept = sweptNode('host-2', 'printer-3f', '10.20.0.44');
    const a = attached('0011.2233.4455', 'Gi1/0/5', { address: '10.20.0.44' });
    const t = buildTopology(
      { devices: [device('ACC-SW1', '10.0.0.2', [], { attached: [a] })], notVisited: [] },
      'p',
      { attached: [{ device: a, host: 'ACC-SW1' }], existingNodes: [swept] as never },
    );
    expect(labels(t)).toEqual(['ACC-SW1']);
    expect(t.edges.some((e) => e.target === 'host-2' || e.source === 'host-2')).toBe(true);
    // The MAC is written back, so the next crawl matches on it directly even
    // if DHCP has moved the address on.
    expect(t.updated.find((u) => u.id === 'host-2')?.data.mac).toBe('0011.2233.4455');
  });

  it('still draws a host the diagram has never seen', () => {
    // The join must not swallow genuinely new devices.
    const a = attached('aabb.ccdd.eeff', 'Gi1/0/9', { hostname: 'NEW-BOX' });
    const t = buildTopology(
      { devices: [device('ACC-SW1', '10.0.0.2', [], { attached: [a] })], notVisited: [] },
      'p',
      { attached: [{ device: a, host: 'ACC-SW1' }], existingNodes: [] },
    );
    expect(labels(t)).toEqual(['ACC-SW1', 'NEW-BOX']);
    // A new one carries its MAC from the start, so the next run recognises it.
    const box = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'NEW-BOX');
    expect((box!.data as DeviceNodeData).mac).toBe('aabb.ccdd.eeff');
  });

  it('does not cable the same host to the same port twice on a re-crawl', () => {
    // Running discovery again is meant to update the diagram, not stack a
    // second cable on every one already drawn.
    const swept = sweptNode('host-1', 'LabDesktop01', '192.168.77.129', '74:56:3c:00:00:01');
    const a = attached('7456.3c00.0001', 'Gi1/0/11');
    const first = buildTopology(
      { devices: [device('ACC-SW1', '192.168.77.7', [], { attached: [a] })], notVisited: [] },
      'p',
      { attached: [{ device: a, host: 'ACC-SW1' }], existingNodes: [swept] as never },
    );
    const switchNode = first.nodes.find((n) => (n.data as DeviceNodeData).label === 'ACC-SW1')!;
    const cable = first.edges.find((e) => e.target === 'host-1' || e.source === 'host-1')!;

    const second = buildTopology(
      { devices: [device('ACC-SW1', '192.168.77.7', [], { attached: [a] })], notVisited: [] },
      'p',
      {
        attached: [{ device: a, host: 'ACC-SW1' }],
        existingNodes: [swept, switchNode] as never,
        existingEdges: [cable] as never,
      },
    );
    expect(second.edges.some((e) => e.target === 'host-1' || e.source === 'host-1')).toBe(false);
  });

  it('reads a MAC however each side spells it', () => {
    // Cisco, the ARP table and Windows all write the same address differently.
    expect(macKey('7456.3c00.0001')).toBe('74563c000001');
    expect(macKey('74:56:3c:00:00:01')).toBe('74563c000001');
    expect(macKey('74-56-3C-00-00-01')).toBe('74563c000001');
    expect(macKey('not a mac')).toBeNull();
    expect(macKey('')).toBeNull();
    expect(macKey(null)).toBeNull();
    // Too short is not a MAC with the separators stripped out.
    expect(macKey('74:56:3c')).toBeNull();
  });

  it('offers every identifier a node carries, strongest first', () => {
    const n = sweptNode('host-1', 'LabDesktop01', '192.168.77.129', '74:56:3c:00:00:01');
    expect(identitiesOfNode(n as never)).toEqual([
      'm:74563c000001',
      'a:192.168.77.129',
      'n:labdesktop01',
    ]);
    // A node with nothing but a name is still findable by it.
    const bare = sweptNode('host-3', 'Lonely', '');
    (bare.data as DeviceNodeData).addresses = [];
    expect(identitiesOfNode(bare as never)).toEqual(['n:lonely']);
  });
});

/**
 * The seed is the core, and the core has to be on the diagram.
 *
 * When the seed device was left off the diagram and it was the core switch,
 * the diagram fell apart into separate trees,
 * each a distribution switch with its hosts under it and nothing joining them
 * — which is what a topology looks like when its root is absent.
 */
describe('the seed device', () => {
  const core = device('CORE-SW', '192.0.2.1', [
    neighbor('DIST-1', 'Gi1/0/1', 'Gi0/24'),
    neighbor('DIST-2', 'Gi1/0/2', 'Gi0/24'),
  ]);
  const dist1 = device('DIST-1', '192.0.2.11', [neighbor('CORE-SW', 'Gi0/24', 'Gi1/0/1')], { hops: 1 });
  const dist2 = device('DIST-2', '192.0.2.12', [neighbor('CORE-SW', 'Gi0/24', 'Gi1/0/2')], { hops: 1 });

  it('is placed, with the distribution switches hanging off it', () => {
    const t = buildTopology({ devices: [core, dist1, dist2], notVisited: [] }, 'p');
    const labels = t.nodes.map((n) => String((n.data as DeviceNodeData).label));
    expect(labels).toContain('CORE-SW');
    expect(labels).toContain('DIST-1');
    expect(labels).toContain('DIST-2');
  });

  it('leaves one connected diagram rather than an island each', () => {
    const t = buildTopology({ devices: [core, dist1, dist2], notVisited: [] }, 'p');
    const idOf = (label: string) =>
      t.nodes.find((n) => String((n.data as DeviceNodeData).label) === label)?.id;
    const coreId = idOf('CORE-SW');
    expect(coreId).toBeTruthy();

    // Every distribution switch reaches the core directly.
    for (const label of ['DIST-1', 'DIST-2']) {
      const id = idOf(label);
      const joined = t.edges.some(
        (e) => (e.source === coreId && e.target === id) || (e.source === id && e.target === coreId),
      );
      expect(joined, `${label} is an island — nothing joins it to the core`).toBe(true);
    }
  });

  it('is placed even when only it was reached and the rest are hearsay', () => {
    // A crawl stopped at one hop: the core is the only device logged into.
    const t = buildTopology({ devices: [core], notVisited: [] }, 'p');
    const labels = t.nodes.map((n) => String((n.data as DeviceNodeData).label));
    expect(labels).toContain('CORE-SW');
  });
});

/**
 * The rest of the path: the review is what actually places devices,
 * and it filters the built topology by the ticked rows. A device the
 * topology placed can still be dropped here.
 */
describe('the seed survives the review', () => {
  const core = device('CORE-SW', '192.0.2.1', [neighbor('DIST-1', 'Gi1/0/1', 'Gi0/24')]);
  const dist1 = device('DIST-1', '192.0.2.11', [neighbor('CORE-SW', 'Gi0/24', 'Gi1/0/1')], { hops: 1 });

  it('is offered as a change to accept, like every other crawled device', async () => {
    const { reconcile } = await import('./reconcile');
    const topo = buildTopology({ devices: [core, dist1], notVisited: [] }, 'p');
    const changes = reconcile({ page: { nodes: [], edges: [] }, topo, devices: [core, dist1], inScope: null });

    const added = changes.filter((c) => c.kind === 'added' && c.subject === 'device');
    const titles = added.map((c) => c.title).join(' | ');
    expect(titles, 'the seed is not offered for placing').toMatch(/CORE-SW/);
    expect(titles).toMatch(/DIST-1/);
  });

  /**
   * The panel keeps the ticked rows by **hostname** and then filters the built
   * nodes by their **label**. The two agree only while a device has a name —
   * a device the crawl reached but could not name is labelled by its address,
   * and its row key is the empty string it was given.
   */
  it('is kept by the panel rule even when the crawl could not name it', () => {
    const unnamed = device('', '192.0.2.1', [neighbor('DIST-1', 'Gi1/0/1', 'Gi0/24')]);
    const topo = buildTopology({ devices: [unnamed, dist1], notVisited: [] }, 'p');

    // What CrawlPanel does: the ticked rows contribute every identity they
    // carry, and a node is wanted when it shares one.
    const rows = [
      { name: unnamed.hostname, address: unnamed.address },
      { name: dist1.hostname, address: dist1.address },
    ];
    const keep = new Set(
      rows.flatMap((r) => [identity(r.name, r.address), `a:${r.address.trim()}`]).filter((k) => k && k !== 'a:'),
    );
    const wanted = (n: Parameters<typeof identitiesOfNode>[0]) =>
      keep.size === 0 || identitiesOfNode(n).some((k) => keep.has(k));

    const seedNode = topo.nodes.find((n) => {
      const d = n.data as DeviceNodeData;
      return (d.addresses ?? []).some((a) => a.address === '192.0.2.1');
    });
    expect(seedNode, 'the seed is not in the built topology at all').toBeTruthy();
    expect(wanted(seedNode!), 'the seed was dropped by the review filter').toBe(true);
    // And the named one is still kept, so the fix did not simply keep
    // everything.
    const distNode = topo.nodes.find((n) => String((n.data as DeviceNodeData).label) === 'DIST-1');
    expect(wanted(distNode!)).toBe(true);
    // A device nobody ticked is still left out.
    const stranger = { type: 'device', data: { label: 'NOT-TICKED', addresses: [{ address: '198.51.100.9' }] } };
    expect(wanted(stranger as never)).toBe(false);
  });
});

describe('a wide tier wraps', () => {
  it('stands on two rows at the most past two dozen, each device with what hangs off it under it', () => {
    const names = Array.from({ length: 25 }, (_, i) => `ACC-${String(i + 1).padStart(2, '0')}`);
    const src = {
      devices: [
        device('CORE', '10.0.0.1', names.map((n, i) => neighbor(n, `Gi1/0/${i + 1}`, 'Gi0/1')), { hops: 0 }),
        ...names.map((n, i) => device(n, `10.0.1.${i + 1}`, [neighbor(`HOST-${i + 1}`, 'Gi0/2', 'eth0')], { hops: 1 })),
        ...names.map((_, i) => device(`HOST-${i + 1}`, `10.0.2.${i + 1}`, [], { hops: 2 })),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p');
    const at = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.position;
    const ys = new Map<number, number>();
    for (const n of names) ys.set(at(n).y, (ys.get(at(n).y) ?? 0) + 1);
    // Twenty-five: one row where the page has the width, or two, and never
    // columns of them one behind the other.
    expect(ys.size).toBeLessThanOrEqual(2);
    // No two access switches share a spot, and nothing stands on anything.
    const spots = new Set(names.map((n) => `${at(n).x},${at(n).y}`));
    expect(spots.size).toBe(25);
    const feet = footprintsOf(t.nodes, t.edges);
    expect(anyOverlap(t.nodes.map((n) => ({ at: n.position, foot: feet.get(n.id)! })))).toBe(false);
    // Each host is under the switch it hangs off, and nearer to it than to
    // any other; the core is above every access switch.
    names.forEach((n, i) => {
      const host = at(`HOST-${i + 1}`);
      expect(host.y).toBeGreaterThan(at(n).y);
      expect(Math.abs(host.x - at(n).x)).toBeLessThan(176);
    });
    expect(at('CORE').y).toBeLessThan(Math.min(...names.map((n) => at(n).y)));
  });
});

describe("a crawled device's own interface addresses", () => {
  const read = device('EXAMPLE-SW', '192.0.2.1', [], {
    addresses: [
      { ip: '192.0.2.1', interface: 'Vlan10', isManagement: true },
      { ip: '198.51.100.1', interface: 'Vlan20', isManagement: false },
    ],
  });
  const addressesOf = (data: unknown) =>
    ((data as DeviceNodeData).addresses ?? []).map((a) => [a.label, a.address, a.isPrimary]);

  it('are all listed on a new device, the one it is managed on as the primary', () => {
    const t = buildTopology({ devices: [read], notVisited: [] }, 'p');
    expect(addressesOf(t.nodes[0]!.data)).toEqual([['Vlan10', '192.0.2.1', true], ['Vlan20', '198.51.100.1', false]]);
  });

  it('join what a drawn device already has, and what was typed is kept', () => {
    const drawn = sweptNode('n1', '192.0.2.1', '192.0.2.1');
    const typed = { id: 'mine', label: 'Out of band', address: '192.0.2.99', isPrimary: false };
    (drawn.data as DeviceNodeData).addresses = [...((drawn.data as DeviceNodeData).addresses ?? []), typed];
    const before = (drawn.data as DeviceNodeData).addresses!.map((a) => a.id);
    const t = buildTopology({ devices: [read], notVisited: [] }, 'p', { existingNodes: [drawn as never] });
    const patch = t.updated[0]!.data.addresses!;
    expect(patch.map((a) => a.address)).toEqual(['192.0.2.1', '192.0.2.99', '198.51.100.1']);
    expect(patch.filter((a) => a.isPrimary).map((a) => a.address)).toEqual(['192.0.2.1']);
    expect(patch.slice(0, 2).map((a) => a.id)).toEqual(before);

    // Found again with nothing new: the addresses are not rewritten.
    const settled = { ...drawn, data: { ...drawn.data, ...t.updated[0]!.data } };
    const again = buildTopology({ devices: [read], notVisited: [] }, 'p', { existingNodes: [settled as never] });
    expect(again.updated[0]?.data.addresses).toBeUndefined();
  });
});

describe('devices that share an address are not thereby one device', () => {
  // Six switches behind one management switch, each plugged in by a port of
  // the same name — and each, for whatever reason, advertising one address.
  const NAMES = ['LEAF-A', 'LEAF-B', 'BORDER-A', 'BORDER-B', 'SPINE-A', 'SPINE-B'];
  const reports = (address: (i: number) => string, serial: (i: number) => string | null = (i) => `FDO0000TES${i}`) =>
    NAMES.map((n, i) =>
      neighbor(`${n}.example.net`, `GigabitEthernet1/0/${7 + i}`, 'mgmt0', {
        serial: serial(i),
        addresses: [{ ip: address(i), interface: null, isManagement: true }],
      }),
    );
  const linksOf = (t: ReturnType<typeof buildTopology>, all: { id: string; data: unknown }[], label: string) => {
    const id = all.find((n) => (n.data as DeviceNodeData).label === label)?.id;
    return t.edges.filter((e) => e.source === id || e.target === id).length;
  };

  it('six switches with six serials advertising one address are six devices, a link each', () => {
    const t = buildTopology({ devices: [device('MGMT', '192.0.2.1', reports(() => '198.51.100.1'))], notVisited: [] }, 'p');
    const labels = t.nodes.map((n) => (n.data as DeviceNodeData).label).sort();
    expect(labels).toEqual([...NAMES, 'MGMT'].sort());
    for (const name of NAMES) expect(linksOf(t, t.nodes, name), name).toBe(1);
  });

  it('a drawn device that lists a shared address on an interface does not swallow the others', () => {
    // LEAF-A as an earlier run left it: its own serial, and its interface
    // addresses under its checks — one of them an address the others share.
    const drawn = {
      ...sweptNode('leaf-a', 'LEAF-A', '192.0.2.101'),
    };
    (drawn.data as DeviceNodeData).serial = 'FDO0000TES0';
    (drawn.data as DeviceNodeData).addresses!.push({ id: 'lo', label: 'loopback1', address: '198.51.100.1', isPrimary: false });
    const t = buildTopology(
      { devices: [device('MGMT', '192.0.2.1', reports((i) => (i === 0 ? '192.0.2.101' : '198.51.100.1')))], notVisited: [] },
      'p',
      { existingNodes: [drawn as never] },
    );
    const all = [drawn, ...t.nodes];
    expect(linksOf(t, all, 'LEAF-A')).toBe(1);
    expect(t.nodes.map((n) => (n.data as DeviceNodeData).label).sort()).toEqual([...NAMES.slice(1), 'MGMT'].sort());
    // And nobody else's address became LEAF-A's.
    const patched = t.updated.find((u) => u.id === 'leaf-a')?.data.addresses;
    expect((patched ?? drawn.data.addresses)!.find((a) => a.isPrimary)?.address).toBe('192.0.2.101');
  });

  it('without serials, a differently named sighting at a non-primary address is still another device', () => {
    const drawn = sweptNode('leaf-a', 'LEAF-A', '192.0.2.101');
    (drawn.data as DeviceNodeData).addresses!.push({ id: 'lo', label: 'Vlan10', address: '198.51.100.1', isPrimary: false });
    const t = buildTopology(
      { devices: [device('MGMT', '192.0.2.1', [neighbor('LEAF-B.example.net', 'Gi1/0/8', 'mgmt0', { addresses: [{ ip: '198.51.100.1', interface: null, isManagement: true }] })])], notVisited: [] },
      'p',
      { existingNodes: [drawn as never] },
    );
    expect(t.nodes.map((n) => (n.data as DeviceNodeData).label).sort()).toEqual(['LEAF-B', 'MGMT']);
    expect(linksOf(t, [drawn, ...t.nodes], 'LEAF-A')).toBe(0);
  });

  it('a device known by another name at its own primary address is still found again', () => {
    // What the fold by address is for: a switch drawn under one name and
    // reported under another, at the address it is managed on.
    const drawn = sweptNode('acc', 'LAB-ACC-SW', '192.0.2.50');
    const t = buildTopology(
      { devices: [device('MGMT', '192.0.2.1', [neighbor('USW-Lite-8-PoE', 'Gi1/0/3', 'Port 1', { addresses: [{ ip: '192.0.2.50', interface: null, isManagement: true }] })])], notVisited: [] },
      'p',
      { existingNodes: [drawn as never] },
    );
    expect(t.nodes.map((n) => (n.data as DeviceNodeData).label)).toEqual(['MGMT']);
    expect(linksOf(t, [drawn, ...t.nodes], 'LAB-ACC-SW')).toBe(1);
  });

  it('one stack reported under two names with two members\' serials at one address stays one device', () => {
    // Two members of one stack have two serials; that alone does not make
    // two devices when a serial is all that differs and one sighting is the
    // device itself, logged in to.
    const stack = device('CORE', '192.0.2.9', [], { serial: 'FOC0000TES1, FOC0000TES2' });
    const seenBy = device('MGMT', '192.0.2.1', [neighbor('CORE-STACK', 'Gi1/0/1', 'Gi2/0/1', { serial: 'FOC0000TES2', addresses: [{ ip: '192.0.2.9', interface: null, isManagement: true }] })]);
    const t = buildTopology({ devices: [stack, seenBy], notVisited: [] }, 'p');
    expect(t.nodes.map((n) => (n.data as DeviceNodeData).label).sort()).toEqual(['CORE', 'MGMT']);
  });
});

describe('access points left with one default name', () => {
  /** An access point as a switch's LLDP reports it: its port is eth1. */
  const ap = (name: string, port: string, mac: string | null, ip: string, over: Partial<Neighbor> = {}) =>
    neighbor(name, port, 'eth1', {
      class: 'access-point',
      discoveredBy: 'lldp',
      chassisId: mac,
      addresses: ip ? [{ ip, interface: null, isManagement: true }] : [],
      ...over,
    });
  const edgesOf = (t: ReturnType<typeof buildTopology>, id: string) => t.edges.filter((e) => e.source === id || e.target === id);
  const labelOf = (t: ReturnType<typeof buildTopology>, id: string) => (t.nodes.find((n) => n.id === id)?.data as DeviceNodeData | undefined)?.label;

  /** Two access switches, seven access points on their edge ports, five
   *  of them still called `ap-01`, and the crawl's not-visited list
   *  repeating each one. */
  const campus = () => {
    const onA = [
      ap('ap-01', 'Gi1/0/5', '0200.5e00.0a01', '192.0.2.101'),
      ap('ap-01', 'Gi1/0/6', '0200.5e00.0a02', '192.0.2.102'),
      ap('ap-01', 'Gi1/0/7', '0200.5e00.0a03', ''),
      ap('ap-02', 'Gi1/0/8', '0200.5e00.0a04', '192.0.2.104'),
    ];
    const onB = [
      ap('ap-01', 'Gi1/0/5', '0200.5e00.0a05', '192.0.2.105'),
      ap('ap-01', 'Gi1/0/6', '0200.5e00.0a06', '192.0.2.106'),
      ap('ap-03', 'Gi1/0/7', '0200.5e00.0a07', ''),
    ];
    const swA = device('sw-a', '192.0.2.11', [...onA, neighbor('sw-b', 'Gi1/0/48', 'Gi1/0/48', { addresses: [{ ip: '192.0.2.12', interface: null, isManagement: true }] })]);
    const swB = device('sw-b', '192.0.2.12', [...onB, neighbor('sw-a', 'Gi1/0/48', 'Gi1/0/48', { addresses: [{ ip: '192.0.2.11', interface: null, isManagement: true }] })], { hops: 1 });
    const notVisited = [...onA, ...onB].map((n) => ({ ...n, localInterface: null, remoteInterface: null }));
    return { devices: [swA, swB], notVisited };
  };

  it('draws each access point once, with one cable to the port it is on', () => {
    const t = buildTopology(campus(), 'p');
    const aps = t.nodes.filter((n) => (n.data as DeviceNodeData).label.startsWith('ap-'));
    expect(aps.map((n) => (n.data as DeviceNodeData).label).sort()).toEqual(['ap-01', 'ap-01', 'ap-01', 'ap-01', 'ap-01', 'ap-02', 'ap-03']);
    const swA = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'sw-a')!.id;
    const swB = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'sw-b')!.id;
    const cables = aps.map((n) => {
      const e = edgesOf(t, n.id);
      expect(e, labelOf(t, n.id)).toHaveLength(1);
      const d = e[0]!.data as LinkData;
      const [sw, swPort, apPort] = e[0]!.source === n.id ? [e[0]!.target, d.targetPortLabel, d.sourcePortLabel] : [e[0]!.source, d.sourcePortLabel, d.targetPortLabel];
      expect(apPort).toBe('eth1');
      return `${sw === swA ? 'sw-a' : sw === swB ? 'sw-b' : sw}/${swPort}`;
    });
    expect(cables.sort()).toEqual(['sw-a/Gi1/0/5', 'sw-a/Gi1/0/6', 'sw-a/Gi1/0/7', 'sw-a/Gi1/0/8', 'sw-b/Gi1/0/5', 'sw-b/Gi1/0/6', 'sw-b/Gi1/0/7']);
    // Each keeps the MAC that told it apart, so a second crawl finds it again.
    const again = buildTopology(campus(), 'p', { existingNodes: t.nodes as never, existingEdges: t.edges as never });
    expect(again.nodes).toHaveLength(0);
  });

  it('a report with no MAC joins the access point heard on the same port, and no other', () => {
    const src = campus();
    // CDP on sw-a's Gi1/0/6 names it too, with nothing but the name.
    src.devices[0]!.neighbors.push(ap('ap-01', 'Gi1/0/6', null, '', { discoveredBy: 'cdp' }));
    // And sw-b hears an `ap-01` on Gi1/0/9 that gives nothing else either.
    src.devices[1]!.neighbors.push(ap('ap-01', 'Gi1/0/9', null, '', { discoveredBy: 'cdp' }));
    const t = buildTopology(src, 'p');
    const aps = t.nodes.filter((n) => (n.data as DeviceNodeData).label === 'ap-01');
    expect(aps).toHaveLength(6);
    for (const n of aps) expect(edgesOf(t, n.id), labelOf(t, n.id)).toHaveLength(1);
  });

  it('one access point reported under its name from two switches is still one', () => {
    // The same MAC on both: one box, cabled where each switch says.
    const t = buildTopology(
      {
        devices: [
          device('sw-a', '192.0.2.11', [ap('ap-01', 'Gi1/0/5', '0200.5e00.0a01', '192.0.2.101')]),
          device('sw-b', '192.0.2.12', [ap('ap-01', 'Gi1/0/5', '0200.5e00.0a01', '192.0.2.101'), ap('ap-01', 'Gi1/0/6', '0200.5e00.0a02', '192.0.2.102')], { hops: 1 }),
        ],
        notVisited: [],
      },
      'p',
    );
    const aps = t.nodes.filter((n) => (n.data as DeviceNodeData).label === 'ap-01');
    expect(aps).toHaveLength(2);
    expect(aps.map((n) => edgesOf(t, n.id).length).sort()).toEqual([1, 2]);
  });
});

describe('a neighbour whose address came from ARP', () => {
  it('is drawn at the chosen address, keeps the others, and says where they came from', () => {
    const ex = neighbor('ex-sw-01', 'Te1/0/9', 'xe-0/1/0', {
      discoveredBy: 'lldp',
      chassisId: '0200.5e00.532a',
      addresses: [
        { ip: '192.0.2.32', interface: null, isManagement: true },
        { ip: '198.51.100.31', interface: null, isManagement: false },
      ],
      addressSource: 'arp',
    });
    const t = buildTopology({ devices: [device('acc1', '192.0.2.10', [ex])], notVisited: [{ ...ex, localInterface: null, remoteInterface: null }] }, 'p');
    const data = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'ex-sw-01')!.data as DeviceNodeData;
    expect(data.addresses?.map((a) => [a.address, a.isPrimary])).toEqual([
      ['192.0.2.32', true],
      ['198.51.100.31', false],
    ]);
    expect(data.evidence?.addresses).toMatchObject({ source: 'arp', seenBy: 'acc1', detail: '0200.5e00.532a' });
    // What it advertised itself is still a neighbour's report.
    expect(data.evidence?.hostname?.source).toBe('neighbour-report');
  });
});

describe('an unmanaged switch is drawn once, and only where a port has a crowd', () => {
  const crowd = (port: string) => [1, 2, 3, 4].map((i) => attached(`02:5e:00:00:00:0${i}`, port, { address: `192.0.2.${40 + i}`, portPopulation: 4 }));
  const inferredNodes = (t: ReturnType<typeof buildTopology>) =>
    t.nodes.filter((n) => (n.data as DeviceNodeData).tags?.includes('inferred'));

  it('reuses the one an earlier draw put on the page, whichever way the next draw writes the switch and port', () => {
    const behind = crowd('Gi0/5');
    const src = { devices: [device('SW1', '192.0.2.7', [], { attached: behind })], notVisited: [] };
    const options = {
      attached: behind.map((d) => ({ device: d, host: 'SW1' })),
      inferred: [{ host: 'SW1', port: 'Gi0/5', macs: behind.map((b) => b.mac) }],
    };
    const first = buildTopology(src, 'p', options);
    expect(inferredNodes(first).map((n) => (n.data as DeviceNodeData).label)).toEqual(['Unmanaged switch on Gi0/5']);

    // The same result drawn again adds nothing.
    const again = buildTopology(src, 'p', { ...options, existingNodes: first.nodes, existingEdges: first.edges });
    expect(labels(again)).toEqual([]);
    expect(again.edges).toEqual([]);

    // Another run names the switch in full and writes the port out.
    const long = crowd('GigabitEthernet0/5');
    const other = buildTopology(
      { devices: [device('sw1.example.net', '192.0.2.7', [], { attached: long })], notVisited: [] },
      'p',
      {
        attached: long.map((d) => ({ device: d, host: 'sw1.example.net' })),
        inferred: [{ host: 'sw1.example.net', port: 'GigabitEthernet0/5', macs: long.map((b) => b.mac) }],
        existingNodes: first.nodes,
        existingEdges: first.edges,
      },
    );
    expect(labels(other)).toEqual([]);
    expect(other.edges).toEqual([]);
  });

  it('cables the one on the page again when its link to the port was removed', () => {
    const behind = crowd('Gi0/5');
    const src = { devices: [device('SW1', '192.0.2.7', [], { attached: behind })], notVisited: [] };
    const options = {
      attached: behind.map((d) => ({ device: d, host: 'SW1' })),
      inferred: [{ host: 'SW1', port: 'Gi0/5', macs: behind.map((b) => b.mac) }],
    };
    const first = buildTopology(src, 'p', options);
    const box = inferredNodes(first)[0]!;
    const kept = first.edges.filter((e) => e.target !== box.id);
    const again = buildTopology(src, 'p', { ...options, existingNodes: first.nodes, existingEdges: kept });
    expect(labels(again)).toEqual([]);
    expect(again.edges.map((e) => [e.target, (e.data as LinkData).sourcePortLabel])).toEqual([[box.id, 'Gi0/5']]);
  });

  it('draws none for hosts known only to be behind a device, on no port of it', () => {
    // An access point's clients: handed over with no port, and with a crowd
    // entry made of them, they hang off the access point itself.
    const clients = [1, 2, 3, 4].map((i) => attached(`02:5e:00:00:02:0${i}`, '', { portPopulation: 4 }));
    const ap = device('AP-LOBBY', '192.0.2.21', [], { class: 'access-point', reachedBy: 'reported', attached: clients });
    const t = buildTopology(
      { devices: [ap], notVisited: [] },
      'p',
      {
        attached: clients.map((d) => ({ device: d, host: 'AP-LOBBY' })),
        inferred: [{ host: 'AP-LOBBY', port: '', macs: clients.map((c) => c.mac) }],
      },
    );
    expect(inferredNodes(t)).toEqual([]);
    expect(labels(t).filter((l) => l.startsWith('Unmanaged switch'))).toEqual([]);
    const apNode = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'AP-LOBBY')!;
    expect(t.edges.filter((e) => e.source === apNode.id)).toHaveLength(4);
    // Nothing reads "AP-LOBBY " with a port missing after it.
    for (const n of t.nodes.filter((x) => x.id !== apNode.id)) {
      expect((n.data as DeviceNodeData).switchPort).toBe('AP-LOBBY');
      expect((n.data as DeviceNodeData).notes).toBe(`Seen behind AP-LOBBY, MAC ${(n.data as DeviceNodeData).mac}`);
    }
  });
});

describe('two engines drawing one network on one page', () => {
  it('adds no second unmanaged switch and none on a firewall interface, whichever draws second', () => {
    const crowd = (pop: number) => [1, 2, 3, 4].map((i) => attached(`02:5e:00:00:05:0${i}`, 'Gi0/5', { portPopulation: pop }));
    const inside = (pop: number, named: boolean) => [1, 2, 3].map((i) => attached(`02:5e:00:00:06:0${i}`, 'internal', {
      address: `192.0.2.${60 + i}`, hostname: named ? `desk-${i}` : null, portPopulation: pop,
    }));
    // One engine reads the firewall's own device list and marks its count as
    // no port count; it names the interface the firewall is managed on.
    const classic = {
      devices: [
        device('SW1', '192.0.2.7', [], { attached: crowd(4) }),
        device('FW1', '192.0.2.1', [], { class: 'firewall', addresses: [{ ip: '192.0.2.1', interface: 'internal', isManagement: true }], attached: inside(0, true) }),
      ],
      notVisited: [],
    };
    // The other counts what ARP holds per interface, lists the management
    // address with no interface beside it, and hands an access point's
    // clients over with no port.
    const clients = [1, 2, 3].map((i) => attached(`02:5e:00:00:07:0${i}`, '', { portPopulation: 3 }));
    const collected = {
      devices: [
        device('SW1', '192.0.2.7', [], { attached: crowd(4) }),
        device('FW1', '192.0.2.1', [], { class: 'firewall', attached: inside(3, false) }),
        device('AP-1', '192.0.2.21', [], { class: 'access-point', reachedBy: 'reported', attached: clients }),
      ],
      notVisited: [],
    };
    const draw = (src: typeof classic, page: { nodes: unknown[]; edges: unknown[] }) => {
      const chosen = selectAttached(src.devices, {}, src.notVisited);
      return buildTopology(src, 'p', { attached: chosen, inferred: inferredSwitches(chosen), existingNodes: page.nodes as never, existingEdges: page.edges as never });
    };
    const unmanaged = (t: ReturnType<typeof buildTopology>) => labels(t).filter((l) => l.startsWith('Unmanaged switch'));

    for (const [first, second] of [[classic, collected], [collected, classic]] as const) {
      const one = draw(first, { nodes: [], edges: [] });
      expect(unmanaged(one)).toEqual(['Unmanaged switch on Gi0/5']);
      const two = draw(second, one);
      expect(unmanaged(two)).toEqual([]);
      // What the second adds is what only it saw: the access point and its
      // clients, or nothing at all.
      const added = labels(two);
      expect(added.length === 0 || added.includes('AP-1')).toBe(true);
      expect(two.nodes).toHaveLength(second === collected ? 4 : 0);
      expect(two.edges).toHaveLength(second === collected ? 3 : 0);
    }
  });
});

describe('a device the crawl knows is not drawn again as something attached', () => {
  const lan = (mac: string, over: Record<string, unknown> = {}) => attached(mac, 'lan', { portPopulation: 0, ...over });
  // What a firewall's own tables list on its inside interface: the switch
  // (by its address and its full name), the access point (once by its
  // chassis MAC, once under another of its MACs by name), a neighbour
  // nobody logged in to (by its address), the firewall itself, and one
  // real host.
  const listed = [
    lan('02:5e:00:00:01:07', { address: '192.0.2.7', hostname: 'SW1.example.net', vendor: 'Example Networks' }),
    lan('02:5e:00:00:01:21', { vendor: 'Example Networks' }),
    lan('02:5e:00:00:01:99', { hostname: 'ap-lobby' }),
    lan('02:5e:00:00:01:33', { address: '192.0.2.33', vendor: 'Example Networks' }),
    lan('02:5e:00:00:01:01', { address: '192.0.2.1', hostname: 'FW1.example.net' }),
    lan('02:5e:00:00:01:50', { address: '192.0.2.50', hostname: 'printer-2f' }),
  ];
  const source = () => ({
    devices: [
      device('FW1', '192.0.2.1', [], {
        class: 'firewall',
        addresses: [{ ip: '192.0.2.1', interface: 'lan', isManagement: true }],
        attached: listed,
      }),
      device('SW1', '192.0.2.7', [
        neighbor('AP-LOBBY', 'Gi0/8', 'eth0', { class: 'access-point', chassisId: '025e.0000.0121', addresses: [{ ip: '192.0.2.21', interface: null, isManagement: true }] }),
      ], { addresses: [{ ip: '192.0.2.7', interface: 'Vlan1', isManagement: true }] }),
    ],
    notVisited: [neighbor('DIST-9', null, null, { addresses: [{ ip: '192.0.2.33', interface: null, isManagement: true }] })],
  });
  const options = { attached: listed.map((d) => ({ device: d, host: 'FW1', hostAddress: '192.0.2.1' })) };

  it('draws each device once, and the host that is nothing else', () => {
    const t = buildTopology(source(), 'p', options);
    expect(labels(t)).toEqual(['AP-LOBBY', 'DIST-9', 'FW1', 'SW1', 'printer-2f']);
    // The switch's link to its access point, and the printer's to the firewall.
    expect(ports(t).sort()).toEqual(['Gi0/8<->eth0', 'lan<->']);
  });

  it('and drawn a second time changes nothing on the page', () => {
    const first = buildTopology(source(), 'p', options);
    const again = buildTopology(source(), 'p', { ...options, existingNodes: first.nodes, existingEdges: first.edges });
    expect(labels(again)).toEqual([]);
    expect(again.edges).toEqual([]);
    // No device of the crawl is rewritten as something seen on a port.
    const byId = new Map(first.nodes.map((n) => [n.id, (n.data as DeviceNodeData).label]));
    for (const u of again.updated.filter((x) => x.data.switchPort !== undefined)) {
      expect(byId.get(u.id)).toBe('printer-2f');
    }
  });

  it('leaves a device an earlier crawl drew as it is when only a firewall lists it', () => {
    const first = buildTopology(source(), 'p', options);
    const fwOnly = { devices: [source().devices[0]!], notVisited: [] };
    // By what a drawn device keeps: its addresses, its name, and the chassis
    // MAC a neighbour reported for it, which is all the firewall has of the
    // access point.
    const again = buildTopology(fwOnly, 'p', { ...options, existingNodes: first.nodes, existingEdges: first.edges });
    expect(labels(again)).toEqual([]);
    expect(again.edges).toEqual([]);
    const sw = first.nodes.find((n) => (n.data as DeviceNodeData).label === 'SW1')!;
    expect(again.updated.find((u) => u.id === sw.id)?.data.switchPort).toBeUndefined();
  });

  it('cables a known device to the switch port that has it alone, without drawing it again', () => {
    // A switch that announces nothing, logged in to on its own: the other
    // switch's MAC table has its address alone on a port.
    const silent = attached('02:5e:00:00:03:12', 'Gi0/1', { address: '192.0.2.112', portPopulation: 1 });
    const src = {
      devices: [
        device('SW1', '192.0.2.7', [], { attached: [silent] }),
        device('SW-QUIET', '192.0.2.112', []),
      ],
      notVisited: [],
    };
    const t = buildTopology(src, 'p', { attached: [{ device: silent, host: 'SW1' }] });
    expect(labels(t)).toEqual(['SW-QUIET', 'SW1']);
    expect(ports(t)).toEqual(['Gi0/1<->']);
    const id = (label: string) => t.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.id;
    expect([t.edges[0]!.source, t.edges[0]!.target]).toEqual([id('SW1'), id('SW-QUIET')]);
    expect((t.edges[0]!.data as LinkData).label).toBe('From MAC table');
    // Found again, it is the same cable.
    const again = buildTopology(src, 'p', { attached: [{ device: silent, host: 'SW1' }], existingNodes: t.nodes, existingEdges: t.edges });
    expect(again.edges).toEqual([]);
  });
});

describe('a gateway or a virtual router is not named after a registry', () => {
  it('labels the next hop as the gateway and a virtual-router address as one, never as a maker\'s device', () => {
    const seen = [
      // The default route's next hop, answering from a VRRP address.
      attached('00:00:5e:00:01:2a', 'wan2', { address: '203.0.113.1', vendor: 'ICANN, IANA Department', portPopulation: 2 }),
      // A virtual router inside, which is nobody's default route here.
      attached('00:00:5e:00:01:0a', 'lan', { address: '192.0.2.254', vendor: 'ICANN, IANA Department', portPopulation: 0 }),
      // An address beyond the gateway, recorded with no interface at all.
      attached('02:5e:00:00:04:01', '', { address: '198.51.100.77', vendor: 'Example Devices', portPopulation: 0 }),
    ];
    const fw = device('FW1', '192.0.2.1', [], {
      class: 'firewall',
      addresses: [{ ip: '192.0.2.1', interface: 'lan', isManagement: true }, { ip: '203.0.113.9', interface: 'wan2', isManagement: false }],
      defaultNextHop: '203.0.113.1',
      attached: seen,
    });
    const t = buildTopology({ devices: [fw], notVisited: [] }, 'p', { attached: seen.map((d) => ({ device: d, host: 'FW1' })) });
    expect(labels(t)).toEqual(['FW1', 'Gateway on wan2', 'Virtual router (VRRP group 10)']);
    for (const n of t.nodes) {
      const d = n.data as DeviceNodeData;
      expect(`${d.label} ${d.vendor ?? ''} ${d.model ?? ''}`).not.toMatch(/IANA|Example Devices/);
    }
    const gateway = t.nodes.find((n) => (n.data as DeviceNodeData).label === 'Gateway on wan2')!.data as DeviceNodeData;
    expect(gateway.deviceType).toBe('router');
    expect(gateway.notes).toMatch(/VRRP group 42/);
  });
});

describe('a reported estate drawn: each port at its own device', () => {
  // The shape the Dashboard's discovery hands the page: every device lists
  // each link it is on, with its own port as the local one. Invented names.
  const reported = (order: 'switch-first' | 'ap-first') => {
    const core = device('CORE-1', '192.0.2.1', [
      neighbor('AP-EAST', 'Fi1/0/15', 'Port 0', { serial: 'QA-1' }),
      neighbor('AP-WEST', 'Fi1/0/9', 'Port 0', { serial: 'QA-2' }),
      neighbor('ACC-1', 'Te1/1/5', 'Port 49', { serial: 'QS-1' }),
    ], { serial: 'QC-1', reachedBy: 'reported' });
    const aps = [
      device('AP-EAST', '192.0.2.21', [neighbor('CORE-1', 'Port 0', 'Fi1/0/15', { serial: 'QC-1' })], { serial: 'QA-1', class: 'access-point', reachedBy: 'reported' }),
      device('AP-WEST', '192.0.2.22', [neighbor('CORE-1', 'Port 0', 'Fi1/0/9', { serial: 'QC-1' })], { serial: 'QA-2', class: 'access-point', reachedBy: 'reported' }),
      device('ACC-1', '192.0.2.31', [neighbor('CORE-1', 'Port 49', 'Te1/1/5', { serial: 'QC-1' })], { serial: 'QS-1', reachedBy: 'reported' }),
    ];
    return order === 'switch-first' ? [core, ...aps] : [...aps, core];
  };

  for (const order of ['switch-first', 'ap-first'] as const) {
    it(`listed ${order}, every link's port labels sit with the device that owns them`, () => {
      const t = buildTopology({ devices: reported(order), notVisited: [] }, 'p');
      const name = (id: string) => (t.nodes.find((n) => n.id === id)!.data as DeviceNodeData).label;
      const ports = new Map<string, string>();
      for (const e of t.edges) {
        const d = e.data as LinkData;
        ports.set(`${name(e.source)}:${d.sourcePortLabel}`, name(e.target));
        ports.set(`${name(e.target)}:${d.targetPortLabel}`, name(e.source));
      }
      expect(t.edges).toHaveLength(3);
      expect(ports.get('CORE-1:Fi1/0/15')).toBe('AP-EAST');
      expect(ports.get('AP-EAST:Port 0')).toBe('CORE-1');
      expect(ports.get('CORE-1:Fi1/0/9')).toBe('AP-WEST');
      expect(ports.get('AP-WEST:Port 0')).toBe('CORE-1');
      expect(ports.get('CORE-1:Te1/1/5')).toBe('ACC-1');
      expect(ports.get('ACC-1:Port 49')).toBe('CORE-1');
    });
  }
});

describe('what Inventory shows of a device a run read', () => {
  const port = (p: string) => ({ port: p, description: '', status: 'connected', vlan: '1', duplex: '', speed: '', media: '' });
  const rowOf = (nodes: { id: string; type: string; position: { x: number; y: number }; data: unknown }[], label: string) =>
    inventoryRows({ pages: [{ id: 'pg', name: 'Page 1', nodes, edges: [] } as never] }, [], '2026-01-01').find((r) => r.label === label)!;

  it('carries the run time, the vendor of its platform and the address it was dialled on, though no table came back', () => {
    // Reached through a port forwarded on this machine, as a jump host's
    // tunnel is: the address dialled is a loopback one, and it is still
    // where the device answers.
    const acc = device('ACC-1', '127.0.0.1', [], { platform: 'C9200-48P', serial: 'FAKE0000A01', vendor: 'Cisco' });
    const t = buildTopology({ devices: [acc], notVisited: [] }, 'p', { collectedAt: 7 });
    const row = rowOf(t.nodes, 'ACC-1');
    expect(row.lastRead).toBe(7);
    expect(row.vendor).toBe('Cisco');
    expect(row.address).toBe('127.0.0.1');
  });

  it('fills them on a device an earlier run drew without them, and keeps the tables a reading with none leaves', () => {
    const first = buildTopology({ devices: [device('ACC-1', '192.0.2.21', [], { platform: 'C9200-48P', ports: [port('Gi1/0/1')] })], notVisited: [] }, 'p', { collectedAt: 5 });
    const drawn = first.nodes.map((n) => ({ ...n, data: { ...(n.data as DeviceNodeData), addresses: [] } })) as typeof first.nodes;
    const again = buildTopology({ devices: [device('ACC-1', '192.0.2.21', [], { platform: 'C9200-48P', vendor: 'Cisco' })], notVisited: [] }, 'p', { existingNodes: drawn, collectedAt: 9 });
    const patch = again.updated.find((u) => u.id === drawn[0]!.id)!.data;
    const after = drawn.map((n) => ({ ...n, data: { ...n.data, ...patch } }));
    const row = rowOf(after, 'ACC-1');
    expect(row.lastRead).toBe(9);
    expect(row.vendor).toBe('Cisco');
    expect(row.address).toBe('192.0.2.21');
    // The ports an earlier run read stay, with the time they were read.
    expect(patch.inventory?.ports).toHaveLength(1);
    expect(patch.inventory?.collectedAt).toBe(5);
  });

  it('writes no maker as the model of a device whose model nothing named', () => {
    const src = { devices: [device('SW-1', '192.0.2.21', [neighbor('7456.3c00.0001', 'Gi1/0/7', 'eth0', { shortName: '7456.3c00.0001', vendor: 'Example Maker', class: 'unknown' })], { platform: null, vendor: 'Example Networks' })], notVisited: [] };
    const t = buildTopology(src, 'p', { collectedAt: 7 });
    for (const n of t.nodes) expect((n.data as DeviceNodeData).model, String((n.data as DeviceNodeData).label)).toBeUndefined();
    const drawn = t.nodes.find((n) => (n.data as DeviceNodeData).hostname === 'SW-1')!;
    expect((drawn.data as DeviceNodeData).vendor).toBe('Example Networks');
    // One drawn with its maker as the model by an earlier version loses it
    // when it is read again; a model somebody typed stays.
    const again = (model: string) => buildTopology(src, 'p', { existingNodes: [{ ...drawn, data: { ...drawn.data, model } }] as never, collectedAt: 9 }).updated.find((u) => u.id === drawn.id)?.data ?? {};
    expect(again('Example Networks')).toHaveProperty('model', undefined);
    expect(again('Model 9')).not.toHaveProperty('model');
  });

  it("takes away a neighbour's whole description that an earlier version wrote as the model", () => {
    const src = { devices: [device('SW-1', '192.0.2.21', [neighbor('srv-1', 'Gi1/0/7', 'eth0', { class: 'server', platform: null })])], notVisited: [] };
    const drawn = buildTopology(src, 'p', { collectedAt: 7 }).nodes.find((n) => (n.data as DeviceNodeData).label === 'srv-1')!;
    // An earlier version kept the words of the report beside the model.
    const again = (model: string, detail = '') => buildTopology(src, 'p', {
      existingNodes: [{ ...drawn, data: { ...drawn.data, model, evidence: { platform: { source: 'neighbour-report', detail } } } }] as never, collectedAt: 9,
    }).updated.find((u) => u.id === drawn.id)?.data ?? {};
    for (const said of [
      'Debian GNU/Linux 12 (bookworm) Linux 6.1.0-18-amd64 #1 SMP PREEMPT_DYNAMIC',
      'HPE Comware Platform Software, Software Version 7.1.070, Release 6710',
      'Smart managed switch, LLDP only',
      'IP camera',
    ]) expect(again(said, said), said).toHaveProperty('model', undefined);
    // A model a neighbour named stays, and so does one somebody typed.
    expect(again('C9300-48P', 'C9300-48P')).not.toHaveProperty('model');
    expect(again('Lobby camera', 'IP camera')).not.toHaveProperty('model');
  });

  it('names the maker a neighbour itself names, and gives what is said to be wireless its role', () => {
    const t = buildTopology({ devices: [device('SW-1', '192.0.2.1', [
      neighbor('AP-1', 'Gi1/0/1', 'Gi0', { platform: 'C9120AXI-B', class: 'access-point' }),
      neighbor('ACC-9', 'Gi1/0/2', 'ge-0/0/0', { platform: 'ex2300-48p', class: 'switch' }),
    ])], notVisited: [] }, 'p', { collectedAt: 7 });
    expect(rowOf(t.nodes, 'AP-1').vendor).toBe('Cisco');
    expect(rowOf(t.nodes, 'ACC-9').vendor).toBe('Juniper');
    const role = (name: string) => (t.nodes.find((n) => n.data.label === name)!.data as DeviceNodeData).role;
    expect(role('AP-1')).toBe('Wireless');
  });

  it('names no vendor for a device only a neighbour reported', () => {
    const t = buildTopology({ devices: [device('CORE-1', '192.0.2.1', [neighbor('ACC-9', 'Gi1/0/1', 'Gi0/1', { vendor: 'Example Maker' })])], notVisited: [] }, 'p', { collectedAt: 7 });
    const row = rowOf(t.nodes, 'ACC-9');
    expect(row.vendor).toBe('');
    expect(row.lastRead).toBeNull();
  });
});
