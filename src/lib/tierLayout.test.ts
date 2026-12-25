/**
 * Arrange by layer, held to its rules on the nine invented topologies:
 * nothing on anything else, every link from one layer to the next pointing
 * down, every pair side by side, no group of up to two dozen on more than
 * two rows, next to no link through a device that is not one of its ends,
 * what is locked left alone, the same picture twice, and a size a window
 * can show.
 */
import { describe, expect, it } from 'vitest';

import { fittedAt, measured, overAsDrawn, sectionsOf } from './layoutChecks.fixture';
import { LAYOUT_FIXTURES, campusOf, estate, hall, type LayoutFixture } from './layoutFixtures';
import { TIER_STEP, anyOverlap } from './layoutPieces';
import { arrangePage, footprintsOf, type Arranged } from './layoutScope';
import { linksThrough } from './linksThrough';
import { tierLayout } from './tierLayout';
import { TWO_ROWS_MOST, prefixParts, rowsFor, rowsOf } from './tierPlan';
import type { TopoEdge, TopoNode } from '../state/store';
import { within } from './withinTime.fixture';

const byKey = new Map(LAYOUT_FIXTURES.map((build) => [build().key, build] as const));
const fixture = (key: string): LayoutFixture => byKey.get(key)!();

/**
 * The least each page is shown at when it is fitted to a window of 1440 by
 * 900 (`zoom`, in per cent), the most it may come to, and the most links
 * that may cross or run through a device that is not one of their ends.
 *
 * `drawn` counts a link where the canvas draws it, which is what a person
 * sees, and only through the symbol of a device: that reads as a cable to
 * it. `names` counts those that only pass behind the name under one, which
 * is let be on a page of more than some 120 devices alone. `total`,
 * `through` and `foreign` count every link as the straight line between its
 * ends, whichever way the page draws it: a figure of how the drawing would
 * stand if its links were turned straight and it was not laid out again.
 *
 * Two links of a pair to each of a row of devices cross once for every two
 * devices of the row, so the plain count of crossings grows a little with
 * the length of a row; crossings of anything but a pair's own links (`unit`)
 * may not.
 */
const LIMITS: Record<string, { zoom: number; width: number; height: number; crossings: number; unit: number; through: number; foreign: number; total: number; drawn: number; names: number; aspect?: [number, number] }> = {
  '1-office': { zoom: 48, width: 1000, height: 800, crossings: 0, unit: 0, through: 0, foreign: 0, total: 0, drawn: 0, names: 0 },
  // As wide as it was, and taller for the branches of the lower band, whose
  // links pass clear of the band above drawn any way.
  '2-campus': { zoom: 17, width: 4200, height: 3250, crossings: 335, unit: 0, through: 0, foreign: 0, total: 0, drawn: 0, names: 0, aspect: [1.1, 2.3] },
  '3-wan': { zoom: 22, width: 3250, height: 1400, crossings: 480, unit: 0, through: 0, foreign: 0, total: 0, drawn: 0, names: 0, aspect: [1.1, 2.3] },
  '4-fabric': { zoom: 16, width: 4400, height: 2650, crossings: 1050, unit: 0, through: 0, foreign: 0, total: 2, drawn: 0, names: 0, aspect: [1.1, 2.3] },
  // Two cores with ninety devices plugged straight into them, more than
  // two rows hold, and names of the full width under every one. In blocks
  // set in bands it was 14,900 wide, shown at 5 %, with 36 links through a
  // device as the canvas draws them, 11 of them through a symbol. In close
  // lanes every link passes between two symbols, for the way the page draws
  // it: turned straight without being laid out again, it would not.
  '5-site': { zoom: 15, width: 4700, height: 4400, crossings: 250, unit: 0, through: 90, foreign: 6, total: 125, drawn: 0, names: 125, aspect: [1, 2.2] },
  // Three sites side by side, so that no trunk between them crosses
  // anything: wider than one page is let be. The trunks run along the row
  // of cores, over the pair of the site between them: through it only as the
  // straight line between their ends, which is what `foreign` counts.
  '6-sites': { zoom: 10, width: 7200, height: 2450, crossings: 340, unit: 0, through: 0, foreign: 2, total: 3, drawn: 3, names: 0 },
  '7-ring': { zoom: 41, width: 1450, height: 1450, crossings: 4, unit: 4, through: 0, foreign: 0, total: 0, drawn: 0, names: 0 },
  '8-locked': { zoom: 41, width: 2400, height: 1400, crossings: 45, unit: 0, through: 1, foreign: 0, total: 2, drawn: 0, names: 0 },
};

/** A device and a cable, for the small networks the rules are shown on. */
const node = (id: string, deviceType: string, over: Record<string, unknown> = {}): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [], ...over } }) as unknown as TopoNode;
const cable = (source: string, target: string): TopoEdge => ({ id: `${source}-${target}`, source, target, data: {} }) as unknown as TopoEdge;

/** Those through a symbol and those behind a name, in one list. */
const everyOver = (page: { nodes: unknown; edges: unknown }, done: Arranged): string[] => Object.values(overAsDrawn(page, done)).flat();

