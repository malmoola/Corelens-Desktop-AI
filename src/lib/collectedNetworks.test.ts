import { describe, expect, it } from 'vitest';

import { crawlFindings, drawnCables } from './crawlFindings';
import type { CrawledDevice } from './ipc';
import { anyOverlap, segmentHits } from './layoutPieces';
import { arrangePage, footprintsOf, layoutLinks as layoutLinksOf } from './layoutScope';
import { linesDrawn } from './linesDrawn';
import { linkStyleDefaults } from './linkDefaults';
import { canvasShapeOf, layoutLinks } from './linkLayout';
import { linkReach } from './linkPath';
import { linksThrough } from './linksThrough';
import { inferRoles } from './roles';
import { readText } from './sourceText.fixture';
import { tierLayout } from './tierLayout';
import { buildTopology } from './topology';
import type { TopoEdge } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

/**
 * Every simulated network as a collection hands it to the page: among them
 * the campus (two cores, two distribution switches, three access switches,
 * all one vendor), the multivendor campus (one core with an access or
 * aggregation switch of each of six vendors and a wireless controller), the
 * mixed office (a core, two access switches, a provider-edge router, an
 * SD-WAN edge and a wireless controller) and the fabric (two spines, three
 * leaves), and the campus once more with one uplink nothing blocks.
 *
 * The file is written by the simulator's own tests from what the catalog
 * reads and the topology builder builds, so what is tested here is what a
 * run of the default engine really gives the findings and the roles. Each
 * device is whole but for its bulk: a routing table is one route of each
 * protocol, a port list the ports that are up, and the VLAN list and the
 * error counters are out.
 */
const networks = JSON.parse(readText(new URL('./fixtures/collected-networks.json', import.meta.url))) as Record<string, CrawledDevice[]>;
const network = (name: string): CrawledDevice[] => {
  const devices = networks[name];
  if (!devices) throw new Error(`no ${name} in the fixture`);
  return devices;
};

const findings = (name: string) => crawlFindings({ devices: network(name) });
const of = (name: string, kind: string) => findings(name).filter((f) => f.kind === kind).map((f) => f.message);
const kinds = (name: string) => findings(name).map((f) => f.kind);

describe('the findings of a collected network', () => {
  it('reads a redundant uplink spanning tree blocks as blocked, and its ring as no loop', () => {
    expect(of('campus', 'loop')).toEqual([]);
    expect(of('campus', 'blocked').sort()).toEqual([
      'ACC-1 Te1/1/3 – DIST-2 Twe1/0/1 is blocked by spanning tree: a redundant path, not carrying traffic.',
      'ACC-2 Te1/1/3 – DIST-2 Twe1/0/2 is blocked by spanning tree: a redundant path, not carrying traffic.',
      'ACC-3 Te1/1/3 – DIST-2 Twe1/0/3 is blocked by spanning tree: a redundant path, not carrying traffic.',
    ]);
  });

  it('names the VLANs of a port that is blocked in some and is the way to the root in another', () => {
    const lostAVlan = JSON.parse(readText(new URL('./fixtures/campus-trunk-lost-a-vlan.json', import.meta.url))) as CrawledDevice[];
    const blocked = crawlFindings({ devices: lostAVlan }).filter((f) => f.kind === 'blocked').map((f) => f.message).sort();
    expect(blocked).toHaveLength(3);
    // VLAN 30 left the first uplink's trunk, and comes in by the second.
    expect(blocked[2]).toBe('ACC-3 Te1/1/3 – DIST-2 Twe1/0/3 is blocked by spanning tree in VLANs 10, 20, 99. It forwards VLAN 30, so it is in use.');
    expect(blocked[0]).toBe('ACC-1 Te1/1/3 – DIST-2 Twe1/0/1 is blocked by spanning tree: a redundant path, not carrying traffic.');
  });

  it('reads another vendor\'s alternate port the same', () => {
    expect(of('multivendor-campus', 'loop')).toEqual([]);
    expect(of('multivendor-campus', 'blocked')).toEqual([
      'CW-ACC-1 Ten-GigabitEthernet1/0/50 – CW-CORE-1 Ten-GigabitEthernet1/0/2 is blocked by spanning tree: a redundant path, not carrying traffic.',
    ]);
  });

  it('finds nothing else wrong with three healthy networks', () => {
    // A switch's own port to its processor is up and carries VLANs like a
    // trunk; no neighbour is ever on it, and it is no unidentified trunk.
    expect(kinds('campus')).toEqual(['blocked', 'blocked', 'blocked']);
    expect(kinds('multivendor-campus')).toEqual(['blocked']);
    expect(kinds('office-mixed')).toEqual([]);
  });
});

