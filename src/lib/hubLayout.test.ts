/**
 * Hub and spoke, held to its rules on the nine invented topologies: the
 * hub in the middle, its branches round it, nothing on anything else, no
 * link through a device that is not one of its ends, what is locked left
 * alone, the same picture twice.
 */
import { describe, expect, it } from 'vitest';

import { hubLayout } from './hubLayout';
import { fittedAt, measured, overAsDrawn, sectionsOf } from './layoutChecks.fixture';
import { LAYOUT_FIXTURES, campusOf, estate, hall, type LayoutFixture } from './layoutFixtures';
import { arrangePage, footprintsOf, type Arranged } from './layoutScope';
import { countCrossings } from './linkCrossings';
import { linksThrough } from './linksThrough';
import { tierLayout } from './tierLayout';
import type { TopoEdge, TopoNode } from '../state/store';
import { within } from './withinTime.fixture';

const byKey = new Map(LAYOUT_FIXTURES.map((build) => [build().key, build] as const));
const fixture = (key: string): LayoutFixture => byKey.get(key)!();

/**
 * The most each page may come to, and the most links that may cross or run
 * through a device that is not one of their ends: `drawn` counts every such
 * link, by the symbol or by the name, drawn straight and drawn as a curve.
 *
 * What hangs off a pair stands on one arc however many there are, let out
 * until they fit and every link has a clear way, where it used to stand on
 * as many arcs of ten as it took, with the links to the outer ones running
 * through the inner ones (33 on the 74-device campus, 95 on the site of
 * 150). So the pages of many leaves are larger, and the two links of a pair
 * to each of a long row of leaves cross more of each other's: that is what
 * `crossings` counts, and `unit` counts the rest.
 */
const LIMITS: Record<string, { width: number; height: number; crossings: number; unit: number; through: number; foreign: number; drawn: number }> = {
  '1-office': { width: 1050, height: 1050, crossings: 0, unit: 0, through: 0, foreign: 0, drawn: 0 },
  '2-campus': { width: 2900, height: 2950, crossings: 310, unit: 0, through: 0, foreign: 0, drawn: 0 },
  '3-wan': { width: 2200, height: 2350, crossings: 225, unit: 0, through: 0, foreign: 0, drawn: 0 },
  '4-fabric': { width: 2550, height: 3150, crossings: 570, unit: 0, through: 0, foreign: 0, drawn: 0 },
  // Ninety-four devices with names of the full width on one pair, over it
  // and under it. On one arc, with every link clear of every name, that was
  // 13,100 by 14,700 and shown at 4.7 %. On several, each link clear of every
  // symbol where the page draws it (the test below) and let pass behind a
  // name, it is less than half as wide; what is counted here is the straight
  // line and a curve from the middle of each device, which it is not drawn as.
  '5-site': { width: 6400, height: 6600, crossings: 950, unit: 0, through: 20, foreign: 8, drawn: 140 },
  // Three trunks between the sites' cores run past the other of a pair.
  '6-sites': { width: 6300, height: 2700, crossings: 340, unit: 3, through: 0, foreign: 3, drawn: 6 },
  '7-ring': { width: 1450, height: 1450, crossings: 4, unit: 4, through: 0, foreign: 0, drawn: 1 },
  // An access switch that is locked stands in the way of the fan it is
  // part of, and one server of a section in the way of the cores' links.
  '8-locked': { width: 1330, height: 1400, crossings: 31, unit: 0, through: 3, foreign: 2, drawn: 8 },
};

/** Sites of one router and five access switches each, one block a site;
 *  or, uneven, of one to nine, so that no two runs of sites are alike in
 *  width. */