describe('Arrange by layer on the nine topologies', () => {
  for (const [key, limit] of Object.entries(LIMITS)) {
    it(`${key}: nothing on anything else, links pointing down, pairs side by side, within its size`, () => {
      const f = fixture(key);
      const { report: r, done, after } = measured(f, tierLayout);
      expect(fittedAt(after), 'per cent it is shown at').toBeGreaterThanOrEqual(limit.zoom);
      expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice], r.sample.join(' | ')).toEqual([0, 0, 0]);
      expect(r.wrongFeeds, 'links from one layer to the next that do not point down').toBe(0);
      expect(r.pairsSideBySide).toBe(r.pairs);
      expect(r.fixedMoved).toBe(0);
      expect(r.width).toBeLessThanOrEqual(limit.width);
      expect(r.height).toBeLessThanOrEqual(limit.height);
      if (limit.aspect) {
        expect(r.aspect).toBeGreaterThanOrEqual(limit.aspect[0]);
        expect(r.aspect).toBeLessThanOrEqual(limit.aspect[1]);
      }
      expect(r.crossings).toBeLessThanOrEqual(limit.crossings);
      expect(r.unitCrossings).toBeLessThanOrEqual(limit.unit);
      expect(r.throughInBlock).toBeLessThanOrEqual(limit.through);
      expect(r.throughForeign).toBeLessThanOrEqual(limit.foreign);
      expect(r.through, r.sample.join(' | ')).toBeLessThanOrEqual(limit.total);
      // And where the canvas draws each link, its slots and bows and all.
      const over = overAsDrawn(f, done);
      expect(over.symbols.length, over.symbols.join(' | ')).toBeLessThanOrEqual(limit.drawn);
      expect(over.names.length, over.names.join(' | ')).toBeLessThanOrEqual(limit.names);
      // Whole pixels; and of the devices of one kind under one head, up to
      // two dozen on two rows at the most, and on three of a page of many.
      const groups = new Map<string, { n: number; rows: Set<number> }>();
      const byId = new Map(done.devices.map((d) => [d.id, d]));
      for (const [id, p] of done.placed) {
        expect(Number.isInteger(p.x) && Number.isInteger(p.y)).toBe(true);
        const owner = done.result.owner.get(id);
        if (owner === undefined || done.result.unitOf.get(id) === owner) continue;
        const type = byId.get(id)!.deviceType;
        // A layer-2 switch is one kind with an access switch.
        const group = `${owner} ${type === 'l2-switch' ? 'access-switch' : type}`;
        if (!groups.has(group)) groups.set(group, { n: 0, rows: new Set() });
        groups.get(group)!.n += 1;
        groups.get(group)!.rows.add(p.y);
      }
      // What is in one figure with more of other kinds is as many as those.
      const under = new Map<string, number>();
      for (const [group, { n }] of groups) under.set(group.split(' ')[0]!, (under.get(group.split(' ')[0]!) ?? 0) + n);
      for (const [group, { rows }] of groups) if (under.get(group.split(' ')[0]!)! <= TWO_ROWS_MOST) expect(rows.size, `rows of ${group}`).toBeLessThanOrEqual(done.devices.length > 120 ? 3 : 2);
    });

    it(`${key}: the same picture twice, and nothing moved the second time`, () => {
      const f = fixture(key);
      const first = measured(f, tierLayout);
      expect(first.done.moved.size).toBeGreaterThan(0);
      expect([...measured(fixture(key), tierLayout).done.placed]).toEqual([...first.done.placed]);
      const again = arrangePage(first.after, f.edges as TopoEdge[], tierLayout);
      expect(again.moved.size).toBe(0);
      // Every device in the section it stood in, and no other in it.
      expect(sectionsOf(first.after)).toEqual(sectionsOf(f.nodes as TopoNode[]));
    });
  }

  it('the 150-device site: the wireless controller under the switch it plugs into', () => {
    const f = fixture('5-site');
    const { after } = measured(f, tierLayout);
    const wlc = after.find((n) => (n.data as { deviceType?: string }).deviceType === 'wireless-controller')!;
    const link = (f.edges as TopoEdge[]).find((e) => e.source === wlc.id || e.target === wlc.id)!;
    const sw = after.find((n) => n.id === (link.source === wlc.id ? link.target : link.source))!;
    expect(wlc.position.y).toBeGreaterThan(sw.position.y);
  });

  it('three sites: each in a block of its own, firewalls level and cores level across them', () => {
    const f = fixture('6-sites');
    const { after } = measured(f, tierLayout);
    const site = (n: TopoNode) => (n.data as { site?: string }).site ?? '';
    const sites = [...new Set(after.map(site).filter(Boolean))].sort();
    expect(sites.length).toBe(3);
    const span = (s: string) => {
      const xs = after.filter((n) => site(n) === s).map((n) => n.position.x);
      return [Math.min(...xs), Math.max(...xs) + 76] as const;
    };
    for (let i = 1; i < sites.length; i += 1) expect(span(sites[i]!)[0]).toBeGreaterThan(span(sites[i - 1]!)[1]);
    for (const kind of ['firewall', 'core-switch']) {
      const ys = after.filter((n) => (n.data as { deviceType?: string }).deviceType === kind).map((n) => n.position.y);
      expect(Math.max(...ys) - Math.min(...ys)).toBeLessThanOrEqual(1);
    }
  });

  it('the page with two locked devices and a section: what hangs off a locked device stays near it, under it', () => {
    const f = fixture('8-locked');
    const { after } = measured(f, tierLayout);
    const at = (id: string) => after.find((n) => n.id === id)!.position;
    // The cores stay in the middle under the locked firewall, though the row
    // at the foot of them goes aside for a locked switch.
    expect(Math.abs((at('core-1').x + at('core-2').x) / 2 - at('fw-1').x)).toBeLessThanOrEqual(1);
    const level = f.facts.level ?? {};
    for (const id of f.facts.locked ?? []) {
      expect(at(id)).toEqual((f.nodes as TopoNode[]).find((n) => n.id === id)!.position);
      for (const e of f.edges as TopoEdge[]) {
        const other = e.source === id ? e.target : e.target === id ? e.source : null;
        if (!other || (level[other] ?? 0) <= (level[id] ?? 0)) continue;
        expect(at(other).y, `${other} under ${id}`).toBeGreaterThan(at(id).y);
        expect(Math.hypot(at(other).x - at(id).x, at(other).y - at(id).y), `${other} near ${id}`).toBeLessThanOrEqual(600);
      }
    }
  });

  it('a thousand devices: nothing on anything else, within the size, and in time', () => {
    const f = fixture('9-campus1000');
    const t0 = performance.now();
    const { report: r, after } = measured(f, tierLayout);
    const ms = performance.now() - t0;
    expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice]).toEqual([0, 0, 0]);
    expect(r.wrongFeeds).toBe(0);
    expect(r.pairsSideBySide).toBe(r.pairs);
    expect(fittedAt(after)).toBeGreaterThanOrEqual(8);
    expect(r.aspect).toBeGreaterThanOrEqual(1);
    expect(r.aspect).toBeLessThanOrEqual(2.2);
    // The branches of a page this size stand in bands, and not every link
    // to a lower band finds a way between those above. With 65 such links
    // the page was shown at 5.6 %: on one of a thousand a size that can be
    // made out comes before the last twenty of 1,400.
    expect(r.throughForeign).toBeLessThanOrEqual(86);
    expect(r.throughInBlock).toBe(0);
    expect(r.through).toBeLessThanOrEqual(92);
    // Measuring is most of this; the layout alone is timed below.
    expect(ms).toBeLessThan(within(8000));
  });

  // A discovered site of 150 devices, an estate of seven such sites and an
  // imported hall of 640: what Fit shows each at in a window of 1440 by 900,
  // and the links through the symbol of a device, drawn each way a page may
  // draw them. In bands of blocks side by side the site came to 5.1 % and the
  // estate, on one row, to 0.9 %, with 487 of its links through something.
  it.each([
    ['5-site', () => fixture('5-site'), 'bezier', 15, 0],
    ['5-site', () => fixture('5-site'), 'smoothstep', 15, 0],
    ['5-site', () => fixture('5-site'), 'straight', 11, 0],
    ['10-estate', estate, 'bezier', 5.2, 12],
    ['10-estate', estate, 'smoothstep', 5.5, 12],
    ['11-hall', hall, 'bezier', 8.5, 28],
    ['11-hall', hall, 'smoothstep', 8.5, 28],
  ] as const)('shows %s as large as its links let it be: %s', (_key, build, pathType, zoom, most) => {
    const f = (build as () => LayoutFixture)();
    for (const e of f.edges) (e.data as { pathType: string }).pathType = pathType;
    const { report: r, done, after } = measured(f, tierLayout);
    expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice], r.sample.join(' | ')).toEqual([0, 0, 0]);
    expect(r.wrongFeeds).toBe(0);
    expect(r.aspect).toBeLessThanOrEqual(2.2);
    expect(fittedAt(after)).toBeGreaterThanOrEqual(zoom);
    const { symbols } = overAsDrawn(f, done);
    expect(symbols.length, symbols.join(' | ')).toBeLessThanOrEqual(most);
  }, 30_000);

  /** Campuses of many branches: a core pair, so many distribution pairs, and
   *  so many access switches on each; and a WAN of sites of five devices. */
  const branches = (pairs: number, each: number) => {
    const nodes = [node('core-1', 'core-switch', { stackPair: 'core' }), node('core-2', 'core-switch', { stackPair: 'core' })];
    const edges = [cable('core-1', 'core-2')];
    for (let d = 0; d < pairs; d += 1) {
      for (const h of ['a', 'b']) {
        nodes.push(node(`d${d}${h}`, 'distribution-switch', { stackPair: `d${d}` }));
        edges.push(cable('core-1', `d${d}${h}`), cable('core-2', `d${d}${h}`));
      }
      edges.push(cable(`d${d}a`, `d${d}b`));
      for (let k = 0; k < each; k += 1) {
        nodes.push(node(`d${d}-x${k}`, 'access-switch'));
        edges.push(cable(`d${d}a`, `d${d}-x${k}`), cable(`d${d}b`, `d${d}-x${k}`));
      }
    }
    return { nodes, edges };
  };
  const wan = (sites: number) => {
    const nodes = [node('hub', 'router')];
    const edges: TopoEdge[] = [];
    for (let i = 0; i < sites; i += 1) {
      nodes.push(node(`r${i}`, 'router'), node(`s${i}`, 'access-switch'));
      edges.push(cable('hub', `r${i}`), cable(`r${i}`, `s${i}`));
      for (let k = 0; k < 3; k += 1) {
        nodes.push(node(`p${i}-${k}`, 'endpoint'));
        edges.push(cable(`s${i}`, `p${i}-${k}`));
      }
    }
    return { nodes, edges };
  };
  /** How far out Fit goes to show it whole in a window of 1600 by 1000. */
  const fit = (page: { nodes: TopoNode[]; edges: TopoEdge[] }) => {
    const done = arrangePage(page.nodes, page.edges, tierLayout);
    const xs = page.nodes.map((n) => done.placed.get(n.id)!.x);
    const ys = page.nodes.map((n) => done.placed.get(n.id)!.y);
    return { zoom: Math.min(1600 / (Math.max(...xs) - Math.min(...xs) + 366), 1000 / (Math.max(...ys) - Math.min(...ys) + 386), 1), over: everyOver(page, done).length };
  };

  it('shows a campus of many branches as large as its branches let it be, and no larger page as larger', () => {
    // The least each is shown at, and the most of its links that may run
    // through a device: one row of branches after another and every way
    // between them kept clear came to 11.6 % at 222 devices and 6.9 % at 398.
    for (const [pairs, each, zoom, over] of [[8, 20, 0.13, 20], [10, 20, 0.12, 30], [14, 24, 0.11, 45], [18, 20, 0.12, 55], [30, 10, 0.12, 80]] as const) {
      const got = fit(branches(pairs, each));
      expect(got.zoom, `${pairs} pairs of ${each}`).toBeGreaterThanOrEqual(zoom);
      expect(got.over, `${pairs} pairs of ${each}`).toBeLessThanOrEqual(over);
    }
    for (const [sites, zoom, over] of [[20, 0.23, 4], [60, 0.14, 45]] as const) {
      const got = fit(wan(sites));
      expect(got.zoom, `${sites} sites`).toBeGreaterThanOrEqual(zoom);
      expect(got.over, `${sites} sites`).toBeLessThanOrEqual(over);
    }
  }, 60_000);

  it('is done in time on the shapes that have the most to try or the most to measure', () => {
    // A chain, a full mesh of core switches, a hundred branches of twenty,
    // two hundred sites, and a chain with hosts on every switch. Each takes
    // from half a second to two by itself; the limits are for a machine that
    // is running every other test beside this one.
    const chain = (n: number, hosts: number) => {
      const nodes = Array.from({ length: n }, (_, i) => node(`c${i}`, i ? 'access-switch' : 'core-switch'));
      const edges = Array.from({ length: n - 1 }, (_, i) => cable(`c${i}`, `c${i + 1}`));
      for (let i = 0; i < n; i += 1) for (let k = 0; k < hosts; k += 1) {
        nodes.push(node(`c${i}h${k}`, 'endpoint'));
        edges.push(cable(`c${i}`, `c${i}h${k}`));
      }
      return { nodes, edges };
    };
    const mesh = (n: number) => {
      const nodes = Array.from({ length: n }, (_, i) => node(`m${i}`, 'core-switch'));
      const edges: TopoEdge[] = [];
      for (let i = 0; i < n; i += 1) for (let j = i + 1; j < n; j += 1) edges.push(cable(`m${i}`, `m${j}`));
      return { nodes, edges };
    };
    for (const [name, page, limit] of [['chain of 390', chain(390, 0), 2500], ['chain of 1,000', chain(1000, 0), 3500], ['full mesh of 150', mesh(150), 5000], ['60 pairs of 4', branches(60, 4), 4000], ['100 pairs of 20', branches(100, 20), 6000], ['200 sites', wan(200), 6000], ['400 switches with 4 hosts each', chain(400, 4), 6000]] as const) {
      const t0 = performance.now();
      const done = arrangePage(page.nodes, page.edges, tierLayout);
      expect(performance.now() - t0, name).toBeLessThan(within(limit));
      expect(done.placed.size, name).toBe(page.nodes.length);
    }
  }, 60_000);

  it('is done in time at every size, and refuses none', () => {
    // Twice what the layout is held to in the application, for a machine
    // that is running every other test beside this one. A page of a few
    // hundred devices is drawn by some dozens of plans and each measured.
    for (const [count, limit] of [[150, 900], [1000, 1600], [5000, 6000], [10_000, 12_000]] as const) {
      const f = campusOf(count);
      const t0 = performance.now();
      const done = arrangePage(f.nodes as TopoNode[], f.edges as TopoEdge[], tierLayout);
      expect(performance.now() - t0, `${count} devices`).toBeLessThan(within(limit));
      expect(done.moved.size).toBeGreaterThan(count * 0.9);
    }
  });
});