describe('loops, over every simulated network', () => {
  it('finds none where there is none', () => {
    const looped = Object.keys(networks).filter((n) => kinds(n).includes('loop'));
    expect(looped).toEqual(['campus-with-a-loop']);
  });

  it('finds the one there is, by its cables', () => {
    const f = findings('campus-with-a-loop').filter((x) => x.kind === 'loop');
    expect(f.map((x) => [...x.devices].sort())).toEqual([['ACC-1', 'DIST-1', 'DIST-2']]);
    expect(f[0]!.message).toContain('ACC-1 Te1/1/3 – DIST-2 Twe1/0/1');
    expect(f[0]!.message).toContain('ACC-1 Po1 – DIST-1 Po11');
    expect(f[0]!.message).toContain('Every port on it forwards in VLANs 10, 20, 30, 99.');
  });

  it('says of a ring whose spanning tree was not read that it was not read', () => {
    // One Cisco and two Juniper switches in a ring, none of which gave a spanning tree.
    const unread = Object.keys(networks).filter((n) => kinds(n).includes('loop-unread'));
    expect(unread).toEqual(['access-junos']);
    const f = findings('access-junos').filter((x) => x.kind === 'loop-unread');
    expect(f.map((x) => [x.severity, [...x.devices].sort()])).toEqual([['info', ['ACC-J1', 'ACC-J2', 'DIST-1']]]);
  });

  it('concludes no loop from a run stopped before spanning tree was read', () => {
    const cut = (d: CrawledDevice): CrawledDevice => ({ ...d, spanningTree: [], incomplete: { reason: 'stopped', notRead: ['spanning tree'] } });
    for (const name of Object.keys(networks)) {
      const devices = network(name);
      expect(crawlFindings({ devices: devices.map(cut) }).map((f) => f.kind), name).not.toContain('loop');
      // Nor where any one of the devices was read no further.
      if (name === 'campus-with-a-loop') continue;
      devices.forEach((_, i) => expect(crawlFindings({ devices: devices.map((d, k) => (k === i ? cut(d) : d)) }).map((f) => f.kind), name).not.toContain('loop'));
    }
    const stopped = crawlFindings({ devices: network('campus').map(cut) });
    expect(stopped.map((f) => f.kind)).toEqual(['loop-unread']);
    // The cores' cables are routed, and are in no ring that bridges.
    expect([...stopped[0]!.devices].sort()).toEqual(['ACC-1', 'ACC-2', 'ACC-3', 'DIST-1', 'DIST-2']);
  });
});

describe('a collected network, drawn and opened again', () => {
  it('finds nothing missing among the links the discovery drew itself', () => {
    const others: Record<string, number> = {};
    for (const name of Object.keys(networks)) {
      const devices = network(name);
      const built = buildTopology({ devices, notVisited: [] }, 'p', { views: { physical: 'physical', logical: 'logical' } });
      const drawn = drawnCables(built.nodes, built.edges);
      others[name] = built.edges.length - drawn.length;
      expect(crawlFindings({ devices }, drawn).filter((f) => f.kind === 'not-seen'), name).toEqual([]);
    }
    // The fabric draws its three tunnels, and the branch its layer-3 hops.
    expect(others.fabric).toBeGreaterThanOrEqual(3);
    expect(others['branch-fortigate']).toBeGreaterThan(0);
  });
});

const roles = (name: string) => {
  const inferred = inferRoles(network(name));
  return Object.fromEntries(network(name).map((d) => [d.hostname, inferred.get(d.hostname.toLowerCase())?.role ?? null]));
};

/** How far down each device stands once the page is arranged by layer. */
const rowsOf = (devices: CrawledDevice[]) => {
  const built = buildTopology({ devices, notVisited: [] }, 'p');
  const { placed } = arrangePage(built.nodes, built.edges, tierLayout);
  return (name: string) => placed.get(built.nodes.find((n) => (n.data as DeviceNodeData).label === name)!.id)!.y;
};