function sitesPage(sites: number, uneven = false) {
  const nodes: TopoNode[] = [];
  const edges: TopoEdge[] = [];
  for (let k = 1; k <= sites; k += 1) {
    const site = `Site ${k}`;
    nodes.push({ id: `s${k}-rtr`, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: `S${k}-RTR`, deviceType: 'router', site, tags: [], addresses: [] } } as unknown as TopoNode);
    for (let a = 1; a <= (uneven ? 1 + ((k * 7) % 9) : 5); a += 1) {
      nodes.push({ id: `s${k}-sw-${a}`, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: uneven ? `S${k}-ACCESS-${'W'.repeat(k % 11)}-${a}` : `S${k}-SW-${a}`, deviceType: 'access-switch', site, tags: [], addresses: [] } } as unknown as TopoNode);
      edges.push({ id: `s${k}-${a}`, source: `s${k}-rtr`, target: `s${k}-sw-${a}`, data: {} } as unknown as TopoEdge);
    }
  }
  const t0 = performance.now();
  const done = arrangePage(nodes, edges, hubLayout);
  const took = performance.now() - t0;
  const at = (id: string) => done.placed.get(id)!;
  const xs = nodes.map((n) => at(n.id).x);
  const ys = nodes.map((n) => at(n.id).y);
  const hubs = new Set(Array.from({ length: sites }, (_, k) => Math.round(at(`s${k + 1}-rtr`).y / 50)));
  return { aspect: (Math.max(...xs) - Math.min(...xs) + 76) / (Math.max(...ys) - Math.min(...ys) + 76), rows: hubs.size, took };
}

/** The links that run through a device not one of their ends, straight and
 *  as curves. */
function overDevices(edges: readonly TopoEdge[], done: Arranged): string[] {
  const devices = done.devices.map((d) => ({ id: d.id, ...(done.placed.get(d.id) ?? { x: d.x, y: d.y }), foot: d.foot }));
  const out: string[] = [];
  for (const drawn of ['straight', 'curved'] as const) linksThrough(devices, edges, (a, b, by) => out.push(`${drawn} ${a}-${b} over ${by}`), drawn);
  return out;
}