describe('Arrange by layer on a selection, and round what stays', () => {
  it('lays out only what is selected, with its corner where the selection’s corner was', () => {
    const f = fixture('2-campus');
    const first = measured(f, tierLayout).after;
    // One building's access switches, heaped on one another where there is room.
    const picked = first.filter((n) => /^acc-00[1-6]$/.test(n.id)).map((n) => n.id);
    expect(picked.length).toBe(6);
    const corner = { x: 6000, y: 4000 };
    const heaped = first.map((n) => (picked.includes(n.id) ? ({ ...n, selected: true, position: { x: corner.x + picked.indexOf(n.id) * 3, y: corner.y + picked.indexOf(n.id) * 2 } } as TopoNode) : n));
    const done = arrangePage(heaped, f.edges as TopoEdge[], tierLayout);
    expect(done.scope).toBe('selection');
    expect([...done.moved.keys()].every((id) => picked.includes(id))).toBe(true);
    const at = (id: string) => done.placed.get(id) ?? heaped.find((n) => n.id === id)!.position;
    expect(Math.min(...picked.map((id) => at(id).x))).toBe(corner.x);
    expect(Math.min(...picked.map((id) => at(id).y))).toBe(corner.y);
    const feet = footprintsOf(heaped, f.edges as TopoEdge[]);
    expect(anyOverlap(picked.map((id) => ({ at: at(id), foot: feet.get(id)! })))).toBe(false);
    // Asked again, it stands.
    const again = arrangePage(heaped.map((n) => (done.moved.has(n.id) ? ({ ...n, position: done.moved.get(n.id)! } as TopoNode) : n)), f.edges as TopoEdge[], tierLayout);
    expect(again.moved.size).toBe(0);
  });

  it('keeps a selection clear of the devices that are not in it', () => {
    const f = fixture('2-campus');
    const first = measured(f, tierLayout).after;
    const picked = first.filter((n) => /^acc-00[1-6]$/.test(n.id)).map((n) => n.id);
    // Heaped on the core of the page.
    const core = first.find((n) => (n.data as { deviceType?: string }).deviceType === 'core-switch')!;
    const heaped = first.map((n) => (picked.includes(n.id) ? ({ ...n, selected: true, position: { x: core.position.x + picked.indexOf(n.id) * 3, y: core.position.y } } as TopoNode) : n));
    const done = arrangePage(heaped, f.edges as TopoEdge[], tierLayout);
    const now = heaped.map((n) => (done.moved.has(n.id) ? ({ ...n, position: done.moved.get(n.id)! } as TopoNode) : n));
    const feet = footprintsOf(now, f.edges as TopoEdge[]);
    expect(anyOverlap(now.filter((n) => feet.has(n.id)).map((n) => ({ at: n.position, foot: feet.get(n.id)! })))).toBe(false);
    expect([...done.moved.keys()].every((id) => picked.includes(id))).toBe(true);
  });

  it('does not move a device put where it is by hand, and counts it', () => {
    const f = fixture('1-office');
    const nodes = (f.nodes as TopoNode[]).map((n, i) => (i === 3 ? ({ ...n, position: { x: 900, y: 900 }, data: { ...n.data, placedBy: 'hand' } } as TopoNode) : n));
    const done = arrangePage(nodes, f.edges as TopoEdge[], tierLayout);
    expect(done.pinned).toBe(1);
    expect(done.moved.has(nodes[3]!.id)).toBe(false);
    expect(done.placed.has(nodes[3]!.id)).toBe(false);
  });
});