describe('the roles of a collected network', () => {
  it('finds the three tiers of a campus', () => {
    expect(roles('campus')).toEqual({
      'CORE-1': 'core', 'CORE-2': 'core', 'DIST-1': 'distribution', 'DIST-2': 'distribution', 'ACC-1': 'access', 'ACC-2': 'access', 'ACC-3': 'access',
    });
    const why = inferRoles(network('campus'));
    expect(why.get('core-2')!.reasons).toEqual([
      'its own default route leaves the network for a provider (203.0.113.5)', 'learns routes from a routing protocol', '2 switches below it (DIST-1, DIST-2)',
    ]);
    expect(why.get('dist-1')!.reasons).toEqual(['below CORE-1, CORE-2, with 3 switches below it (ACC-1, ACC-2, ACC-3)']);
    // The cores' management ports are plugged into this one, which puts
    // it no higher than the other two.
    expect(why.get('acc-1')!.reasons).toEqual(['6 access ports up', 'below DIST-2, DIST-1, with no switch below it']);
  });

  it('finds the core of a campus of six vendors and what hangs off it', () => {
    expect(roles('multivendor-campus')).toEqual({
      'CW-CORE-1': 'core', 'CW-ACC-1': 'access', 'EXOS-ACC-1': 'access', 'FSW-1': 'access', 'ICX-ACC-1': 'access',
      // The core's default route goes to it, and nothing else hangs on it:
      // it is beside the core, not above it, and its name says the rest.
      'HW-AGG-1': 'distribution',
      'MC-1': 'wireless',
    });
  });

  it('finds the core of an office and its two access switches', () => {
    expect(roles('office-mixed')).toEqual({
      'CX-CORE-1': 'core', 'SW-ACC-1': 'access', 'SG-ACC-2': 'access', 'VEDGE-1': 'edge', 'XR-PE-1': 'edge', 'WLC-1': 'wireless',
      // The controller's list of its clients puts a host behind each.
      'AP-FLOOR1': 'wireless', 'AP-FLOOR2': 'wireless',
    });
    expect(inferRoles(network('office-mixed')).get('cx-core-1')!.reasons).toEqual(['cabled to a firewall or a router (VEDGE-1)', '2 switches below it (SW-ACC-1, SG-ACC-2)']);
  });

  it('finds the spines and the leaves of a fabric, and stands the spines over all of them', () => {
    expect(roles('fabric')).toEqual({ 'SPINE-1': 'core', 'SPINE-2': 'core', 'LEAF-1': 'access', 'LEAF-2': 'access', 'LEAF-3': 'access' });
    const why = inferRoles(network('fabric'));
    expect(why.get('spine-1')!.reasons).toEqual(['a spine of a fabric, with 3 leaves on it (LEAF-1, LEAF-2, LEAF-3)']);
    expect(why.get('leaf-3')!.reasons).toEqual(['a leaf of a fabric, on 2 spines (SPINE-1, SPINE-2)', 'one end of VXLAN tunnels']);
    // By the cabling alone it is the same fabric.
    const untold = network('fabric').map((d) => ({ ...d, tunnels: [] }));
    expect([...inferRoles(untold)].map(([k, v]) => `${k} ${v.role}`).sort()).toEqual([...why].map(([k, v]) => `${k} ${v.role}`).sort());

    const built = buildTopology({ devices: network('fabric'), notVisited: [] }, 'p');
    const { placed } = arrangePage(built.nodes, built.edges, tierLayout);
    const row = (name: string) => placed.get(built.nodes.find((n) => (n.data as DeviceNodeData).label === name)!.id)!.y;
    expect(row('SPINE-1')).toBe(row('SPINE-2'));
    expect(new Set(['LEAF-1', 'LEAF-2', 'LEAF-3'].map(row)).size).toBe(1);
    expect(row('SPINE-1')).toBeLessThan(row('LEAF-1'));
  });

  // A leaf whose default route names the spine by its link-local address, and
  // whose management port is plugged into the branch router, was the core;
  // the spine was under it, and the other half of its pair under both.
  it('finds a spine and both its leaves, whatever a leaf is plugged into beside it', () => {
    const devices = network('edge-and-rack');
    const roles = inferRoles(devices);
    const role = (name: string) => roles.get(name)?.role;
    expect([role('sonic-spine1'), role('cl-leaf1'), role('nv-leaf2'), role('cl-leaf1b')]).toEqual(['core', 'access', 'access', 'access']);
    expect(roles.get('cl-leaf1b')!.reasons.join('; ')).toContain('sonic-spine1');
  });

  // Nothing of the spine was read but its version: the leaf's root port says
  // which of the two is above.
  it('stands a rack\'s servers under their switch, and the switch under the one its root port leads to', () => {
    const devices = network('datacenter-rack');
    const roles = inferRoles(devices);
    expect([roles.get('os10-1')?.role, roles.get('onyx-1')?.role]).toEqual(['core', 'access']);
    const row = rowsOf(devices);
    expect(row('ONYX-1')).toBeGreaterThan(row('OS10-1'));
    expect(row('pve-1')).toBeGreaterThan(row('ONYX-1'));
  });

  // The leaf whose management port is plugged into the branch router hung
  // the spine under the other leaf, and stood itself under that router.
  it('arranged by layer, a small rack stands its spine over both leaves, whatever a leaf\'s management port is plugged into', () => {
    const built = buildTopology({ devices: network('edge-and-rack'), notVisited: [] }, 'p', { views: { physical: 'physical', logical: 'logical' } });
    const at = (name: string) => built.nodes.find((n) => (n.data as DeviceNodeData).label === name)!;
    expect((at('cl-leaf1').data as DeviceNodeData).role).toBe('Access');
    expect((at('nv-leaf2').data as DeviceNodeData).role).toBe('Access');
    const { placed } = arrangePage(built.nodes, built.edges, tierLayout);
    for (const y of [(l: string) => at(l).position.y, (l: string) => placed.get(at(l).id)!.y]) {
      expect(y('sonic-spine1')).toBeLessThan(y('cl-leaf1'));
      expect(y('cl-leaf1')).toBe(y('nv-leaf2'));
      expect(y('cl-leaf1b')).toBe(y('cl-leaf1'));
    }
  });

  it('arranged by layer, a rack\'s servers stand under their switch, the one nothing is linked to as well', () => {
    const built = buildTopology({ devices: network('datacenter-rack'), notVisited: [] }, 'p', { views: { physical: 'physical', logical: 'logical' } });
    const at = (name: string) => built.nodes.find((n) => (n.data as DeviceNodeData).label === name)!;
    const { placed } = arrangePage(built.nodes, built.edges, tierLayout);
    for (const y of [(l: string) => at(l).position.y, (l: string) => placed.get(at(l).id)!.y]) {
      expect(y('OS10-1')).toBeLessThan(y('ONYX-1'));
      expect(y('pve-1')).toBeGreaterThan(y('ONYX-1'));
      expect(y('lnx-1')).toBeGreaterThan(y('ONYX-1'));
    }
  });

  it('draws each switch as what it is, and the layers follow', () => {
    const built = buildTopology({ devices: network('campus'), notVisited: [] }, 'p');
    const drawn = new Map(built.nodes.map((n) => [(n.data as DeviceNodeData).label, n]));
    const type = (name: string) => (drawn.get(name)!.data as DeviceNodeData).deviceType;
    expect(['CORE-1', 'CORE-2', 'DIST-1', 'DIST-2', 'ACC-1', 'ACC-2', 'ACC-3'].map(type)).toEqual([
      'core-switch', 'core-switch', 'distribution-switch', 'distribution-switch', 'access-switch', 'access-switch', 'access-switch',
    ]);
    expect((drawn.get('ACC-2')!.data as DeviceNodeData).role).toBe('Access');
    expect((drawn.get('DIST-1')!.data as DeviceNodeData).role).toBe('Distribution');
    // Arranged by layer: the cores in one row, the distribution switches
    // in a row below it, the access switches in a row below that.
    const { placed } = arrangePage(built.nodes, built.edges, tierLayout);
    const row = (name: string) => placed.get(drawn.get(name)!.id)!.y;
    expect(new Set(['CORE-1', 'CORE-2'].map(row)).size).toBe(1);
    expect(new Set(['DIST-1', 'DIST-2'].map(row)).size).toBe(1);
    expect(new Set(['ACC-1', 'ACC-2', 'ACC-3'].map(row)).size).toBe(1);
    expect(row('CORE-1')).toBeLessThan(row('DIST-1'));
    expect(row('DIST-1')).toBeLessThan(row('ACC-1'));
  });

  it.each(['campus', 'multivendor-campus', 'office-mixed'])('%s, as the discovery draws it and arranged by layer after: no link through a device', (name) => {
    const built = buildTopology({ devices: network(name), notVisited: [] }, 'p');
    const through = (nodes: typeof built.nodes) => {
      const feet = footprintsOf(nodes, built.edges);
      const label = new Map(nodes.map((n) => [n.id, (n.data as DeviceNodeData).label]));
      const over: string[] = [];
      linksThrough(nodes.map((n) => ({ id: n.id, ...n.position, foot: feet.get(n.id)! })), built.edges, (a, b, by) => over.push(`${label.get(a)}-${label.get(b)} over ${label.get(by)}`));
      expect(anyOverlap(nodes.map((n) => ({ at: n.position, foot: feet.get(n.id)! })))).toBe(false);
      return over;
    };
    expect(through(built.nodes)).toEqual([]);
    // Nor through its symbol as the page draws the links, corners and all.
    const drawn = layoutLinks(built.nodes, built.edges, { shapeOf: canvasShapeOf('glyph') });
    const on: string[] = [];
    for (const e of built.edges) {
      const data = e.data as LinkData;
      const points = linkReach(data.pathType, drawn.get(e.id)!, data.waypoints ?? [], data.curvature);
      for (const n of built.nodes) {
        if (n.id === e.source || n.id === e.target) continue;
        const box = { x: n.position.x + 3, y: n.position.y + 3, w: n.width! - 6, h: n.height! - 6 };
        if (points.some((p, i) => i > 0 && segmentHits(points[i - 1]!.x, points[i - 1]!.y, p.x, p.y, box))) on.push(`${e.source}-${e.target} over ${(n.data as DeviceNodeData).label}`);
      }
    }
    expect(on).toEqual([]);
    // On the page they are in its link style, curves unless it says other:
    // no curve through a device either, and the button moves nothing.
    const styled = built.edges.map((e) => ({ ...e, data: { ...linkStyleDefaults(undefined), ...e.data } }) as TopoEdge);
    const links = layoutLinksOf(built.nodes, styled);
    const feet = footprintsOf(built.nodes, styled);
    const devices = built.nodes.map((n) => ({ id: n.id, ...n.position, foot: feet.get(n.id)! }));
    const curved: string[] = [];
    linksThrough(devices, links, (a, b, by) => curved.push(`${a}-${b} over ${by}`), linesDrawn(devices, links, 'glyph'));
    expect(curved).toEqual([]);
    expect(arrangePage(built.nodes, styled, tierLayout).moved.size).toBe(0);
    const { placed } = arrangePage(built.nodes, built.edges, tierLayout);
    expect(through(built.nodes.map((n) => ({ ...n, position: placed.get(n.id) ?? n.position })))).toEqual([]);
  });

  it.each(['bezier', 'smoothstep', 'straight'] as const)('the branch, with the routes it was found to use: its router beside the firewalls\u2019 cables to the switch, %s', (pathType) => {
    const built = buildTopology({ devices: network('branch-fortigate'), notVisited: [] }, 'p', { views: { physical: 'physical', logical: 'logical' }, linkPath: pathType });
    const styled = built.edges.map((e) => ({ ...e, data: { ...e.data, pathType } }) as TopoEdge);
    const at = (label: string) => built.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.position;
    const links = layoutLinksOf(built.nodes, styled);
    const feet = footprintsOf(built.nodes, styled);
    const devices = built.nodes.map((n) => ({ id: n.id, ...n.position, foot: feet.get(n.id)! }));
    const name = new Map(built.nodes.map((n) => [n.id, (n.data as DeviceNodeData).label]));
    const over: string[] = [];
    linksThrough(devices, links, (a, b, by) => over.push(`${name.get(a)}-${name.get(b)} over ${name.get(by)}`), linesDrawn(devices, links, 'glyph'));
    expect(over).toEqual([]);
    expect(Math.abs(at('BR-RTR-1').x - at('BR-SW-1').x)).toBeGreaterThan(76);
    expect(arrangePage(built.nodes, styled, tierLayout).moved.size).toBe(0);
  });

  it('the mixed office, whose provider edge has a route of its own to the networks behind the branch router: the provider edge under the way out, over that router', () => {
    const devices = network('office-mixed').map((d) => (d.hostname === 'XR-PE-1' ? { ...d, routes: [...(d.routes ?? []), { protocol: 'S', prefix: '10.61.0.0/16', nextHops: [network('office-mixed').find((v) => v.hostname === 'VEDGE-1')!.address] }] } as CrawledDevice : d));
    const built = buildTopology({ devices, notVisited: [] }, 'p', { views: { physical: 'physical', logical: 'logical' } });
    const at = (label: string) => built.nodes.find((n) => (n.data as DeviceNodeData).label === label)!;
    expect(built.edges.some((e) => (e.data as LinkData).layer3 && e.source === at('XR-PE-1').id && e.target === at('VEDGE-1').id), 'the route is drawn').toBe(true);
    const order = ['198.51.100.1', 'XR-PE-1', 'VEDGE-1', 'CX-CORE-1'];
    const placed = arrangePage(built.nodes, built.edges, tierLayout).placed;
    for (const y of [(l: string) => at(l).position.y, (l: string) => placed.get(at(l).id)!.y]) expect([...order].sort((a, b) => y(a) - y(b))).toEqual(order);
  });
});