describe('Hub and spoke on the nine topologies', () => {
  for (const [key, limit] of Object.entries(LIMITS)) {
    it(`${key}: nothing on anything else, pairs side by side, within its size`, () => {
      const { report: r, done } = measured(fixture(key), hubLayout);
      expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice], r.sample.join(' | ')).toEqual([0, 0, 0]);
      expect(r.pairsSideBySide).toBe(r.pairs);
      expect(r.fixedMoved).toBe(0);
      expect(r.width).toBeLessThanOrEqual(limit.width);
      expect(r.height).toBeLessThanOrEqual(limit.height);
      expect(r.crossings).toBeLessThanOrEqual(limit.crossings);
      expect(r.unitCrossings).toBeLessThanOrEqual(limit.unit);
      expect(r.throughInBlock).toBeLessThanOrEqual(limit.through);
      expect(r.throughForeign).toBeLessThanOrEqual(limit.foreign);
      expect(overDevices(fixture(key).edges as TopoEdge[], done).length, overDevices(fixture(key).edges as TopoEdge[], done).join(' | ')).toBeLessThanOrEqual(limit.drawn);
      for (const [, p] of done.placed) expect(Number.isInteger(p.x) && Number.isInteger(p.y)).toBe(true);
    });

    it(`${key}: the same picture twice, and nothing moved the second time`, () => {
      const f = fixture(key);
      const first = measured(f, hubLayout);
      expect(first.done.moved.size).toBeGreaterThan(0);
      expect([...measured(fixture(key), hubLayout).done.placed]).toEqual([...first.done.placed]);
      expect(arrangePage(first.after, f.edges as TopoEdge[], hubLayout).moved.size).toBe(0);
      expect(sectionsOf(first.after)).toEqual(sectionsOf(f.nodes as TopoNode[]));
    });
  }

  // What Fit shows each at in a window of 1440 by 900, and the links through
  // the symbol of a device where the canvas draws them. On one arc round each
  // hub the site came to 4.7 %, the hall to 3.3 % and the estate to 0.6 %,
  // which is less than the smallest zoom there is: it could not be seen whole.
  it.each([
    ['5-site', () => fixture('5-site'), 'bezier', 10, 0],
    ['5-site', () => fixture('5-site'), 'smoothstep', 9.5, 0],
    ['5-site', () => fixture('5-site'), 'straight', 9, 0],
    ['10-estate', estate, 'bezier', 1.7, 20],
    ['10-estate', estate, 'smoothstep', 1.6, 20],
    ['11-hall', hall, 'bezier', 5, 0],
    ['11-hall', hall, 'straight', 5, 6],
  ] as const)('shows %s as large as its links let it be: %s', (_key, build, pathType, zoom, most) => {
    const f = (build as () => LayoutFixture)();
    for (const e of f.edges) (e.data as { pathType: string }).pathType = pathType;
    const { report: r, done, after } = measured(f, hubLayout);
    expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice], r.sample.join(' | ')).toEqual([0, 0, 0]);
    expect(fittedAt(after)).toBeGreaterThanOrEqual(zoom);
    const { symbols } = overAsDrawn(f, done);
    expect(symbols.length, symbols.join(' | ')).toBeLessThanOrEqual(most);
  }, 30_000);

  it('the WAN: the hub pair in the middle, every branch switch further out than its router, branches in order round the clock', () => {
    const f = fixture('3-wan');
    const { after } = measured(f, hubLayout);
    const mid = (id: string) => {
      const n = after.find((x) => x.id === id)!;
      return { x: n.position.x + 38, y: n.position.y + 38 };
    };
    const hub = { x: (mid('hub-1').x + mid('hub-2').x) / 2, y: (mid('hub-1').y + mid('hub-2').y) / 2 };
    expect(mid('hub-1').y).toBe(mid('hub-2').y);
    const out = (id: string) => Math.hypot(mid(id).x - hub.x, mid(id).y - hub.y);
    // Clockwise from twelve.
    const angle = (id: string) => (Math.atan2(mid(id).x - hub.x, -(mid(id).y - hub.y)) + 2 * Math.PI) % (2 * Math.PI);
    const routers = after.filter((n) => /^br-\d+$/.test(n.id)).map((n) => n.id).sort();
    expect(routers.length).toBeGreaterThan(10);
    for (const r of routers) expect(out(`${r}-sw`), `${r}-sw beyond ${r}`).toBeGreaterThan(out(r));
    const turns = routers.map(angle);
    // One place where the order comes round to twelve again, and no other.
    expect(turns.filter((a, i) => i > 0 && a < turns[i - 1]!).length).toBeLessThanOrEqual(1);
    // Nothing on the pair's own line, to either side of it.
    const AXIS = (18 * Math.PI) / 180;
    for (const r of routers) {
      const a = angle(r);
      expect(Math.abs(a - Math.PI / 2) >= AXIS && Math.abs(a - (3 * Math.PI) / 2) >= AXIS, `${r} beside the pair`).toBe(true);
    }
  });

  it('the ring: the figure Arrange by layer draws', () => {
    expect([...measured(fixture('7-ring'), hubLayout).done.placed].sort()).toEqual([...measured(fixture('7-ring'), tierLayout).done.placed].sort());
  });

  /** A shop floor: a main switch under a firewall and a way out, a chain of
   *  aisle switches, a ring of four on the main switch, a camera switch with
   *  more devices on it than any other, and tills and access points. */
  const shop = () => {
    const nodes: TopoNode[] = [];
    const edges: TopoEdge[] = [];
    const add = (id: string, deviceType: string, on?: string) => {
      nodes.push({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [] } } as unknown as TopoNode);
      if (on) link(on, id);
    };
    const link = (source: string, target: string) => edges.push({ id: `${source}-${target}`, source, target, data: {} } as unknown as TopoEdge);
    add('main', 'core-switch');
    add('fw', 'firewall', 'main');
    add('isp', 'internet', 'fw');
    add('cctv', 'access-switch', 'main');
    for (let i = 1; i <= 14; i += 1) add(`cam-${i}`, 'camera', 'cctv');
    add('aisle-1', 'access-switch', 'main');
    add('aisle-2', 'access-switch', 'aisle-1');
    add('aisle-3', 'access-switch', 'aisle-2');
    for (let i = 1; i <= 3; i += 1) add(`till-${i}`, 'endpoint', `aisle-${i}`);
    for (let i = 1; i <= 4; i += 1) add(`ring-${i}`, 'access-switch');
    link('main', 'ring-1');
    link('ring-1', 'ring-2');
    link('ring-2', 'ring-3');
    link('ring-3', 'ring-4');
    link('ring-4', 'main');
    const done = arrangePage(nodes, edges, hubLayout);
    const mid = (id: string) => ({ x: done.placed.get(id)!.x + 38, y: done.placed.get(id)!.y + 38 });
    const from = (id: string, o = 'main') => Math.hypot(mid(id).x - mid(o).x, mid(id).y - mid(o).y);
    /** Clockwise from twelve, seen from the main switch. */
    const angle = (id: string) => (Math.atan2(mid(id).x - mid('main').x, -(mid(id).y - mid('main').y)) + 2 * Math.PI) % (2 * Math.PI);
    return { nodes, edges, mid, from, angle };
  };

  it('a ring of a few among many is no figure of its own: its switches are branches of the hub', () => {
    const { mid, from } = shop();
    // The main switch is the hub, whatever has more devices plugged into it:
    // everything one hop from it is as far out as everything else one hop
    // from it.
    const first = ['fw', 'cctv', 'aisle-1', 'ring-1', 'ring-4'].map((id) => from(id));
    expect(Math.max(...first) - Math.min(...first)).toBeLessThan(60);
    for (const [near, far] of [['ring-1', 'ring-2'], ['ring-4', 'ring-3'], ['cctv', 'cam-1'], ['aisle-1', 'aisle-2'], ['fw', 'isp']] as const) expect(from(far), `${far} beyond ${near}`).toBeGreaterThan(from(near));
    // Not a circle of the five: its middle is not one the five stand round.
    const five = ['main', 'ring-1', 'ring-2', 'ring-3', 'ring-4'].map(mid);
    const c = { x: five.reduce((s, p) => s + p.x, 0) / 5, y: five.reduce((s, p) => s + p.y, 0) / 5 };
    const r = five.map((p) => Math.hypot(p.x - c.x, p.y - c.y));
    expect(Math.max(...r) / Math.min(...r)).toBeGreaterThan(1.1);
  });

  it('the way out stands at the top, provider over firewall over hub', () => {
    const { mid } = shop();
    expect(mid('isp').y).toBeLessThan(mid('fw').y);
    expect(mid('fw').y).toBeLessThan(mid('main').y);
    expect(Math.abs(mid('fw').x - mid('main').x)).toBeLessThanOrEqual(2);
    expect(Math.abs(mid('isp').x - mid('main').x)).toBeLessThanOrEqual(2);
  });

  it('branches cabled to each other stand side by side, so that the cable does not cross the middle', () => {
    const { angle } = shop();
    // The two ends of the ring, next to each other round the hub.
    const order = ['fw', 'cctv', 'aisle-1', 'ring-1', 'ring-4'].sort((a, b) => angle(a) - angle(b));
    const apart = Math.abs(order.indexOf('ring-1') - order.indexOf('ring-4'));
    expect(Math.min(apart, order.length - apart)).toBe(1);
  });

  /** Small networks, for the rules a fan and a hub are held to. */
  const drawn = (devices: readonly [string, string][], cables: readonly [string, string][]) => {
    const nodes = devices.map(([id, deviceType]) => ({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [] } }) as unknown as TopoNode);
    const edges = cables.map(([source, target]) => ({ id: `${source}-${target}`, source, target, data: {} }) as unknown as TopoEdge);
    const done = arrangePage(nodes, edges, hubLayout);
    const mid = (id: string) => ({ x: done.placed.get(id)!.x + 38, y: done.placed.get(id)!.y + 38 });
    return { done, edges, mid, apart: (a: string, b: string) => Math.hypot(mid(a).x - mid(b).x, mid(a).y - mid(b).y) };
  };

  /** Three buildings of so many access switches on a distribution pair each,
   *  every third with an access point or two of its own. */
  const buildings = (sizes: readonly number[]) => {
    const devices: [string, string][] = [['net', 'internet'], ['core-1', 'core-switch'], ['core-2', 'core-switch']];
    const cables: [string, string][] = [['net', 'core-1'], ['net', 'core-2'], ['core-1', 'core-2']];
    const fans = new Map<string, string[]>();
    sizes.forEach((n, b) => {
      const [p, q] = [`d${b}-1`, `d${b}-2`];
      devices.push([p, 'distribution-switch'], [q, 'distribution-switch']);
      cables.push([p, q], ['core-1', p], ['core-2', p], ['core-1', q], ['core-2', q]);
      for (let i = 1; i <= n; i += 1) {
        const a = `b${b}-sw-${String(i).padStart(2, '0')}`;
        devices.push([a, 'access-switch']);
        cables.push([p, a], [q, a]);
        fans.set(p, [...(fans.get(p) ?? []), a]);
        for (let k = 0; i % 3 === 0 && k < 1 + (i % 2); k += 1) {
          devices.push([`${a}-ap-${k}`, 'access-point']);
          cables.push([a, `${a}-ap-${k}`]);
        }
      }
    });
    return { ...drawn(devices, cables), fans };
  };

  it('keeps what hangs off a pair together: none stands much further from it than the others, and no link runs through a device', () => {
    for (const sizes of [[5, 11, 19], [12, 12, 12, 12], [3, 7, 13], [20, 20]]) {
      const { done, edges, mid, fans } = buildings(sizes);
      for (const [head, kids] of fans) {
        const other = head.replace('-1', '-2');
        const from = { x: (mid(head).x + mid(other).x) / 2, y: (mid(head).y + mid(other).y) / 2 };
        const far = kids.map((k) => Math.hypot(mid(k).x - from.x, mid(k).y - from.y)).sort((a, b) => a - b);
        expect(far[far.length - 1]! / far[Math.floor(far.length / 2)]!, `${head} of ${sizes.join('/')}`).toBeLessThanOrEqual(1.6);
        // All on one side of the pair, left to right in the order of their
        // names or right to left.
        expect(new Set(kids.map((k) => Math.sign(mid(k).y - from.y))).size, `${head} of ${sizes.join('/')}`).toBe(1);
        const steps = kids.slice(1).map((k, i) => Math.sign(mid(k).x - mid(kids[i]!).x));
        expect(new Set(steps).size, `${head} of ${sizes.join('/')}`).toBe(1);
      }
      expect(overDevices(edges, done), sizes.join('/')).toEqual([]);
    }
  });

  it('draws the cameras of one switch on arcs its links reach without passing through another camera', () => {
    for (const n of [8, 14, 24, 40]) {
      const cams = Array.from({ length: n }, (_, i): [string, string] => [`cam-${i + 1}`, 'camera']);
      const { done, edges } = drawn([['main', 'core-switch'], ['up', 'firewall'], ['sw-1', 'access-switch'], ['sw-2', 'access-switch'], ['pc', 'endpoint'], ...cams], [['up', 'main'], ['main', 'sw-1'], ['main', 'sw-2'], ['sw-2', 'pc'], ...cams.map(([c]): [string, string] => ['sw-1', c])]);
      expect(overDevices(edges, done), `${n} cameras`).toEqual([]);
    }
  });

  it('takes the core switch for the hub and not the firewall in front of it, though the firewall has a branch of its own', () => {
    const devices: [string, string][] = [['isp', 'internet'], ['edge', 'router'], ['fw', 'firewall'], ['dmz', 'access-switch'], ['web', 'server'], ['core', 'core-switch']];
    const cables: [string, string][] = [['isp', 'edge'], ['edge', 'fw'], ['fw', 'dmz'], ['dmz', 'web'], ['fw', 'core']];
    for (let i = 0; i < 4; i += 1) {
      devices.push([`acc-${i}`, 'access-switch']);
      cables.push(['core', `acc-${i}`]);
      for (let k = 0; k < 6; k += 1) {
        devices.push([`pc-${i}-${k}`, 'endpoint']);
        cables.push([`acc-${i}`, `pc-${i}-${k}`]);
      }
    }
    const { apart } = drawn(devices, cables);
    const round = ['fw', 'acc-0', 'acc-1', 'acc-2', 'acc-3'].map((id) => apart(id, 'core'));
    expect(Math.max(...round) - Math.min(...round)).toBeLessThan(60);
  });

  it('a WAN whose sites are linked to each other: no such link through the hub', () => {
    const nodes: TopoNode[] = [];
    const edges: TopoEdge[] = [];
    const add = (id: string, deviceType: string) => nodes.push({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [] } } as unknown as TopoNode);
    const link = (source: string, target: string) => edges.push({ id: `${source}-${target}`, source, target, data: {} } as unknown as TopoEdge);
    add('hub', 'router');
    for (let i = 1; i <= 8; i += 1) {
      add(`site-${i}`, 'router');
      link('hub', `site-${i}`);
      for (const s of ['a', 'b']) {
        add(`site-${i}-sw-${s}`, 'access-switch');
        add(`site-${i}-pc-${s}`, 'endpoint');
        link(`site-${i}`, `site-${i}-sw-${s}`);
        link(`site-${i}-sw-${s}`, `site-${i}-pc-${s}`);
      }
    }
    // Opposite each other in the order of their names.
    for (const [a, b] of [[1, 5], [5, 3], [3, 7], [2, 6]]) link(`site-${a}`, `site-${b}`);
    const done = arrangePage(nodes, edges, hubLayout);
    const feet = footprintsOf(nodes, edges);
    const devices = nodes.map((n) => ({ id: n.id, ...done.placed.get(n.id)!, foot: feet.get(n.id)! }));
    const over: string[] = [];
    linksThrough(devices, edges, (a, b, by) => over.push(`${a}-${b} over ${by}`));
    expect(over).toEqual([]);
    expect(countCrossings(devices.map((d) => ({ id: d.id, x: d.x, y: d.y, width: 76, height: 76 })), edges)).toBe(0);
  });

  it('puts the one device asked for in the middle of its star', () => {
    const f = fixture('1-office');
    const nodes = f.nodes as TopoNode[];
    const edges = f.edges as TopoEdge[];
    const usual = arrangePage(nodes, edges, hubLayout);
    // An access switch: never the hub of this page left to itself.
    const asked = nodes.find((n) => (n.data as { deviceType?: string }).deviceType === 'access-switch')!.id;
    const done = arrangePage(nodes, edges, (scope) => hubLayout({ ...scope, centre: asked }));
    expect([...done.placed]).not.toEqual([...usual.placed]);
    const mid = (id: string) => {
      const p = done.placed.get(id)!;
      return { x: p.x + 38, y: p.y + 38 };
    };
    const near = (id: string) => Math.hypot(mid(id).x - mid(asked).x, mid(id).y - mid(asked).y);
    // Everything it is linked to stands nearer to it than anything it is not.
    const linked = new Set(edges.flatMap((e) => (e.source === asked ? [e.target] : e.target === asked ? [e.source] : [])));
    const others = [...done.placed.keys()].filter((id) => id !== asked && !linked.has(id));
    expect(Math.max(...[...linked].map(near))).toBeLessThan(Math.min(...others.map(near)));
  });

  it('is done in time at every size', () => {
    // Twice what the layout is held to in the application, and for the first
    // of them, which is timed before the engine has warmed to any of it, as
    // much again: every link of a fan is tried against what it would pass,
    // each way a page can draw it, which takes a few tenths of a second.
    for (const [count, limit] of [[150, 1200], [1000, 3000], [5000, 10_000]] as const) {
      const f = campusOf(count);
      const t0 = performance.now();
      const done = arrangePage(f.nodes as TopoNode[], f.edges as TopoEdge[], hubLayout);
      expect(performance.now() - t0, `${count} devices`).toBeLessThan(within(limit));
      expect(done.moved.size).toBeGreaterThan(count * 0.9);
    }
  });

  it('sets the stars of many sites in rows, and of a few in the one row they fit', () => {
    const eight = sitesPage(8);
    expect(eight.rows).toBeGreaterThan(1);
    expect(eight.aspect).toBeLessThanOrEqual(3);
    expect(eight.aspect).toBeGreaterThanOrEqual(0.7);
    // Two are no wider than three to one side by side, and stay so.
    const two = sitesPage(2);
    expect(two.rows).toBe(1);
    expect(two.aspect).toBeLessThanOrEqual(3);
  });

  it('sets the stars of fifteen hundred sites of uneven sizes in rows in time, near a sheet in shape', () => {
    // About nine thousand devices, in twice what the layout is held to at
    // five thousand.
    const many = sitesPage(1500, true);
    expect(many.took).toBeLessThan(within(10_000));
    expect(many.aspect).toBeLessThanOrEqual(3);
    expect(many.aspect).toBeGreaterThanOrEqual(0.7);
  });
});