const laid = (nodes: TopoNode[], edges: TopoEdge[]) => {
  const done = arrangePage(nodes, edges, tierLayout);
  const at = (id: string) => done.placed.get(id) ?? nodes.find((n) => n.id === id)!.position;
  const feet = footprintsOf(nodes, edges);
  expect(anyOverlap(nodes.map((n) => ({ at: at(n.id), foot: feet.get(n.id)! })))).toBe(false);
  return { done, at, x: (id: string) => at(id).x + 38, y: (id: string) => at(id).y };
};
/** The rows a set of devices stands in, top first, each left to right. */
const standing = (ids: readonly string[], p: { x: (id: string) => number; y: (id: string) => number }): string[][] => {
  const heights = [...new Set(ids.map((id) => p.y(id)))].sort((a, b) => a - b);
  return heights.map((h) => ids.filter((id) => p.y(id) === h).sort((a, b) => p.x(a) - p.x(b)));
};

describe('Arrange by layer, rule by rule', () => {
  it('stands a dozen in the order of their names, on no more than two rows, and no link runs through a device', () => {
    const acc = Array.from({ length: 12 }, (_, i) => `acc-${String(i + 1).padStart(2, '0')}`);
    const nodes = [node('core-1', 'core-switch', { stackPair: 'core' }), node('core-2', 'core-switch', { stackPair: 'core' }), ...acc.map((a) => node(a, 'access-switch'))];
    const edges = [cable('core-1', 'core-2'), ...acc.flatMap((a) => [cable('core-1', a), cable('core-2', a)])];
    const p = laid(nodes, edges);
    const rows = standing(acc, p);
    // Two rows of six are shown half as large again as one of twelve.
    expect(rows.length).toBeLessThanOrEqual(2);
    for (const row of rows) expect(row).toEqual([...row].sort());
    // The pair stands over the middle of them.
    const mid = (p.x('core-1') + p.x('core-2')) / 2;
    const xs = acc.map((id) => p.x(id));
    expect(Math.abs(mid - (Math.min(...xs) + Math.max(...xs)) / 2)).toBeLessThanOrEqual(1);
    const feet = footprintsOf(nodes, edges);
    expect(linksThrough(nodes.map((n) => ({ id: n.id, ...p.at(n.id), foot: feet.get(n.id)! })), edges)).toBe(0);
  });

  it('says on how many rows a group stands: one while the plan has the room, two up to two dozen, more only past that', () => {
    for (let n = 1; n <= TWO_ROWS_MOST; n += 1) for (const across of [8, 12, 16, 24, 32]) expect(rowsFor(n, across), `${n} at ${across}`).toBeLessThanOrEqual(2);
    expect(rowsFor(12, 12)).toBe(1);
    expect(rowsFor(12, 8)).toBe(2);
    expect(rowsFor(3, 1)).toBe(1);
    expect(rowsFor(30, 32)).toBe(1);
    expect(rowsFor(60, 16)).toBe(4);
  });

  it('sets every row half a place along from the one before it, in the middle, and never ends on one stray device', () => {
    for (let n = 4; n <= 200; n += 1) {
      for (const rows of new Set([2, 8, 10, 16].map((across) => rowsFor(n, across)))) {
        if (rows < 2) continue;
        const plan = rowsOf(n, rows);
        expect(plan.reduce((sum, r) => sum + r.count, 0), `${n} on ${rows}`).toBe(n);
        const first = (r: { count: number; shift: number }) => r.shift - (r.count - 1) / 2;
        plan.forEach((r, i) => {
          expect(r.count, `row ${i} of ${n} on ${rows}`).toBeGreaterThan(1);
          expect(Math.abs(r.shift)).toBeLessThanOrEqual(0.5);
          if (i > 0) expect(Math.abs(first(r) - first(plan[i - 1]!)) % 1, `row ${i} of ${n} on ${rows}`).toBeCloseTo(0.5, 6);
        });
        // As long as each other, give or take what keeps them in the middle.
        expect(plan[0]!.count - plan[plan.length - 1]!.count).toBeLessThanOrEqual(Math.max(1, Math.ceil(plan[0]!.count * 0.6)));
      }
    }
  });

  it('stands more leaves than two rows hold so that no row of them hides the next: every link passes between two', () => {
    const cams = Array.from({ length: 90 }, (_, i) => `cam-${String(i + 1).padStart(2, '0')}`);
    const nodes = [node('sw', 'access-switch'), ...cams.map((c) => node(c, 'camera'))];
    const edges = cams.map((c) => cable('sw', c));
    const p = laid(nodes, edges);
    const rows = standing(cams, p);
    expect(rows.length).toBeGreaterThan(1);
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
  });

  it.each(['straight', 'bezier', 'smoothstep'])('puts whole branches in a further band where one row of them is too wide, and keeps the links to them clear of the band above: %s', (pathType) => {
    const nodes = [node('core-1', 'core-switch', { stackPair: 'core' }), node('core-2', 'core-switch', { stackPair: 'core' })];
    const edges = [cable('core-1', 'core-2')];
    for (let d = 1; d <= 6; d += 1) {
      for (const half of ['a', 'b']) {
        nodes.push(node(`dist-${d}${half}`, 'distribution-switch', { stackPair: `dist-${d}` }));
        edges.push(cable('core-1', `dist-${d}${half}`), cable('core-2', `dist-${d}${half}`));
      }
      edges.push(cable(`dist-${d}a`, `dist-${d}b`));
      for (let a = 1; a <= 14; a += 1) {
        nodes.push(node(`acc-${d}-${a}`, 'access-switch'));
        edges.push(cable(`dist-${d}a`, `acc-${d}-${a}`), cable(`dist-${d}b`, `acc-${d}-${a}`));
      }
    }
    // As the page draws them: a way kept clear for a link that is drawn with
    // corners is not the way one drawn straight would take.
    for (const e of edges) (e.data as { pathType?: string }).pathType = pathType;
    const p = laid(nodes, edges);
    const heights = new Set(Array.from({ length: 6 }, (_, d) => p.y(`dist-${d + 1}a`)));
    expect(heights.size).toBeGreaterThan(1);
    for (let d = 1; d <= 6; d += 1) {
      // Each branch whole: its access switches on one row, or on two set
      // half a place apart, close under it.
      expect(new Set(Array.from({ length: 14 }, (_, a) => p.y(`acc-${d}-${a + 1}`))).size, `branch ${d}`).toBeLessThanOrEqual(2);
      expect(p.y(`acc-${d}-1`)).toBeGreaterThan(p.y(`dist-${d}a`));
    }
    const over = everyOver({ nodes, edges }, p.done).filter((l) => {
      // The name under the other one of a pair may be touched; another
      // branch may not.
      const [link, by] = l.split(' over ') as [string, string];
      const branch = (id: string) => /-(\d+)/.exec(id)![1];
      return !by.startsWith('core') && !link.endsWith(by) && branch(by) !== branch(link.slice(link.indexOf('dist') >= 0 ? link.indexOf('dist') : link.indexOf('acc')));
    });
    // A curve leaves the edge of a crowded device on a slant and bows out by
    // more than any way kept for it: a few of the forty-eight brush the last
    // device of the row above.
    if (pathType === 'bezier') expect(over.length, over.join(' | ')).toBeLessThanOrEqual(4);
    else expect(over).toEqual([]);
  });

  it('keeps the leaves of one head together by what they are', () => {
    const kinds: [string, string, number][] = [['acc', 'access-switch', 5], ['srv', 'server', 4], ['prn', 'printer', 3]];
    const leaves = kinds.flatMap(([pre, type, n]) => Array.from({ length: n }, (_, i) => ({ id: `${pre}-${i + 1}`, type })));
    const nodes = [node('core', 'core-switch'), ...leaves.map((l) => node(l.id, l.type))];
    const edges = leaves.map((l) => cable('core', l.id));
    const p = laid(nodes, edges);
    const box = (pre: string) => {
      const ids = leaves.filter((l) => l.id.startsWith(pre)).map((l) => l.id);
      return { x1: Math.min(...ids.map(p.x)), x2: Math.max(...ids.map(p.x)), y1: Math.min(...ids.map(p.y)), y2: Math.max(...ids.map(p.y)) };
    };
    const apart = (a: ReturnType<typeof box>, b: ReturnType<typeof box>) => a.x2 < b.x1 || b.x2 < a.x1 || a.y2 < b.y1 || b.y2 < a.y1;
    expect(apart(box('acc'), box('srv'))).toBe(true);
    expect(apart(box('acc'), box('prn'))).toBe(true);
    expect(apart(box('srv'), box('prn'))).toBe(true);
  });

  it('keeps a device with something of its own under it in its place in the row, with what it carries straight below', () => {
    const acc = Array.from({ length: 8 }, (_, i) => `acc-${i + 1}`);
    const nodes = [node('dist', 'distribution-switch'), ...acc.map((a) => node(a, 'access-switch')), node('ap-1', 'access-point')];
    const edges = [...acc.map((a) => cable('dist', a)), cable('acc-2', 'ap-1')];
    const p = laid(nodes, edges);
    expect(standing(acc, p)).toEqual([acc]);
    expect(p.x('ap-1')).toBe(p.x('acc-2'));
    expect(p.y('ap-1')).toBeGreaterThan(p.y('acc-2'));
    expect(p.y('ap-1') - p.y('acc-2')).toBeLessThan(TIER_STEP);
    // Its neighbours in the row stand no further off for it.
    const steps = acc.slice(1).map((a, i) => p.x(a) - p.x(acc[i]!));
    expect(Math.max(...steps) - Math.min(...steps)).toBeLessThanOrEqual(1);
  });

  it('hangs two leaves each one lower than the other where most of a row has two, and no link through a leaf', () => {
    const acc = Array.from({ length: 10 }, (_, i) => `acc-${String(i + 1).padStart(2, '0')}`);
    const nodes = [node('dist', 'distribution-switch'), ...acc.flatMap((a) => [node(a, 'access-switch'), node(`${a}-ap1`, 'access-point'), node(`${a}-ap2`, 'access-point')])];
    const edges = acc.flatMap((a) => [cable('dist', a), cable(a, `${a}-ap1`), cable(a, `${a}-ap2`)]);
    const p = laid(nodes, edges);
    expect(standing(acc, p)).toEqual([acc]);
    // No wider a place in the row than a switch by itself has.
    expect(p.x('acc-02') - p.x('acc-01')).toBeLessThan(2 * 76);
    for (const a of acc) {
      expect(p.y(`${a}-ap2`)).toBeGreaterThan(p.y(`${a}-ap1`));
      for (const k of [1, 2]) expect(Math.abs(p.x(`${a}-ap${k}`) - p.x(a))).toBeLessThan(76);
    }
    const feet = footprintsOf(nodes, edges);
    expect(linksThrough(nodes.map((n) => ({ id: n.id, ...p.at(n.id), foot: feet.get(n.id)! })), edges)).toBe(0);
  });

  it('stands two providers over the two routers they feed, whatever kind of circuit each is', () => {
    for (const kinds of [['internet', 'internet'], ['internet', 'mpls-cloud'], ['mpls-cloud', 'private-cloud']] as const) {
      const nodes = [node('isp-1', kinds[0]), node('isp-2', kinds[1]), node('wan-1', 'router', { stackPair: 'wan' }), node('wan-2', 'router', { stackPair: 'wan' }), node('core', 'core-switch'), node('acc-1', 'access-switch'), node('acc-2', 'access-switch')];
      const p = laid(nodes, [cable('isp-1', 'wan-1'), cable('isp-2', 'wan-2'), cable('wan-1', 'wan-2'), cable('wan-1', 'core'), cable('wan-2', 'core'), cable('core', 'acc-1'), cable('core', 'acc-2')]);
      expect([p.x('isp-1'), p.x('isp-2')], kinds.join(' and ')).toEqual([p.x('wan-1'), p.x('wan-2')]);
    }
  });

  it('puts a wireless controller under the core it is plugged into, with a firewall over that or with nothing', () => {
    for (const top of [true, false]) {
      const nodes = [node('core', 'core-switch'), node('wlc', 'wireless-controller'), node('acc-1', 'access-switch'), node('acc-2', 'access-switch'), node('ap-1', 'access-point'), node('ap-2', 'access-point'), ...(top ? [node('fw', 'firewall')] : [])];
      const p = laid(nodes, [cable('core', 'wlc'), cable('core', 'acc-1'), cable('core', 'acc-2'), cable('wlc', 'ap-1'), cable('wlc', 'ap-2'), ...(top ? [cable('fw', 'core')] : [])]);
      expect(p.y('wlc')).toBe(p.y('acc-1'));
      expect(p.y('wlc')).toBeGreaterThan(p.y('core'));
    }
  });

  it('hangs a chain of access switches in even steps, the last like the others', () => {
    for (const n of [2, 4, 6]) {
      const chain = Array.from({ length: n }, (_, i) => `acc-${i + 1}`);
      const p = laid([node('core', 'core-switch'), ...chain.map((c) => node(c, 'access-switch'))], chain.map((c, i) => cable(i ? chain[i - 1]! : 'core', c)));
      const steps = chain.map((c, i) => p.y(c) - p.y(i ? chain[i - 1]! : 'core'));
      expect(new Set(steps).size, steps.join(', ')).toBe(1);
      expect(steps[0]).toBe(TIER_STEP);
    }
  });

  it('turns a pair round where a cable from the inner of the two would run behind the other', () => {
    // Two hub routers side by side, the first of them cabled to a third that
    // stands level with them on the right.
    const nodes = [node('dc', 'firewall'), node('hub-1', 'router', { stackPair: 'hub' }), node('hub-2', 'router', { stackPair: 'hub' }), node('z-east', 'router'), node('sw-1', 'core-switch'), node('sw-2', 'core-switch'), node('sw-e', 'core-switch')];
    const edges = [cable('dc', 'hub-1'), cable('dc', 'hub-2'), cable('dc', 'z-east'), cable('hub-1', 'hub-2'), cable('hub-1', 'z-east'), cable('hub-1', 'sw-1'), cable('hub-2', 'sw-1'), cable('hub-1', 'sw-2'), cable('hub-2', 'sw-2'), cable('z-east', 'sw-e')].map((e) => (e.source === 'dc' ? { ...e, data: { direction: 'reverse' } } as unknown as TopoEdge : e));
    const p = laid(nodes, edges);
    expect(p.y('hub-1')).toBe(p.y('z-east'));
    expect(Math.abs(p.x('hub-1') - p.x('z-east'))).toBeLessThan(Math.abs(p.x('hub-2') - p.x('z-east')));
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
  });

  it('parts more switches on a pair than two rows hold into blocks by the building in their names', () => {
    expect(prefixParts(Array.from({ length: 30 }, (_, i) => `b${Math.floor(i / 10) + 1}-sw-${(i % 10) + 1}`), 12)).toEqual([10, 10, 10]);
    expect(prefixParts(Array.from({ length: 24 }, (_, i) => `hq-b${Math.floor(i / 6) + 1}-sw-${(i % 6) + 1}`), 12)).toEqual([12, 12]);
    expect(prefixParts(Array.from({ length: 50 }, (_, i) => `sw-${i + 1}`), 16)).toEqual([12, 13, 12, 13]);
    const nodes = [node('core-1', 'core-switch', { stackPair: 'core' }), node('core-2', 'core-switch', { stackPair: 'core' })];
    const edges = [cable('core-1', 'core-2')];
    for (let b = 1; b <= 6; b += 1) for (let k = 1; k <= 10; k += 1) {
      nodes.push(node(`b${b}-fl${k}`, 'access-switch'));
      edges.push(cable('core-1', `b${b}-fl${k}`), cable('core-2', `b${b}-fl${k}`));
    }
    const p = laid(nodes, edges);
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
  });

  it('puts the border leaves at the end of the row with the firewalls and the edge routers side by side over them', () => {
    const leaves = ['leaf-1a', 'leaf-1b', 'leaf-2a', 'leaf-2b', 'leaf-3a', 'leaf-3b'];
    const nodes = [
      node('spine-1', 'core-switch'), node('spine-2', 'core-switch'), ...leaves.map((l) => node(l, 'distribution-switch', { stackPair: l.slice(0, -1) })),
      ...['leaf-1a', 'leaf-2a'].flatMap((l) => [node(`${l}-srv-1`, 'server'), node(`${l}-srv-2`, 'server')]),
      node('fw-1', 'firewall', { stackPair: 'fw' }), node('fw-2', 'firewall', { stackPair: 'fw' }), node('edge-1', 'router', { stackPair: 'edge' }), node('edge-2', 'router', { stackPair: 'edge' }),
    ];
    const edges = [
      ...leaves.flatMap((l) => [cable('spine-1', l), cable('spine-2', l)]), cable('leaf-1a', 'leaf-1b'), cable('leaf-2a', 'leaf-2b'), cable('leaf-3a', 'leaf-3b'),
      ...['leaf-1', 'leaf-2'].flatMap((l) => [1, 2].flatMap((k) => [cable(`${l}a`, `${l}a-srv-${k}`), cable(`${l}b`, `${l}a-srv-${k}`)])),
      cable('fw-1', 'fw-2'), cable('fw-1', 'leaf-3a'), cable('fw-2', 'leaf-3b'), cable('edge-1', 'leaf-3a'), cable('edge-2', 'leaf-3b'),
    ];
    const p = laid(nodes, edges);
    for (const l of leaves.slice(0, 4)) expect(p.x(l), l).toBeLessThan(p.x('leaf-3a'));
    for (const id of ['fw-1', 'fw-2', 'edge-1', 'edge-2']) {
      expect(p.y(id), id).toBe(p.y('spine-1'));
      expect(p.x(id), id).toBeGreaterThan(p.x('spine-2'));
    }
  });

  it('sets a firewall pair on a stick level with the cores and next to them', () => {
    const nodes = [
      node('core-1', 'core-switch', { stackPair: 'core' }), node('core-2', 'core-switch', { stackPair: 'core' }),
      node('fw-1', 'firewall', { stackPair: 'fw' }), node('fw-2', 'firewall', { stackPair: 'fw' }),
      node('dist-1', 'distribution-switch', { stackPair: 'dist' }), node('dist-2', 'distribution-switch', { stackPair: 'dist' }),
      node('acc-1', 'access-switch'), node('acc-2', 'access-switch'),
    ];
    const edges = [
      cable('core-1', 'core-2'), cable('fw-1', 'fw-2'), cable('dist-1', 'dist-2'),
      cable('core-1', 'dist-1'), cable('core-2', 'dist-2'), cable('core-1', 'dist-2'), cable('core-2', 'dist-1'),
      cable('fw-1', 'dist-1'), cable('fw-2', 'dist-2'),
      cable('dist-1', 'acc-1'), cable('dist-2', 'acc-1'), cable('dist-1', 'acc-2'), cable('dist-2', 'acc-2'),
    ];
    const p = laid(nodes, edges);
    expect(p.y('fw-1')).toBe(p.y('core-1'));
    expect(p.y('fw-2')).toBe(p.y('core-1'));
    expect(p.y('dist-1')).toBeGreaterThan(p.y('core-1'));
    const gap = Math.min(...['fw-1', 'fw-2'].flatMap((f) => ['core-1', 'core-2'].map((c) => Math.abs(p.x(f) - p.x(c)))));
    expect(gap).toBeLessThan(260);
  });

  it('sets the edge routers of a fabric beside the spines, their provider over them, and the border leaves under both', () => {
    const leaves = ['leaf-1a', 'leaf-1b', 'leaf-2a', 'leaf-2b', 'border-a', 'border-b'];
    const nodes = [
      node('spine-1', 'core-switch'), node('spine-2', 'core-switch'),
      ...leaves.map((l) => node(l, 'distribution-switch', { stackPair: l.slice(0, -1) })),
      node('internet', 'internet'), node('edge-1', 'router', { stackPair: 'edge' }), node('edge-2', 'router', { stackPair: 'edge' }),
    ];
    const edges = [
      ...leaves.flatMap((l) => [cable('spine-1', l), cable('spine-2', l)]),
      cable('leaf-1a', 'leaf-1b'), cable('leaf-2a', 'leaf-2b'), cable('border-a', 'border-b'),
      cable('internet', 'edge-1'), cable('internet', 'edge-2'), cable('edge-1', 'border-a'), cable('edge-2', 'border-b'),
    ];
    const p = laid(nodes, edges);
    expect(p.y('edge-1')).toBe(p.y('spine-1'));
    expect(p.y('internet')).toBe(p.y('edge-1') - TIER_STEP);
    for (const l of leaves) expect(p.y(l), l).toBeGreaterThan(p.y('spine-1'));
    // Next to the spines, not at a corner of the page.
    expect(Math.abs(p.x('edge-1') - p.x('spine-2'))).toBeLessThan(500);
  });

  it('sets many sites in rows of blocks, not in one strip', () => {
    const nodes: TopoNode[] = [];
    const edges: TopoEdge[] = [];
    for (let s = 1; s <= 8; s += 1) {
      const site = `Site ${s}`;
      nodes.push(node(`s${s}-core-1`, 'core-switch', { site, stackPair: `s${s}` }), node(`s${s}-core-2`, 'core-switch', { site, stackPair: `s${s}` }));
      edges.push(cable(`s${s}-core-1`, `s${s}-core-2`));
      for (let a = 1; a <= 6; a += 1) {
        nodes.push(node(`s${s}-acc-${a}`, 'access-switch', { site }));
        edges.push(cable(`s${s}-core-1`, `s${s}-acc-${a}`), cable(`s${s}-core-2`, `s${s}-acc-${a}`));
      }
    }
    const p = laid(nodes, edges);
    const xs = nodes.map((n) => p.x(n.id));
    const ys = nodes.map((n) => p.y(n.id));
    const aspect = (Math.max(...xs) - Math.min(...xs)) / (Math.max(...ys) - Math.min(...ys));
    expect(aspect).toBeLessThanOrEqual(3);
    expect(new Set(Array.from({ length: 8 }, (_, i) => p.y(`s${i + 1}-core-1`))).size).toBeGreaterThan(1);
    // The sites of one row stand level.
    expect(new Set(Array.from({ length: 8 }, (_, i) => p.y(`s${i + 1}-core-1`))).size).toBeLessThanOrEqual(4);
  });

  it('lays a selection out again where it stands when it has room there', () => {
    const f = fixture('2-campus');
    const first = measured(f, tierLayout).after;
    // One building: a distribution pair with everything under it.
    const edges = f.edges as TopoEdge[];
    const under = new Set<string>(['dist-a1', 'dist-a2']);
    const tierOf = (id: string) => (id.startsWith('dist') ? 0 : id.startsWith('acc') ? 1 : 2);
    for (let grew = true; grew; ) {
      grew = false;
      for (const e of edges) {
        for (const [a, b] of [[e.source, e.target], [e.target, e.source]] as const) {
          if (under.has(a) && !under.has(b) && tierOf(b) > tierOf(a) && !b.startsWith('dist') && !b.startsWith('core')) {
            under.add(b);
            grew = true;
          }
        }
      }
    }
    expect(first.some((n) => n.id === 'dist-a1')).toBe(true);
    expect(under.size).toBeGreaterThan(6);
    const picked = first.map((n) => (under.has(n.id) ? ({ ...n, selected: true } as TopoNode) : n));
    const corner = { x: Math.min(...picked.filter((n) => n.selected).map((n) => n.position.x)), y: Math.min(...picked.filter((n) => n.selected).map((n) => n.position.y)) };
    const done = arrangePage(picked, edges, tierLayout);
    expect(done.scope).toBe('selection');
    const at = (id: string) => done.placed.get(id) ?? picked.find((n) => n.id === id)!.position;
    expect(Math.min(...[...under].map((id) => at(id).x))).toBe(corner.x);
    expect(Math.min(...[...under].map((id) => at(id).y))).toBe(corner.y);
    const feet = footprintsOf(picked, edges);
    expect(anyOverlap(picked.map((n) => ({ at: at(n.id), foot: feet.get(n.id)! })))).toBe(false);
  });
});