describe('Hub and spoke of a network that is mostly one ring', () => {
  const page = (devices: readonly [string, string, Record<string, unknown>?][], cables: readonly [string, string][]) => {
    const nodes = devices.map(([id, deviceType, over]) => ({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [], ...over } }) as unknown as TopoNode);
    const edges = cables.map(([source, target]) => ({ id: `${source}-${target}`, source, target, data: {} }) as unknown as TopoEdge);
    return { nodes, edges };
  };
  const drawn = (nodes: TopoNode[], edges: TopoEdge[]) => {
    const done = arrangePage(nodes, edges, hubLayout);
    const mid = (id: string) => ({ x: done.placed.get(id)!.x + 38, y: done.placed.get(id)!.y + 38 });
    /** That these stand on one circle, in this order round it: its middle. */
    const circle = (ids: readonly string[]) => {
      const c = { x: ids.reduce((s, id) => s + mid(id).x, 0) / ids.length, y: ids.reduce((s, id) => s + mid(id).y, 0) / ids.length };
      const far = ids.map((id) => Math.hypot(mid(id).x - c.x, mid(id).y - c.y));
      expect(Math.max(...far) / Math.min(...far), ids.join(' ')).toBeLessThan(1.35);
      const turns = ids.map((id) => Math.atan2(mid(id).y - c.y, mid(id).x - c.x));
      const steps = turns.map((a, i) => (turns[(i + 1) % turns.length]! - a + 4 * Math.PI) % (2 * Math.PI));
      const oneWay = steps.reduce((s, a) => s + a, 0) / (2 * Math.PI);
      expect(Math.round(oneWay) === 1 || Math.round(oneWay) === ids.length - 1, `${ids.join(' ')}: ${oneWay}`).toBe(true);
      return { c, far: Math.max(...far) };
    };
    return { done, mid, circle };
  };
  const eight = Array.from({ length: 8 }, (_, i) => `sw-${i + 1}`);
  const round = (ids: readonly string[]) => ids.map((id, i): [string, string] => [id, ids[(i + 1) % ids.length]!]);

  it.each([
    ['switches of a known part', (id: string): [string, string] => [id, 'access-switch']],
    ['switches as a discovery draws them, their part not known', (id: string): [string, string, Record<string, unknown>] => [id, 'core-switch', { tags: ['discovered'] }]],
  ])('draws the ring, its way out over it: %s', (_, as) => {
    const { nodes, edges } = page([...eight.map(as as (id: string) => [string, string]), ['fw', 'firewall'], ['net', 'internet']], [...round(eight), ['fw', 'sw-1'], ['net', 'fw']]);
    const { done, mid, circle } = drawn(nodes, edges);
    const { c, far } = circle(eight);
    expect(Math.hypot(mid('fw').x - c.x, mid('fw').y - c.y)).toBeGreaterThan(far + 76);
    expect(overDevices(edges, done)).toEqual([]);
  });

  it('counts the switches of the network and not the hosts on them, which stand outside it', () => {
    const hosts = Array.from({ length: 16 }, (_, i) => `pc-${i + 1}`);
    const { nodes, edges } = page([...eight.map((id): [string, string] => [id, 'access-switch']), ...hosts.map((h): [string, string] => [h, 'endpoint'])], [...round(eight), ...hosts.map((h, i): [string, string] => [eight[i % 8]!, h])]);
    const { done, mid, circle } = drawn(nodes, edges);
    const { c, far } = circle(eight);
    for (const h of hosts) expect(Math.hypot(mid(h).x - c.x, mid(h).y - c.y), h).toBeGreaterThan(far + 76);
    expect(overDevices(edges, done)).toEqual([]);
  });

  it('keeps a redundant pair that is part of the ring side by side at its top, each by what it is cabled to', () => {
    const rest = ['sw-1', 'sw-2', 'sw-3', 'sw-4', 'sw-5', 'sw-6'];
    const { nodes, edges } = page([['core-1', 'core-switch', { stackPair: 'core' }], ['core-2', 'core-switch', { stackPair: 'core' }], ...rest.map((id): [string, string] => [id, 'access-switch'])], round(['core-1', ...rest, 'core-2']));
    const { done, mid, circle } = drawn(nodes, edges);
    circle([...rest]);
    expect(mid('core-1').y).toBe(mid('core-2').y);
    for (const id of rest) expect(mid(id).y).toBeGreaterThan(mid('core-1').y);
    expect(Math.sign(mid('sw-1').x - mid('sw-6').x)).toBe(Math.sign(mid('core-1').x - mid('core-2').x));
    expect(overDevices(edges, done)).toEqual([]);
  });

  it('draws a ring of redundant pairs as a ring of them', () => {
    const sites = [1, 2, 3, 4, 5];
    const { nodes, edges } = page(sites.flatMap((i): [string, string, Record<string, unknown>][] => ['a', 'b'].map((h) => [`m${i}-${h}`, 'l3-switch', { stackPair: `m${i}` }])), sites.flatMap((i): [string, string][] => [[`m${i}-a`, `m${i}-b`], [`m${i}-b`, `m${(i % 5) + 1}-a`]]));
    const { done, mid } = drawn(nodes, edges);
    for (const i of sites) {
      expect(mid(`m${i}-a`).y).toBe(mid(`m${i}-b`).y);
      expect(Math.abs(mid(`m${i}-a`).x - mid(`m${i}-b`).x)).toBeLessThan(200);
    }
    expect(overDevices(edges, done)).toEqual([]);
  });

  it('takes two spines and their leaves for no ring', () => {
    for (const leaves of [['leaf-1', 'leaf-2'], ['leaf-1', 'leaf-2', 'leaf-3']]) {
      const { nodes, edges } = page([['spine-1', 'core-switch'], ['spine-2', 'core-switch'], ...leaves.map((l): [string, string] => [l, 'access-switch'])], [...leaves.flatMap((l): [string, string][] => [['spine-1', l], ['spine-2', l]]), ...(leaves.length > 2 ? round(leaves) : [])]);
      const { mid } = drawn(nodes, edges);
      expect(mid('spine-1').y, leaves.join(' ')).toBe(mid('spine-2').y);
      expect(Math.abs(mid('spine-1').x - mid('spine-2').x), leaves.join(' ')).toBeLessThan(200);
    }
  });

  it('takes two ways from the way out to the core for no ring, and stands the two of them side by side', () => {
    const access = ['acc-1', 'acc-2', 'acc-3'];
    const hosts = access.flatMap((a) => [1, 2, 3].map((k): [string, string] => [a, `${a}-pc-${k}`]));
    const under: [string, string][] = [...access.map((a): [string, string] => ['core-1', a]), ...hosts];
    const rest: [string, string, Record<string, unknown>?][] = [...access.map((a): [string, string] => [a, 'access-switch']), ...hosts.map(([, h]): [string, string] => [h, 'endpoint'])];
    const beside = (mid: (id: string) => { x: number; y: number }, a: string, b: string, what: string) => {
      expect(mid(a).y, what).toBe(mid(b).y);
      expect(Math.abs(mid(a).x - mid(b).x), what).toBeLessThan(200);
    };
    for (const kind of ['router', 'firewall']) {
      for (const core of [['core-1', 'core-switch', {}], ['core-1', 'core-switch', { tags: ['discovered'] }]] as [string, string, Record<string, unknown>][]) {
        const { nodes, edges } = page([['net', 'internet'], ['e-1', kind], ['e-2', kind], core, ...rest], [['net', 'e-1'], ['net', 'e-2'], ['e-1', 'core-1'], ['e-2', 'core-1'], ...under]);
        const { done, mid } = drawn(nodes, edges);
        beside(mid, 'e-1', 'e-2', kind);
        expect(overDevices(edges, done)).toEqual([]);
      }
    }
    // The core two switches cabled to each other, and each edge device on both.
    const cores: [string, string][] = [['core-1', 'core-switch'], ['core-2', 'core-switch']];
    const both = page([['net', 'internet'], ['e-1', 'router'], ['e-2', 'router'], ...cores, ...rest], [['net', 'e-1'], ['net', 'e-2'], ...cores.flatMap(([c]): [string, string][] => [['e-1', c], ['e-2', c], ...access.map((a): [string, string] => [c, a])]), ['core-1', 'core-2'], ...hosts]);
    const { mid } = drawn(both.nodes, both.edges);
    beside(mid, 'e-1', 'e-2', 'on a pair of cores');
    beside(mid, 'core-1', 'core-2', 'the cores');
  });
});