describe('Arrange by layer where cables run past a device', () => {
  const KINDS = ['straight', 'bezier', 'smoothstep'];
  const styled = (edges: TopoEdge[], pathType: string) => edges.map((e) => ({ ...e, data: { ...e.data, pathType } }) as unknown as TopoEdge);

  it.each(KINDS)('stands a router between a firewall pair and their switch beside the cables, on the side of the firewall it is linked to: %s', (pathType) => {
    const nodes = [node('fw-1', 'firewall', { stackPair: 'fw' }), node('fw-2', 'firewall', { stackPair: 'fw' }), node('rtr', 'router'), node('sw', 'access-switch')];
    const edges = styled([cable('fw-1', 'fw-2'), cable('fw-1', 'sw'), cable('fw-2', 'sw'), cable('sw', 'rtr'), { ...cable('rtr', 'fw-1'), data: { direction: 'forward' } } as unknown as TopoEdge], pathType);
    const p = laid(nodes, edges);
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
    expect(p.y('rtr')).toBeGreaterThan(p.y('fw-1'));
    expect(p.y('sw')).toBeGreaterThan(p.y('rtr'));
    // The switch stays under the pair; the router is the one that goes aside.
    expect(Math.abs(p.x('sw') - (p.x('fw-1') + p.x('fw-2')) / 2)).toBeLessThanOrEqual(1);
    expect(p.x('rtr')).toBeLessThan(p.x('sw'));
    expect(p.x('sw') - p.x('rtr')).toBeLessThan(300);
  });

  it.each(KINDS)('lets the cores\u2019 cables to a switch behind a load balancer or a controller down beside it: %s', (pathType) => {
    const nodes = [node('core-1', 'core-switch', { stackPair: 'core' }), node('core-2', 'core-switch', { stackPair: 'core' }), node('lb', 'load-balancer'), node('wlc', 'wireless-controller'), node('dist-1', 'distribution-switch'), node('dist-2', 'distribution-switch'),
      ...[1, 2, 3, 4, 5, 6].map((i) => node(`acc-${i}`, 'access-switch')), node('cam', 'camera'), node('phone', 'ip-phone'), node('prn', 'printer')];
    const edges = styled([cable('core-1', 'core-2'), ...['dist-1', 'dist-2'].flatMap((d) => [cable('core-1', d), cable('core-2', d)]), cable('core-1', 'lb'), cable('core-2', 'wlc'), cable('core-1', 'acc-5'), cable('core-2', 'acc-6'), cable('lb', 'acc-5'), cable('wlc', 'acc-6'),
      cable('dist-1', 'acc-1'), cable('dist-1', 'acc-2'), cable('dist-2', 'acc-3'), cable('dist-2', 'acc-4'), cable('acc-5', 'cam'), cable('acc-5', 'phone'), cable('acc-6', 'prn')], pathType);
    const p = laid(nodes, edges);
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
    for (const [over, under] of [['lb', 'acc-5'], ['wlc', 'acc-6']] as const) expect(p.y(under)).toBeGreaterThan(p.y(over));
  });

  it('stands two devices one under another aside for a cable past both', () => {
    const nodes = [node('fw', 'firewall'), node('core', 'core-switch'), node('lb', 'load-balancer'), node('acc', 'access-switch'), node('srv', 'server')];
    const edges = [cable('fw', 'core'), cable('core', 'lb'), cable('lb', 'acc'), cable('acc', 'srv'), cable('core', 'srv')];
    const p = laid(nodes, edges);
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
    expect(p.x('srv')).toBe(p.x('core'));
  });

  it('is done in time where cables run past every device of a deep chain', () => {
    const nodes = Array.from({ length: 300 }, (_, i) => node(`c${i}`, i ? 'access-switch' : 'core-switch'));
    const edges = nodes.slice(1).map((n, i) => cable(`c${i}`, n.id));
    for (let i = 0; i + 1 < 300; i += 2) {
      nodes.push(node(`s${i}`, 'server'));
      edges.push(cable(`c${i}`, `s${i}`), cable(`c${i + 1}`, `s${i}`));
    }
    const t0 = performance.now();
    const done = arrangePage(nodes, edges, tierLayout);
    expect(performance.now() - t0).toBeLessThan(within(6000));
    expect(done.placed.size).toBe(nodes.length);
  });
});

describe('Arrange by layer of a ring', () => {
  it('goes down both ways round a ring of switches nobody gave a part to, each on its own side', () => {
    const ring = [1, 2, 3, 4, 5, 6, 7, 8];
    const nodes = [...ring.map((i) => node(`sw-${i}`, 'core-switch', { tags: ['discovered'] })), node('fw', 'firewall')];
    const edges = [...ring.map((i) => cable(`sw-${i}`, `sw-${(i % 8) + 1}`)), cable('fw', 'sw-1')];
    const p = laid(nodes, edges);
    expect(standing(ring.map((i) => `sw-${i}`), p)).toEqual([['sw-1'], ['sw-2', 'sw-8'], ['sw-3', 'sw-7'], ['sw-4', 'sw-6'], ['sw-5']]);
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
  });

  it('stands the two ends of a ring of a few among many next to each other in their row', () => {
    const acc = [1, 2, 3, 4, 5, 6].map((i) => `acc-${i}`);
    const nodes = [node('fw', 'firewall'), node('core', 'core-switch'), ...acc.map((a) => node(a, 'access-switch')), node('ring-1', 'access-switch'), node('ring-2', 'access-switch')];
    const edges = [cable('fw', 'core'), ...acc.map((a) => cable('core', a)), cable('acc-1', 'ring-1'), cable('ring-1', 'ring-2'), cable('ring-2', 'acc-5')];
    const p = laid(nodes, edges);
    const row = standing(acc, p)[0]!;
    expect(Math.abs(row.indexOf('acc-1') - row.indexOf('acc-5')), row.join(' ')).toBe(1);
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
  });
});

describe('Arrange by layer of a ring of redundant pairs', () => {
  it('keeps the two of each pair side by side on it', () => {
    const sites = [1, 2, 3, 4, 5];
    const nodes = sites.flatMap((i) => ['a', 'b'].map((h) => node(`m${i}-${h}`, 'l3-switch', { stackPair: `m${i}` })));
    const edges = sites.flatMap((i) => [cable(`m${i}-a`, `m${i}-b`), cable(`m${i}-b`, `m${(i % 5) + 1}-a`)]);
    const p = laid(nodes, edges);
    for (const i of sites) {
      expect(p.y(`m${i}-a`)).toBe(p.y(`m${i}-b`));
      expect(Math.abs(p.x(`m${i}-a`) - p.x(`m${i}-b`))).toBeLessThan(200);
    }
    expect(everyOver({ nodes, edges }, p.done)).toEqual([]);
  });
});
