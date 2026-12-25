import { describe, expect, it } from 'vitest';

import {
  RING_GAP,
  SLOT_GAP,
  STUB,
  type LinkEnd,
  type Pt,
  type Shape,
  CLOUD_PATH,
  ROUNDED_RADIUS,
  anchorOnOutline,
  canvasShapeOf,
  endAt,
  facingSide,
  laneOffsetSquare,
  layoutLinks,
  layoutLinksAfterDrop,
  layoutLinksAfterMove,
  nextLayoutPass,
  nextRoutes,
  newRouteCache,
  orthoPoints,
  outlineAnchor,
  projectToOutline,
  sameButSelection,
  sameLayout,
  ringSnap,
  sideAt,
  slotPoint,
  squareWaypoints,
} from './linkLayout';
import { linkPath } from './linkPath';
import { flattenPath } from './pathMeasure';
import { nameBlockHeight } from './portLabels';
import { nearestPort, portedOf } from './portPoints';
import { obstaclesFor } from './avoidRoute';
import { SCENARIOS } from './linkLayout.golden';
import GOLDEN from './linkLayout.golden.json';

const glyph = (id: string, x: number, y: number, deviceType = 'access-switch') => ({
  id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType },
});
const link = (id: string, source: string, target: string, data: Record<string, unknown> = {}) => ({
  id, source, target, sourceHandle: 'b', targetHandle: 't', data: { pathType: 'smoothstep', ...data },
});
const layout = (nodes: ReturnType<typeof glyph>[], edges: ReturnType<typeof link>[]) =>
  layoutLinks(nodes, edges, { shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(nodes) });

/** Every run of a corner list is horizontal or vertical. */
const square = (pts: readonly Pt[]) => pts.slice(1).every((p, i) => p.x === pts[i]!.x || p.y === pts[i]!.y);
const onRing = (n: ReturnType<typeof glyph>, p: Pt) =>
  Math.hypot(p.x - (n.position.x + 38), p.y - (n.position.y + 38));

describe('the outline a link meets', () => {
  const ring: Shape = { x: 0, y: 0, w: 76, h: 76, round: true };
  const box: Shape = { x: 0, y: 0, w: 200, h: 100, round: false };

  it('is the ring round a glyph, at any bearing', () => {
    for (const toward of [{ x: 500, y: 38 }, { x: 38, y: -500 }, { x: 400, y: 400 }, { x: -90, y: 12 }]) {
      const p = projectToOutline(ring, toward);
      expect(Math.hypot(p.x - 38, p.y - 38)).toBeCloseTo(38 + RING_GAP, 6);
    }
  });

  it('is the edge of a box', () => {
    expect(projectToOutline(box, { x: 900, y: 50 })).toEqual({ x: 200, y: 50 });
    expect(projectToOutline(box, { x: 100, y: 900 })).toEqual({ x: 100, y: 100 });
  });

  it('names the side a point is on', () => {
    expect(sideAt(ring, { x: 38, y: -6 })).toBe('t');
    expect(sideAt(ring, { x: 82, y: 38 })).toBe('r');
    // Out at the end of a wide box's top edge is still its top.
    expect(sideAt(box, { x: 190, y: 0 })).toBe('t');
  });

  it('saves a ring point as an anchor that comes back to the same place', () => {
    const at = ringSnap(ring, { x: 300, y: 200 });
    const a = outlineAnchor(ring, at);
    // Saved as the point of the box's edge on that bearing, which every copy
    // of the app reads…
    expect(Math.min(a.x, a.y)).toBeGreaterThanOrEqual(0);
    expect(Math.max(a.x, a.y)).toBeLessThanOrEqual(1);
    expect([a.x, a.y].some((v) => v === 0 || v === 1)).toBe(true);
    // …and drawn back on the ring where it was put.
    const back = anchorOnOutline(ring, ring, a);
    expect(back.x).toBeCloseTo(at.x, 6);
    expect(back.y).toBeCloseTo(at.y, 6);
  });

  it('eases a dragged end onto the top, the sides and the diagonals, and nowhere else', () => {
    // Two degrees off straight up lands exactly on the top of the ring.
    const nearTop = ringSnap(ring, { x: 38 + Math.tan((2 * Math.PI) / 180) * 100, y: 38 - 100 });
    expect(nearTop.x).toBeCloseTo(38, 6);
    expect(nearTop.y).toBeCloseTo(-RING_GAP, 6);
    // Twenty degrees off is left where it was put.
    const free = ringSnap(ring, { x: 38 + Math.tan((20 * Math.PI) / 180) * 100, y: 38 - 100 });
    expect(free.x).toBeGreaterThan(50);
  });
});

describe('slots along one side', () => {
  const ring: Shape = { x: 0, y: 0, w: 76, h: 76, round: true };

  it('puts a link on its own in the middle of the side — where the connection dot is', () => {
    expect(slotPoint(ring, 'b', 0, 1)).toEqual({ x: 38, y: 76 + RING_GAP });
    const top = slotPoint(ring, 't', 0, 1);
    expect(top.x).toBeCloseTo(38, 6);
    expect(top.y).toBeCloseTo(-RING_GAP, 6);
  });

  it('spreads several about the middle, in order, all on the ring', () => {
    for (const side of ['t', 'r', 'b', 'l'] as const) {
      const pts = [0, 1, 2, 3].map((i) => slotPoint(ring, side, i, 4));
      const along = side === 't' || side === 'b' ? pts.map((p) => p.x) : pts.map((p) => p.y);
      expect([...along].sort((a, b) => a - b)).toEqual(along);
      for (const p of pts) expect(Math.hypot(p.x - 38, p.y - 38)).toBeCloseTo(44, 6);
      // Neighbours are a slot apart along the arc, give or take its curve.
      expect(Math.hypot(pts[1]!.x - pts[0]!.x, pts[1]!.y - pts[0]!.y)).toBeCloseTo(SLOT_GAP, 0);
    }
  });

  it('never lets a crowded side spill onto the next one', () => {
    const pts = Array.from({ length: 30 }, (_, i) => slotPoint(ring, 'b', i, 30));
    for (const p of pts) expect(sideAt(ring, p)).toBe('b');
  });
});

describe('orthoPoints', () => {
  const end = (x: number, y: number, side: LinkEnd['side']): LinkEnd => ({ x, y, side });

  it('is square whichever sides the two ends are on, wherever they are', () => {
    const sides = ['t', 'r', 'b', 'l'] as const;
    for (const a of sides) for (const b of sides) {
      for (const [x, y] of [[300, 200], [-300, 200], [300, -200], [-300, -200], [10, 200], [300, 5], [0, 0]] as const) {
        const pts = orthoPoints(end(0, 0, a), end(x, y, b));
        expect(square(pts), `${a}->${b} to ${x},${y}`).toBe(true);
        expect(pts[0]).toEqual({ x: 0, y: 0 });
        expect(pts[pts.length - 1]).toEqual({ x, y });
      }
    }
  });

  it('leaves each end straight out before it turns', () => {
    const pts = orthoPoints(end(0, 0, 'b'), end(200, 300, 't'));
    expect(pts[1]!.x).toBe(0);
    expect(pts[1]!.y).toBeGreaterThanOrEqual(STUB);
    expect(pts[pts.length - 2]!.x).toBe(200);
  });

  it('runs its middle along the track it is given', () => {
    const pts = orthoPoints(end(0, 0, 'b'), end(200, 300, 't'), { mid: 120 });
    expect(pts).toEqual([{ x: 0, y: 0 }, { x: 0, y: 120 }, { x: 200, y: 120 }, { x: 200, y: 300 }]);
  });
});

describe('layoutLinks', () => {
  it('meets every glyph on its ring', () => {
    const nodes = [glyph('a', 0, 0), glyph('b', 300, 260), glyph('c', -280, 240)];
    const out = layout(nodes, [link('1', 'a', 'b'), link('2', 'a', 'c'), link('3', 'b', 'c', { pathType: 'bezier' })]);
    for (const [id, s, t] of [['1', nodes[0]!, nodes[1]!], ['2', nodes[0]!, nodes[2]!], ['3', nodes[1]!, nodes[2]!]] as const) {
      expect(onRing(s, out.get(id)!.s)).toBeCloseTo(44, 1);
      expect(onRing(t, out.get(id)!.t)).toBeCloseTo(44, 1);
    }
  });

  it('leaves from the side facing the other device, whatever handle the link was drawn from', () => {
    const out = layout([glyph('a', 0, 0), glyph('b', 600, 20)], [link('1', 'a', 'b')]);
    expect(out.get('1')!.s.side).toBe('r');
    expect(out.get('1')!.t.side).toBe('l');
    expect(facingSide({ x: 0, y: 0, w: 76, h: 76 }, { x: 0, y: -300, w: 76, h: 76 })).toBe('t');
  });

  it('gives parallel links their own ends and keeps them from crossing', () => {
    const out = layout([glyph('a', 0, 0), glyph('b', 0, 400)], [link('1', 'a', 'b'), link('2', 'a', 'b'), link('3', 'a', 'b')]);
    const xs = (which: 's' | 't') => ['1', '2', '3'].map((id) => out.get(id)![which].x);
    expect(new Set(xs('s')).size).toBe(3);
    // The same left-to-right order at both ends.
    expect(xs('s')).toEqual([...xs('s')].sort((p, q) => p - q));
    expect(xs('t')).toEqual([...xs('t')].sort((p, q) => p - q));
  });

  it('orders a fan by where its links go, so none cross on the way out', () => {
    const nodes = [glyph('core', 300, 0), glyph('left', 0, 400), glyph('mid', 300, 400), glyph('right', 600, 400)];
    // Declared out of order on purpose.
    const out = layout(nodes, [link('1', 'core', 'right'), link('2', 'core', 'left'), link('3', 'core', 'mid')]);
    expect(out.get('2')!.s.x).toBeLessThan(out.get('3')!.s.x);
    expect(out.get('3')!.s.x).toBeLessThan(out.get('1')!.s.x);
  });

  it('routes every orthogonal link square, on every arrangement', () => {
    const nodes = [glyph('a', 0, 0), glyph('b', 420, 30), glyph('c', 200, 380), glyph('d', -260, 300), glyph('e', 210, 170)];
    const edges = [];
    let n = 0;
    for (const s of nodes) for (const t of nodes) if (s.id < t.id) for (const kind of ['smoothstep', 'step', 'auto']) edges.push(link(`l${n++}`, s.id, t.id, { pathType: kind }));
    const out = layout(nodes, edges);
    for (const e of edges) expect(square(out.get(e.id)!.points!), e.id).toBe(true);
  });

  it('gives runs that share a channel a track each', () => {
    // Two cores above four access switches: eight links whose middle runs
    // would all lie on the one line halfway down.
    const nodes = [glyph('c1', 150, 0), glyph('c2', 450, 0), ...[0, 1, 2, 3].map((i) => glyph(`a${i}`, i * 200, 400))];
    const edges = [0, 1, 2, 3].flatMap((i) => [link(`x${i}`, 'c1', `a${i}`), link(`y${i}`, 'c2', `a${i}`)]);
    const out = layout(nodes, edges);
    const mids = edges.map((e) => out.get(e.id)!.points!).filter((p) => p.length === 4).map((p) => ({ y: p[1]!.y, lo: Math.min(p[1]!.x, p[2]!.x), hi: Math.max(p[1]!.x, p[2]!.x) }));
    expect(mids.length).toBeGreaterThan(4);
    for (const a of mids) for (const b of mids) {
      if (a === b || a.y !== b.y) continue;
      // Two runs on the same line never overlap along it.
      expect(a.hi <= b.lo || b.hi <= a.lo).toBe(true);
    }
  });

  it('takes an auto link round a device in its way, and keeps it square', () => {
    const nodes = [glyph('a', 0, 0), glyph('wall', 0, 220), glyph('b', 0, 480)];
    const out = layout(nodes, [link('1', 'a', 'b', { pathType: 'auto' })]);
    const pts = out.get('1')!.points!;
    expect(square(pts)).toBe(true);
    // No run passes through the device in between.
    for (let i = 1; i < pts.length; i++) {
      const [p, q] = [pts[i - 1]!, pts[i]!];
      const through = Math.max(p.x, q.x) > 0 && Math.min(p.x, q.x) < 76 && Math.max(p.y, q.y) > 220 && Math.min(p.y, q.y) < 296;
      expect(through, `run ${i}`).toBe(false);
    }
  });

  it('finds the same routes with a cache as without, pass after pass, as a device is dragged', () => {
    const at = (x: number) => [glyph('a', 0, 0), glyph('wall', x, 220), glyph('b', 0, 480), glyph('c', 500, 480)];
    const edges = [link('1', 'a', 'b', { pathType: 'auto' }), link('2', 'a', 'c', { pathType: 'auto' }), link('3', 'a', 'b', { pathType: 'auto' })];
    const routes = newRouteCache();
    for (const x of [0, 10, 40, 200, 400, 200, 0, 0]) {
      const nodes = at(x);
      const cached = layoutLinks(nodes, edges, { shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(nodes), routes });
      const fresh = layout(nodes, edges);
      for (const e of edges) expect(cached.get(e.id)!.points, `link ${e.id} with the wall at ${x}`).toEqual(fresh.get(e.id)!.points);
    }
  });

  it('keeps an end placed by hand where it was put, on the ring', () => {
    // Saved against the box before the ring existed: the middle of the right edge.
    const out = layout([glyph('a', 0, 0), glyph('b', 0, 400)], [link('1', 'a', 'b', { sourceAnchor: { x: 1, y: 0.5 }, pinnedSides: true })]);
    expect(out.get('1')!.s).toEqual({ x: 76 + RING_GAP, y: 38, side: 'r' });
    // …and the end nobody placed still faces its device.
    expect(out.get('1')!.t.side).toBe('t');
  });
});

describe('a route bent by hand', () => {
  const s: LinkEnd = { x: 0, y: 0, side: 'b' };
  const t: LinkEnd = { x: 300, y: 400, side: 't' };

  it('stays square when its ends have moved since it was bent', () => {
    // Bent when the ends were at x = 20 and x = 280.
    const saved = [{ x: 20, y: 150 }, { x: 280, y: 150 }];
    const pts = [s, ...squareWaypoints(s, saved, t), t];
    expect(square(pts)).toBe(true);
    expect(pts[1]).toEqual({ x: 0, y: 150 });
    expect(pts[2]).toEqual({ x: 300, y: 150 });
  });

  it('draws no slanted run for any saved route', () => {
    for (const saved of [[{ x: 50, y: 90 }], [{ x: 20, y: 150 }, { x: 280, y: 150 }], [{ x: 40, y: 80 }, { x: 40, y: 200 }, { x: 250, y: 200 }], [{ x: 10, y: 60 }, { x: 150, y: 90 }, { x: 290, y: 300 }]]) {
      expect(square([s, ...squareWaypoints(s, saved, t), t]), JSON.stringify(saved)).toBe(true);
    }
    expect(linkPath('smoothstep', { s, t, points: null }, [{ x: 20, y: 150 }, { x: 280, y: 150 }]).path.startsWith('M0,0L0,')).toBe(true);
  });

  it('shifts a routed link into its lane without slanting the ends', () => {
    const route = [{ x: 0, y: 0 }, { x: 0, y: 100 }, { x: 200, y: 100 }, { x: 200, y: 300 }];
    const shifted = laneOffsetSquare(route, 10);
    expect(square(shifted)).toBe(true);
    expect(shifted[0]).toEqual(route[0]);
    expect(shifted[shifted.length - 1]).toEqual(route[route.length - 1]);
    expect(shifted[1]!.y).not.toBe(100);
  });
});

describe('several links between the same two devices', () => {
  const apart = (a: Pt, b: Pt) => Math.hypot(a.x - b.x, a.y - b.y);
  const KINDS = ['straight', 'bezier', 'smoothstep', 'step', 'auto', 'avoid'];
  const PLACES: [number, number][] = [[400, 0], [400, 30], [400, 300], [0, 300], [120, 60]];

  it('never lie on top of each other when both were dropped on the same connection points', () => {
    for (const pathType of KINDS) {
      for (const [x, y] of PLACES) {
        const nodes = [glyph('a', 0, 0), glyph('b', x, y)];
        const held = { pathType, sourceAnchor: { x: 1, y: 0.5 }, targetAnchor: { x: 0, y: 0.5 }, pinnedSides: true };
        const out = layout(nodes, [link('e1', 'a', 'b', held), link('e2', 'a', 'b', held), link('e3', 'b', 'a', { ...held, sourceAnchor: held.targetAnchor, targetAnchor: held.sourceAnchor })]);
        const [l1, l2, l3] = [out.get('e1')!, out.get('e2')!, out.get('e3')!];
        const where = `${pathType} at ${x},${y}`;
        expect(apart(l1.s, l2.s), where).toBeGreaterThanOrEqual(SLOT_GAP - 2);
        expect(apart(l1.t, l2.t), where).toBeGreaterThanOrEqual(SLOT_GAP - 2);
        // The one drawn the other way round is the same pair of devices.
        expect(apart(l3.t, l1.s), where).toBeGreaterThanOrEqual(SLOT_GAP - 2);
        expect(apart(l3.t, l2.s), where).toBeGreaterThanOrEqual(SLOT_GAP - 2);
        // Still on the ring.
        for (const end of [l1.s, l2.s, l3.t]) expect(onRing(nodes[0]!, end), where).toBeCloseTo(38 + RING_GAP, 0);
      }
    }
  });

  it('keep clear of one placed by hand where another lands there by itself', () => {
    const nodes = [glyph('a', 0, 0), glyph('b', 400, 0)];
    const out = layout(nodes, [
      link('e1', 'a', 'b', { pathType: 'straight', sourceAnchor: { x: 1, y: 0.5 }, targetAnchor: { x: 0, y: 0.5 }, pinnedSides: true }),
      link('e2', 'a', 'b', { pathType: 'straight' }),
    ]);
    expect(apart(out.get('e1')!.s, out.get('e2')!.s)).toBeGreaterThanOrEqual(SLOT_GAP - 2);
    expect(apart(out.get('e1')!.t, out.get('e2')!.t)).toBeGreaterThanOrEqual(SLOT_GAP - 2);
  });

  it('a hand-placed end with no other end near it stays exactly where it was put', () => {
    const nodes = [glyph('a', 0, 0), glyph('b', 400, 0), glyph('c', 400, 300)];
    const held = { pathType: 'straight', sourceAnchor: { x: 1, y: 0.5 }, targetAnchor: { x: 0, y: 0.5 }, pinnedSides: true };
    const alone = layout(nodes, [link('e1', 'a', 'b', held)]).get('e1')!;
    // Another link placed by hand elsewhere on the same device moves nothing.
    const withOther = layout(nodes, [link('e1', 'a', 'b', held), link('e2', 'a', 'c', { ...held, sourceAnchor: { x: 0.5, y: 1 } })]).get('e1')!;
    expect(withOther.s).toEqual(alone.s);
    expect(withOther.t).toEqual(alone.t);
  });
});

describe('a hand-placed end is a bearing from its device\'s centre', () => {
  const apart = (a: Pt, b: Pt) => Math.hypot(a.x - b.x, a.y - b.y);
  type Golden = Record<string, { s: LinkEnd; t: LinkEnd }>;
  const golden = GOLDEN as unknown as Golden;
  /** The ends that move on purpose: an anchor saved round a glyph and read on
   *  a card (or a port's point, which is inside the box), a port end whose
   *  coordinate has gone stale, and hand-placed ends on top of each other. */
  const intended = (style: string, scenario: string, edge: string, end: 's' | 't') =>
    (style === 'card' && /^(ring anchor|port end)/.test(scenario) && !(scenario.startsWith('port end ') && edge === 'e2' && end === 's')) ||
    (style === 'glyph' && scenario.startsWith('port end stale') && end === 's') ||
    scenario.startsWith('hand ends overlapping');

  it('draws every end saved today where it drew, apart from the changes meant', () => {
    let compared = 0;
    for (const style of ['glyph', 'card'] as const) {
      for (const sc of SCENARIOS) {
        const lay = layoutLinks(sc.nodes, sc.edges, { shapeOf: canvasShapeOf(style) });
        for (const e of sc.edges) {
          for (const end of ['s', 't'] as const) {
            if (intended(style, sc.name, e.id, end)) continue;
            const was = golden[`${style}|${sc.name}|${e.id}`]![end];
            const now = lay.get(e.id)![end];
            const where = `${style} ${sc.name} ${e.id}.${end}`;
            expect(apart(now, was), where).toBeLessThanOrEqual(0.01);
            expect(now.side, where).toBe(was.side);
            compared++;
          }
        }
      }
    }
    expect(compared).toBeGreaterThan(200);
  });

  it('lands a ring anchor on the edge of a box when the page is switched to cards', () => {
    // Saved round a glyph: 6 px outside the box, on the right-hand side.
    const nodes = [glyph('a', 0, 0), glyph('b', 300, 200)];
    const out = layoutLinks(nodes, [link('e1', 'a', 'b', { pathType: 'straight', sourceAnchor: { x: (76 + RING_GAP) / 76, y: 0.5 }, pinnedSides: true })], { shapeOf: canvasShapeOf('card') });
    expect(out.get('e1')!.s).toEqual({ x: 76, y: 38, side: 'r' });
    // …and back on the ring, on the same bearing, as a glyph.
    const back = layout(nodes, [link('e1', 'a', 'b', { pathType: 'straight', sourceAnchor: { x: 1, y: 0.5 }, pinnedSides: true })]);
    expect(back.get('e1')!.s).toEqual({ x: 76 + RING_GAP, y: 38, side: 'r' });
  });

  it('keeps a bearing however far from the edge the anchor was saved', () => {
    // An anchor inside the box, as a port's point is, on a card.
    const nodes = [glyph('a', 0, 0), glyph('b', 300, 300)];
    const out = layoutLinks(nodes, [link('e1', 'a', 'b', { pathType: 'straight', sourceAnchor: { x: 0.75, y: 0.75 }, pinnedSides: true })], { shapeOf: canvasShapeOf('card') });
    expect(out.get('e1')!.s).toMatchObject({ x: 76, y: 76 });
  });

  it('draws a port end at its port when the saved coordinate has gone stale', () => {
    const ported = { portCount: 4, portNaming: 'Gi1/0/{n}' };
    const a = glyph('a', 0, 0);
    const nodes = [{ ...a, data: { ...a.data, ...ported } }, glyph('b', 0, 300)];
    const current = { pathType: 'straight', sourceAnchor: { x: 0.6125, y: 0.7 }, sourcePortLabel: 'Gi1/0/3', pinnedSides: true };
    const stale = { ...current, sourceAnchor: { x: 0.6375, y: 0.85 } };
    const want = layout(nodes, [link('e1', 'a', 'b', current)]).get('e1')!.s;
    const got = layout(nodes, [link('e1', 'a', 'b', stale)]).get('e1')!.s;
    expect(apart(got, want)).toBeLessThanOrEqual(0.01);
    expect(got.side).toBe('b');
    // On the ring, on the bearing of port 3 along the bottom of the tile.
    expect(onRing(nodes[0]!, got)).toBeCloseTo(38 + RING_GAP, 1);
    // A label that names no port leaves the coordinate in charge.
    const none = layout(nodes, [link('e1', 'a', 'b', { ...stale, sourcePortLabel: 'Po1' })]).get('e1')!.s;
    expect(apart(none, got)).toBeGreaterThan(1);
  });

  it('keeps a port end dragged off its port where it was let go', () => {
    // Dragged along the ring and let go away from every port: the anchor is
    // the point of the box's edge on that bearing, and the label stays.
    const ported = { portCount: 4, portNaming: 'Gi1/0/{n}' };
    const a = glyph('a', 0, 0);
    const nodes = [{ ...a, data: { ...a.data, ...ported } }, glyph('b', 300, 0)];
    const placed = { pathType: 'straight', sourceAnchor: { x: 1, y: 0.1 }, pinnedSides: true };
    const free = layout(nodes, [link('e1', 'a', 'b', placed)]).get('e1')!.s;
    const labelled = layout(nodes, [link('e1', 'a', 'b', { ...placed, sourcePortLabel: 'Gi1/0/3' })]).get('e1')!.s;
    expect(apart(labelled, free)).toBeLessThanOrEqual(0.01);
    expect(labelled.side).toBe(free.side);
  });

  it('keeps a port end slid off its port on an imported icon where it was let go', () => {
    // Slid round the ring of a device drawn with an imported icon and let go
    // near the top of its right-hand side: what is saved is the point of the
    // box's edge on that bearing, as on a glyph, and the port label stays.
    const ported = { portCount: 4, portNaming: 'Gi1/0/{n}', imageDataUrl: 'data:image/svg+xml;base64,AAAA' };
    const a = glyph('a', 0, 0);
    const nodes = [{ ...a, data: { ...a.data, ...ported } }, glyph('b', 300, 0)];
    const placed = { pathType: 'straight', sourceAnchor: { x: 1, y: 0.024 }, pinnedSides: true };
    const free = layout(nodes, [link('e1', 'a', 'b', placed)]).get('e1')!.s;
    const labelled = layout(nodes, [link('e1', 'a', 'b', { ...placed, sourcePortLabel: 'Gi1/0/3' })]).get('e1')!.s;
    expect(apart(labelled, free)).toBeLessThanOrEqual(0.01);
    expect(labelled.side).toBe(free.side);
  });

  it('lands an end dropped on an imported icon\'s port on that port', () => {
    // What a drop on port 3 along the bottom of the icon saves.
    const ported = { portCount: 4, portNaming: 'Gi1/0/{n}', imageDataUrl: 'data:image/svg+xml;base64,AAAA' };
    const a = glyph('a', 0, 0);
    const nodes = [{ ...a, data: { ...a.data, ...ported } }, glyph('b', 300, 0)];
    const shape = canvasShapeOf('glyph')(nodes[0] as never);
    const dropped = nearestPort(shape, portedOf(nodes[0]!.data as never), { x: 76 * (2.5 / 4), y: 79 }, 14)!;
    expect(dropped.k).toBe(3);
    const got = layout(nodes, [link('e1', 'a', 'b', { pathType: 'straight', sourceAnchor: dropped.anchor, sourcePortLabel: 'Gi1/0/3', pinnedSides: true })]).get('e1')!.s;
    expect(got.side).toBe('b');
    expect(Math.atan2(got.y - 38, got.x - 38)).toBeCloseTo(Math.atan2(76 - 38, 47.5 - 38), 3);
  });

  it('keeps ends wired from the middle of a drawn shape at its middle', () => {
    const hub = { id: 'h', type: 'device', position: { x: 0, y: 0 }, width: 200, height: 100, data: { label: 'h', deviceType: 'rectangle' } };
    const nodes = [hub, glyph('b', 400, 0), glyph('c', 400, 300)] as ReturnType<typeof glyph>[];
    const fromMiddle = { pathType: 'straight', sourceAnchor: { x: 0.5, y: 0.5 }, pinnedSides: true };
    const one = layout(nodes, [link('e1', 'h', 'b', fromMiddle)]).get('e1')!.s;
    expect(one).toMatchObject({ x: 100, y: 50 });
    const two = layout(nodes, [link('e1', 'h', 'b', fromMiddle), link('e2', 'h', 'c', fromMiddle)]);
    expect(two.get('e1')!.s).toMatchObject({ x: 100, y: 50 });
    expect(two.get('e2')!.s).toMatchObject({ x: 100, y: 50 });
  });

  it('lands a port end on an imported icon\'s port, laid along its square', () => {
    const ported = { portCount: 4, portNaming: 'Gi1/0/{n}', imageDataUrl: 'data:image/svg+xml;base64,AAAA' };
    const a = glyph('a', 0, 0);
    const nodes = [{ ...a, data: { ...a.data, ...ported } }, glyph('b', 0, 300)];
    // A link labelled with port 3, its coordinate saved anywhere along the
    // bottom, a hair inside the square as a drop on a port saves it.
    const data = { pathType: 'straight', sourceAnchor: { x: 0.5, y: 0.998 }, sourcePortLabel: 'Gi1/0/3', pinnedSides: true };
    const got = layout(nodes, [link('e1', 'a', 'b', data)]).get('e1')!.s;
    expect(got.side).toBe('b');
    // On the ring, on the bearing of port 3 along the bottom of the square:
    // (47.5, 76) seen from the centre (38, 38).
    expect(onRing(nodes[0]!, got)).toBeCloseTo(38 + RING_GAP, 1);
    const bearing = Math.atan2(got.y - 38, got.x - 38);
    expect(bearing).toBeCloseTo(Math.atan2(76 - 38, 47.5 - 38), 3);
    // Another port is another place: the label decides, not the coordinate.
    const port1 = layout(nodes, [link('e1', 'a', 'b', { ...data, sourcePortLabel: 'Gi1/0/1' })]).get('e1')!.s;
    expect(port1.x).toBeLessThan(38);
    expect(apart(port1, got)).toBeGreaterThan(20);
  });

  it('spreads hand-placed ends that sit on top of each other, in bearing order', () => {
    const nodes = [glyph('a', 0, 0), glyph('b', 300, -100), glyph('c', 300, 200), glyph('d', 300, 50)];
    const at = (y: number) => ({ pathType: 'straight', sourceAnchor: { x: 1, y }, pinnedSides: true });
    // Three ends within a slot of one another down a's right-hand side.
    const out = layout(nodes, [link('e1', 'a', 'b', at(0.48)), link('e2', 'a', 'c', at(0.55)), link('e3', 'a', 'd', at(0.5))]);
    const [e1, e3, e2] = [out.get('e1')!.s, out.get('e3')!.s, out.get('e2')!.s];
    expect(apart(e1, e3)).toBeGreaterThanOrEqual(SLOT_GAP - 0.5);
    expect(apart(e3, e2)).toBeGreaterThanOrEqual(SLOT_GAP - 0.5);
    // In the order they were placed, top to bottom, and still on the ring.
    expect(e1.y).toBeLessThan(e3.y);
    expect(e3.y).toBeLessThan(e2.y);
    for (const p of [e1, e2, e3]) expect(onRing(nodes[0]!, p)).toBeCloseTo(38 + RING_GAP, 1);
    for (const p of [e1, e2, e3]) expect(p.side).toBe('r');
    // About where the three were.
    expect((e1.y + e2.y + e3.y) / 3).toBeCloseTo(76 * (0.48 + 0.55 + 0.5) / 3, 0);
  });

  it('spreads hand-placed ends on a box along its edge', () => {
    const nodes = [glyph('a', 0, 0), glyph('b', 300, 0), glyph('c', 300, 200)];
    const at = (x: number) => ({ pathType: 'straight', sourceAnchor: { x, y: 1 }, pinnedSides: true });
    const out = layoutLinks(nodes, [link('e1', 'a', 'b', at(0.5)), link('e2', 'a', 'c', at(0.5))], { shapeOf: canvasShapeOf('card') });
    expect(out.get('e1')!.s).toEqual({ x: 38 - SLOT_GAP / 2, y: 76, side: 'b' });
    expect(out.get('e2')!.s).toEqual({ x: 38 + SLOT_GAP / 2, y: 76, side: 'b' });
  });
});

describe('drawn shapes are met on the outline that is drawn', () => {
  const W = 168;
  const H = 92;
  const at = (outline: Shape['outline']): Shape => ({ x: 100, y: 50, w: W, h: H, round: false, outline });
  const c = { x: 100 + W / 2, y: 50 + H / 2 };
  const bearings = Array.from({ length: 72 }, (_, i) => (i * 5 * Math.PI) / 180 + 0.013);
  const toward = (a: number) => ({ x: c.x + Math.cos(a) * 500, y: c.y + Math.sin(a) * 500 });

  /** How far a point is from each outline, worked out on its own here. */
  const off: Record<string, (p: Pt) => number> = {
    ellipse: (p) => (Math.hypot((p.x - c.x) / (W / 2), (p.y - c.y) / (H / 2)) - 1) * Math.min(W, H) / 2,
    diamond: (p) => {
      // The box turned a quarter of a right angle clockwise, back in its own frame.
      const u = ((p.x - c.x) + (p.y - c.y)) * Math.SQRT1_2;
      const v = ((p.y - c.y) - (p.x - c.x)) * Math.SQRT1_2;
      return Math.max(Math.abs(u) - W / 2, Math.abs(v) - H / 2);
    },
    rounded: (p) => {
      const r = ROUNDED_RADIUS;
      const qx = Math.abs(p.x - c.x) - (W / 2 - r);
      const qy = Math.abs(p.y - c.y) - (H / 2 - r);
      return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
    },
    cloud: (p) => {
      // The path itself, cut far finer than the layout cuts it.
      const n = (CLOUD_PATH.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
      const pts: Pt[] = [{ x: n[0]!, y: n[1]! }];
      for (let i = 2; i + 5 < n.length; i += 6) {
        const a = pts[pts.length - 1]!;
        for (let k = 1; k <= 2000; k++) {
          const t = k / 2000;
          const u = 1 - t;
          pts.push({
            x: u * u * u * a.x + 3 * u * u * t * n[i]! + 3 * u * t * t * n[i + 2]! + t * t * t * n[i + 4]!,
            y: u * u * u * a.y + 3 * u * u * t * n[i + 1]! + 3 * u * t * t * n[i + 3]! + t * t * t * n[i + 5]!,
          });
        }
      }
      let best = Infinity;
      for (let i = 0; i < pts.length; i++) {
        const a = { x: 100 + pts[i]!.x * (W / 200), y: 50 + pts[i]!.y * (H / 100) };
        const b0 = pts[(i + 1) % pts.length]!;
        const b = { x: 100 + b0.x * (W / 200), y: 50 + b0.y * (H / 100) };
        const ex = b.x - a.x;
        const ey = b.y - a.y;
        const l = ex * ex + ey * ey;
        const t = l === 0 ? 0 : Math.max(0, Math.min(1, ((p.x - a.x) * ex + (p.y - a.y) * ey) / l));
        best = Math.min(best, Math.hypot(a.x + ex * t - p.x, a.y + ey * t - p.y));
      }
      return best;
    },
  };

  for (const outline of ['ellipse', 'diamond', 'rounded', 'cloud'] as const) {
    it(`puts a ${outline}'s points on its outline, at every bearing`, () => {
      const s = at(outline);
      for (const a of bearings) {
        const p = projectToOutline(s, toward(a));
        expect(Math.abs(off[outline]!(p)), `${outline} at ${(a * 180 / Math.PI).toFixed(1)}°`).toBeLessThanOrEqual(0.01);
        // On the bearing it was asked for.
        expect(Math.abs(Math.atan2(p.y - c.y, p.x - c.x) - Math.atan2(Math.sin(a), Math.cos(a))) % (2 * Math.PI)).toBeLessThan(1e-6);
      }
    });

    it(`spreads a ${outline}'s slots along its outline, a slot apart, in order`, () => {
      const s = at(outline);
      for (const side of ['t', 'r', 'b', 'l'] as const) {
        const slots = [0, 1, 2, 3].map((i) => slotPoint(s, side, i, 4));
        for (const p of slots) expect(Math.abs(off[outline]!(p)), `${outline} ${side}`).toBeLessThanOrEqual(0.01);
        for (let i = 1; i < slots.length; i++) {
          const d = Math.hypot(slots[i]!.x - slots[i - 1]!.x, slots[i]!.y - slots[i - 1]!.y);
          expect(d, `${outline} ${side} ${i}`).toBeGreaterThan(SLOT_GAP * 0.85);
          expect(d, `${outline} ${side} ${i}`).toBeLessThanOrEqual(SLOT_GAP + 0.01);
          // Along +x on a top or bottom, along +y on a left or right.
          if (side === 't' || side === 'b') expect(slots[i]!.x).toBeGreaterThan(slots[i - 1]!.x);
          else expect(slots[i]!.y).toBeGreaterThan(slots[i - 1]!.y);
        }
      }
    });

    it(`lays links out on a drawn ${outline}`, () => {
      const deviceType = { ellipse: 'circle', diamond: 'diamond', rounded: 'rounded', cloud: 'cloud' }[outline];
      const shapeNode = { id: 's', type: 'device', position: { x: 100, y: 50 }, width: W, height: H, data: { label: 's', deviceType } };
      for (const style of ['glyph', 'card'] as const) {
        expect(canvasShapeOf(style)(shapeNode).outline).toBe(outline);
        const nodes = [shapeNode, glyph('a', 600, 400), glyph('b', 600, 0), glyph('c', -300, 40)];
        const out = layoutLinks(nodes, [
          link('e1', 's', 'a', { pathType: 'straight' }),
          link('e2', 's', 'b', { pathType: 'bezier', sourceAnchor: { x: 1, y: 0 }, pinnedSides: true }),
          link('e3', 'c', 's', { pathType: 'smoothstep' }),
          link('e4', 'c', 's', { pathType: 'smoothstep' }),
        ], { shapeOf: canvasShapeOf(style) });
        for (const [id, end] of [['e1', 's'], ['e2', 's'], ['e3', 't'], ['e4', 't']] as const) {
          expect(Math.abs(off[outline]!(out.get(id)![end])), `${style} ${id}`).toBeLessThanOrEqual(0.01);
        }
        // Two links on one side are a slot apart along it.
        expect(Math.hypot(out.get('e3')!.t.x - out.get('e4')!.t.x, out.get('e3')!.t.y - out.get('e4')!.t.y)).toBeGreaterThan(SLOT_GAP * 0.85);
      }
    });
  }

  it('leaves a rectangle, a card and a note on their boxes, as before', () => {
    const rect = { id: 's', type: 'device', position: { x: 0, y: 0 }, width: W, height: H, data: { label: 's', deviceType: 'rectangle' } };
    const note = { id: 'n', type: 'note', position: { x: 0, y: 0 }, width: W, height: H, data: {} };
    expect(canvasShapeOf('glyph')(rect)).toEqual({ x: 0, y: 0, w: W, h: H, round: false });
    expect(canvasShapeOf('card')(note)).toEqual({ x: 0, y: 0, w: W, h: H, round: false });
    expect(canvasShapeOf('card')(glyph('g', 0, 0))).toEqual({ x: 0, y: 0, w: 76, h: 76, round: false });
  });

  it('gives an end the outline\'s normal where it is not square to its side', () => {
    const ring: Shape = { x: 0, y: 0, w: 76, h: 76, round: true };
    const diag = projectToOutline(ring, { x: 200, y: 200 });
    const end = endAt(ring, diag, sideAt(ring, diag));
    expect(end.n!.x).toBeCloseTo(Math.SQRT1_2, 3);
    expect(end.n!.y).toBeCloseTo(Math.SQRT1_2, 3);
    // At the middle of a side the normal is the side's own way out, and is
    // not written.
    expect(endAt(ring, { x: 76 + RING_GAP, y: 38 }, 'r').n).toBeUndefined();
    expect(endAt(at('diamond'), projectToOutline(at('diamond'), { x: c.x + 1, y: c.y + 1 }), 'r').n).toBeDefined();
  });
});

describe('sameButSelection', () => {
  const pos = { x: 1, y: 2 };
  const data = { label: 'a' };
  const a = [{ id: 'a', position: pos, data }, { id: 'b', position: pos, data, selected: true }];

  it('takes a list whose objects differ only in being selected as the same page', () => {
    expect(sameButSelection(a, a)).toBe(true);
    expect(sameButSelection(a, [{ ...a[0]!, selected: true }, { ...a[1]!, selected: false }])).toBe(true);
    expect(sameButSelection(a, [a[0]!, { id: 'b', position: pos, data }])).toBe(true);
  });

  it('tells a page that changed in anything else', () => {
    expect(sameButSelection(a, [a[0]!])).toBe(false);
    expect(sameButSelection(a, [{ ...a[0]!, position: { x: 1, y: 2 } }, a[1]!])).toBe(false);
    expect(sameButSelection(a, [{ ...a[0]!, data: { label: 'a' } }, a[1]!])).toBe(false);
    expect(sameButSelection(a, [{ ...a[0]!, width: 80 }, a[1]!])).toBe(false);
    expect(sameButSelection(a, [a[1]!, a[0]!])).toBe(false);
  });

  it('lays out the same whichever of the two it is given', () => {
    const nodes = [
      { id: 'r1', type: 'device', position: { x: 0, y: 0 }, data: { label: 'r1', deviceType: 'router' } },
      { id: 'r2', type: 'device', position: { x: 300, y: 80 }, data: { label: 'r2', deviceType: 'router' } },
    ];
    const edges = [{ id: 'e', source: 'r1', target: 'r2', data: {} }];
    const opts = () => ({ shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(nodes) });
    const picked = nodes.map((n, i) => (i === 0 ? { ...n, selected: true } : n));
    expect(sameButSelection(nodes, picked)).toBe(true);
    expect(layoutLinks(picked as never, edges as never, opts())).toEqual(layoutLinks(nodes as never, edges as never, opts()));
  });
});

describe('layoutLinksAfterMove', () => {
  // A seeded page: devices on a loose grid, links between near ones, curved,
  // straight and square, some with an end placed by hand.
  const page = (seed: number) => {
    let x = seed;
    const rnd = () => {
      x = (x * 1103515245 + 12345) % 2147483648;
      return x / 2147483648;
    };
    const nodes = Array.from({ length: 30 }, (_, i) => ({
      id: `n${i}`,
      type: 'device',
      position: { x: (i % 6) * 220 + Math.round(rnd() * 60), y: Math.floor(i / 6) * 180 + Math.round(rnd() * 60) },
      width: 76,
      height: 76,
      data: { label: `n${i}`, deviceType: rnd() < 0.5 ? 'router' : 'switch' },
    }));
    const kinds = ['bezier', 'smoothstep', 'straight', 'step'] as const;
    const edges: { id: string; source: string; target: string; data: Record<string, unknown> }[] = [];
    for (let i = 0; i < 70; i++) {
      const a = Math.floor(rnd() * 30);
      const b = Math.min(29, Math.max(0, a + [1, 6, 7, 5, -1][Math.floor(rnd() * 5)]!));
      if (a === b) continue;
      const data: Record<string, unknown> = { pathType: kinds[Math.floor(rnd() * kinds.length)] };
      if (rnd() < 0.15) data.sourceAnchor = { x: 0, y: 0.5 };
      edges.push({ id: `e${i}`, source: `n${a}`, target: `n${b}`, data });
    }
    return { nodes, edges, rnd };
  };
  const opts = () => ({ shapeOf: canvasShapeOf('glyph') });

  for (const seed of [1, 7, 42, 99, 1234]) {
    it(`keeps every link without a moved end as it was, and places the moved links' ends as a full pass does (seed ${seed})`, () => {
      const { nodes, edges, rnd } = page(seed);
      const base = { nodes, layout: layoutLinks(nodes, edges, opts()) };
      const movedIds = new Set([`n${Math.floor(rnd() * 30)}`, `n${Math.floor(rnd() * 30)}`]);
      // As a drag hands them in: copies of every device, the moved ones elsewhere.
      const after = nodes.map((n) => (movedIds.has(n.id) ? { ...n, position: { x: n.position.x + 37, y: n.position.y - 91 } } : { ...n, position: { ...n.position } }));
      const frozen = layoutLinksAfterMove(base, after, edges, opts());
      const full = layoutLinks(after, edges, opts());
      expect([...frozen.keys()].sort()).toEqual([...full.keys()].sort());
      let movedLinks = 0;
      for (const e of edges) {
        const mine = movedIds.has(e.source) || movedIds.has(e.target);
        if (!mine) {
          expect(frozen.get(e.id)).toBe(base.layout.get(e.id));
          continue;
        }
        movedLinks++;
        const f = frozen.get(e.id)!;
        const g = full.get(e.id)!;
        expect({ s: f.s, t: f.t, sBottom: f.sBottom, tBottom: f.tBottom }).toEqual({ s: g.s, t: g.t, sBottom: g.sBottom, tBottom: g.tBottom });
        if (e.data.pathType === 'bezier' || e.data.pathType === 'straight') expect(f).toEqual(g);
      }
      expect(movedLinks).toBeGreaterThan(0);
    });
  }

  it('is the layout it was given when nothing moved, and a full pass when the devices are not the same', () => {
    const { nodes, edges } = page(5);
    const base = { nodes, layout: layoutLinks(nodes, edges, opts()) };
    const same = layoutLinksAfterMove(base, nodes.map((n) => ({ ...n })), edges, opts());
    for (const [id, lay] of base.layout) expect(same.get(id)).toBe(lay);
    const fewer = nodes.slice(1);
    expect(layoutLinksAfterMove(base, fewer, edges, opts())).toEqual(layoutLinks(fewer, edges, opts()));
  });
});

describe('layoutLinksAfterDrop', () => {
  // A seeded page of curved and straight links: devices on a loose grid,
  // some with ports, links between near ones, some ends placed by hand or
  // pinned, some links twice between the same two, some cables written
  // into the page twice.
  const page = (seed: number, kinds: readonly string[] = ['bezier', 'straight']) => {
    let x = seed;
    const rnd = () => {
      x = (x * 1103515245 + 12345) % 2147483648;
      return x / 2147483648;
    };
    const nodes = Array.from({ length: 48 }, (_, i) => ({
      id: `n${i}`,
      type: 'device',
      position: { x: (i % 8) * 220 + Math.round(rnd() * 60), y: Math.floor(i / 8) * 180 + Math.round(rnd() * 60) },
      width: 76,
      height: 76,
      data: { label: `n${i}`, deviceType: (['router', 'access-switch', 'access-switch', 'cloud', 'diamond', 'rectangle'] as const)[Math.floor(rnd() * 6)]!, ...(rnd() < 0.3 ? { portCount: 24, portNaming: 'Gi1/0/{n}' } : {}) },
    }));
    const edges: { id: string; source: string; target: string; sourceHandle?: string; targetHandle?: string; data: Record<string, unknown> }[] = [];
    for (let i = 0; i < 130; i++) {
      const a = Math.floor(rnd() * 48);
      const b = Math.min(47, Math.max(0, a + [1, 8, 9, 7, -1, -8, 2, 16][Math.floor(rnd() * 8)]!));
      if (a === b) continue;
      const data: Record<string, unknown> = { pathType: kinds[Math.floor(rnd() * kinds.length)] };
      const roll = rnd();
      if (roll < 0.12) data.sourceAnchor = { x: 0, y: 0.5 };
      else if (roll < 0.2) data.targetAnchor = { x: 0.5, y: 1 };
      else if (roll < 0.28) data.pinnedSides = true;
      else if (roll < 0.4) data.sourcePortLabel = `Gi1/0/${1 + Math.floor(rnd() * 24)}`;
      edges.push({ id: `e${i}`, source: `n${a}`, target: `n${b}`, sourceHandle: 'r', targetHandle: 'l', data });
      // The same two devices again; or the very same cable, either way round.
      if (rnd() < 0.15) edges.push({ id: `e${i}b`, source: `n${a}`, target: `n${b}`, data: { ...data } });
      if (rnd() < 0.08) edges.push({ id: `e${i}c`, source: `n${b}`, target: `n${a}`, data: { pathType: data.pathType, sourcePortLabel: 'Gi1/0/3', targetPortLabel: 'Gi1/0/4' } }, { id: `e${i}d`, source: `n${a}`, target: `n${b}`, data: { pathType: data.pathType, sourcePortLabel: 'Gi1/0/4', targetPortLabel: 'Gi1/0/3' } });
    }
    return { nodes, edges, rnd };
  };
  const opts = (style: 'glyph' | 'card' = 'glyph') => ({ shapeOf: canvasShapeOf(style) });
  const move = (nodes: ReturnType<typeof page>['nodes'], ids: ReadonlySet<string>, dx: number, dy: number) =>
    nodes.map((n) => (ids.has(n.id) ? { ...n, position: { x: n.position.x + dx, y: n.position.y + dy } } : n));

  for (const seed of [1, 7, 42, 99, 1234, 2026, 31337, 500, 501, 502, 503, 504]) {
    it(`is the layout a full pass gives, from the links near what moved alone (seed ${seed})`, () => {
      const { nodes, edges, rnd } = page(seed);
      const base = { nodes, layout: layoutLinks(nodes, edges, opts()) };
      const count = 1 + Math.floor(rnd() * 3);
      const ids = new Set(Array.from({ length: count }, () => `n${Math.floor(rnd() * 48)}`));
      const after = move(nodes, ids, Math.round((rnd() - 0.5) * 700), Math.round((rnd() - 0.5) * 500));
      const dropped = layoutLinksAfterDrop(base, after, edges, opts());
      const full = layoutLinks(after, edges, opts());
      expect(dropped).not.toBeNull();
      expect([...dropped!.keys()].sort()).toEqual([...full.keys()].sort());
      let same = 0;
      for (const [id, lay] of full) {
        expect(dropped!.get(id), `link ${id}`).toEqual(lay);
        // A link that is where it was is the object it was.
        if (sameLayout(base.layout.get(id), lay)) {
          expect(dropped!.get(id), `link ${id}`).toBe(base.layout.get(id));
          same++;
        }
      }
      expect(same).toBeGreaterThan(0);
      expect(same).toBeLessThan(full.size);
    });
  }

  it('is the full pass\'s layout on a page drawn as cards too', () => {
    for (const seed of [21, 22, 23, 24]) {
      const { nodes, edges, rnd } = page(seed);
      const base = { nodes, layout: layoutLinks(nodes, edges, opts('card')) };
      const after = move(nodes, new Set([`n${Math.floor(rnd() * 48)}`, `n${Math.floor(rnd() * 48)}`]), -130, 75);
      expect(layoutLinksAfterDrop(base, after, edges, opts('card')), `seed ${seed}`).toEqual(layoutLinks(after, edges, opts('card')));
    }
  });

  it('leaves the page to a full pass where a link near the move shares a channel, or a link anywhere is routed', () => {
    const { nodes, edges } = page(3);
    const base = { nodes, layout: layoutLinks(nodes, edges, opts()) };
    const mover = edges[0]!.source;
    const after = move(nodes, new Set([mover]), 40, 25);
    expect(layoutLinksAfterDrop(base, after, edges, opts())).not.toBeNull();
    // One of the moved device's links square: its track is the channel's.
    const squared = edges.map((e, i) => (i === 0 ? { ...e, data: { ...e.data, pathType: 'smoothstep' } } : e));
    const squaredBase = { nodes, layout: layoutLinks(nodes, squared, opts()) };
    expect(layoutLinksAfterDrop(squaredBase, after, squared, opts())).toBeNull();
    // A link with no kind of its own is square too.
    const unnamed = edges.map((e, i) => (i === 0 ? { ...e, data: { ...e.data, pathType: undefined } } : e));
    expect(layoutLinksAfterDrop({ nodes, layout: layoutLinks(nodes, unnamed, opts()) }, after, unnamed, opts())).toBeNull();
    // A routed link far from the move may have the moved device in its way.
    const far = edges.find((e) => e.source !== mover && e.target !== mover && !edges.some((o) => (o.source === mover || o.target === mover) && [o.source, o.target].some((id) => id === e.source || id === e.target)))!;
    const routed = edges.map((e) => (e === far ? { ...e, data: { ...e.data, pathType: 'auto' } } : e));
    const withObstacles = { ...opts(), obstacles: () => obstaclesFor(after) };
    expect(layoutLinksAfterDrop({ nodes, layout: layoutLinks(nodes, routed, { ...opts(), obstacles: () => obstaclesFor(nodes) }) }, after, routed, withObstacles)).toBeNull();
  });

  it('is exact beside square links that are not near the move', () => {
    for (const seed of [11, 12, 13, 14, 15, 16]) {
      const { nodes, edges, rnd } = page(seed, ['bezier', 'straight', 'smoothstep', 'step']);
      const base = { nodes, layout: layoutLinks(nodes, edges, opts()) };
      const after = move(nodes, new Set([`n${Math.floor(rnd() * 48)}`]), 90, -60);
      const dropped = layoutLinksAfterDrop(base, after, edges, opts());
      if (dropped) expect(dropped, `seed ${seed}`).toEqual(layoutLinks(after, edges, opts()));
    }
  });

  it('leaves the page to a full pass when a device changed in more than its place', () => {
    const { nodes, edges } = page(5);
    const base = { nodes, layout: layoutLinks(nodes, edges, opts()) };
    const other = nodes.map((n, i) => (i === 4 ? { ...n, data: { ...n.data, portCount: 48, portNaming: 'Gi1/0/{n}' } } : n));
    expect(layoutLinksAfterDrop(base, other, edges, opts())).toBeNull();
    expect(layoutLinksAfterDrop(base, nodes.slice(1), edges, opts())).toBeNull();
  });
});

describe('nextLayoutPass', () => {
  const nodes = [
    { id: 'a', type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: 'a', deviceType: 'router' } },
    { id: 'b', type: 'device', position: { x: 300, y: 0 }, width: 76, height: 76, data: { label: 'b', deviceType: 'router' } },
    { id: 'c', type: 'device', position: { x: 0, y: 300 }, width: 76, height: 76, data: { label: 'c', deviceType: 'router' } },
    { id: 'd', type: 'device', position: { x: 300, y: 300 }, width: 76, height: 76, data: { label: 'd', deviceType: 'router' } },
  ];
  const edges = [
    { id: 'ab', source: 'a', target: 'b', data: { pathType: 'bezier' } },
    { id: 'ac', source: 'a', target: 'c', data: { pathType: 'bezier' } },
    { id: 'cd', source: 'c', target: 'd', data: { pathType: 'bezier' } },
    { id: 'bd', source: 'b', target: 'd', data: { pathType: 'bezier' } },
  ];
  const opts = () => ({ shapeOf: canvasShapeOf('glyph') });
  const movedB = () => nodes.map((n) => (n.id === 'b' ? { ...n, position: { x: 340, y: 120 } } : n));

  it('keeps the layout while a device\'s name, note, address or tags are typed, which move no link', () => {
    // Ports on two of them, so the layout reads their details.
    const ported = nodes.map((n, i) => (i < 2 ? { ...n, data: { ...n.data, portCount: 8, portNaming: 'Gi0/{n}' } } : n));
    const wired = edges.map((e) => (e.id === 'ab' ? { ...e, data: { ...e.data, sourcePortLabel: 'Gi0/3', targetPortLabel: 'Gi0/5' } } : e));
    const first = nextLayoutPass(null, ported, wired, 'glyph', false, opts());
    const edits: Record<string, unknown>[] = [
      { label: 'a much longer name than it had' },
      { description: 'In the comms room' },
      { notes: 'Replaced last spring' },
      { addresses: [{ address: '192.0.2.10', primary: true }] },
      { tags: ['core'] },
      { site: 'North' },
      { maintenance: true },
    ];
    for (const edit of edits) {
      const typed = ported.map((n) => (n.id === 'a' ? { ...n, data: { ...n.data, ...edit } } : n));
      const next = nextLayoutPass(first, typed, wired, 'glyph', false, opts());
      expect(next.layout, `laid out again for ${Object.keys(edit)[0]}`).toBe(first.layout);
      // And rightly: laid out from nothing, the page comes out the same.
      expect(layoutLinks(typed, wired, opts())).toEqual(first.layout);
    }
  });

  it('lays out again when what the layout reads of a device changes', () => {
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts());
    const changes: Record<string, unknown>[] = [
      { deviceType: 'firewall' },
      { portCount: 24 },
      { portNaming: 'Te1/{n}' },
      { inventory: { ports: [{ port: 'Gi0/1' }] } },
      { imageDataUrl: 'data:image/svg+xml;base64,QUJD' },
    ];
    for (const change of changes) {
      const changed = nodes.map((n) => (n.id === 'a' ? { ...n, data: { ...n.data, ...change } } : n));
      const next = nextLayoutPass(first, changed, edges, 'glyph', false, opts());
      expect(next.layout, `kept for ${Object.keys(change)[0]}`).not.toBe(first.layout);
      expect(next.layout).toEqual(layoutLinks(changed, edges, opts()));
    }
  });

  it('lays out a drag and its drop against the last full pass, and in full straight after the drop', () => {
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts());
    expect(first.frozen).toBe(false);
    expect(first.layout).toEqual(layoutLinks(nodes, edges, opts()));
    // A frame of the drag: only the links at b are new.
    const frame = nextLayoutPass(first, movedB(), edges, 'glyph', true, opts());
    expect(frame.frozen).toBe(true);
    expect(frame.layout.get('ac')).toBe(first.layout.get('ac'));
    expect(frame.layout.get('cd')).toBe(first.layout.get('cd'));
    // The drop, with the document's own copies: drawn as the last frame was.
    const dropNodes = movedB().map((n) => ({ ...n }));
    const drop = nextLayoutPass(frame, dropNodes, edges, 'glyph', false, opts());
    expect(drop.frozen && drop.dropped).toBe(true);
    expect(drop.layout.get('ac')).toBe(first.layout.get('ac'));
    expect(drop.layout.get('ab')).toEqual(frame.layout.get('ab'));
    // And then in full.
    const settled = nextLayoutPass(drop, dropNodes, edges, 'glyph', false, opts());
    expect(settled.frozen || settled.dropped).toBe(false);
    expect(settled.layout).toEqual(layoutLinks(dropNodes, edges, opts()));
    // The link that touches nothing near the move is the object it was: the
    // pass after a drop looks only at the links near it.
    expect(settled.layout.get('ac')).toBe(first.layout.get('ac'));
    expect(settled.full.layout).toBe(settled.layout);
    expect(settled.full.nodes).toBe(dropNodes);
  });

  it('keeps the layout for a change of selection, but not a drop held against an earlier pass', () => {
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts());
    const picked = nextLayoutPass(first, nodes.map((n, i) => (i === 0 ? { ...n, selected: true } : n)), edges, 'glyph', false, opts());
    expect(picked.layout).toBe(first.layout);
    const frame = nextLayoutPass(first, movedB(), edges, 'glyph', true, opts());
    // The drop hands in the very objects the drag had: still drawn, then laid out in full.
    const drop = nextLayoutPass(frame, frame.nodes, edges, 'glyph', false, opts());
    expect(drop.dropped).toBe(true);
    const settled = nextLayoutPass(drop, frame.nodes, edges, 'glyph', false, opts());
    expect(settled.dropped).toBe(false);
    expect(settled.layout).toEqual(layoutLinks(frame.nodes, edges, opts()));
  });

  it('lays out in full when the links changed during a drag', () => {
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts());
    const fewer = edges.slice(1);
    const frame = nextLayoutPass(first, movedB(), fewer, 'glyph', true, opts());
    expect(frame.frozen).toBe(false);
    expect(frame.layout).toEqual(layoutLinks(movedB(), fewer, opts()));
  });
});

describe('a routed link while its device is dragged, and after', () => {
  // A wall of devices between two rows: every link from the top row to the
  // bottom one has to go round.
  const page = () => [
    glyph('a', 0, 0), glyph('b', 300, 0), glyph('c', 600, 0),
    glyph('w1', 0, 220), glyph('w2', 300, 220), glyph('w3', 600, 220),
    glyph('x', 0, 480), glyph('y', 300, 480), glyph('z', 600, 480),
  ];
  const routed = (id: string, a: string, b: string, data: Record<string, unknown> = {}) => link(id, a, b, { pathType: 'auto', ...data });
  const edges = [routed('1', 'a', 'x'), routed('2', 'b', 'y'), routed('3', 'c', 'z'), routed('4', 'a', 'y')];
  const plain = (nodes: ReturnType<typeof glyph>[], list = edges) => layoutLinks(nodes, list, { shapeOf: canvasShapeOf('glyph') });

  it('is drawn as a plain run in a frame of the drag, and nothing looks for a way round', () => {
    const nodes = page();
    const base = { nodes, layout: layout(nodes, edges) };
    const dragged = nodes.map((n) => (n.id === 'a' ? { ...n, position: { x: 40, y: -30 } } : n));
    let asked = 0;
    const frame = layoutLinksAfterMove(base, dragged, edges, {
      shapeOf: canvasShapeOf('glyph'),
      obstacles: () => {
        asked++;
        return obstaclesFor(dragged);
      },
      routes: newRouteCache(),
    });
    expect(asked).toBe(0);
    // The moved device's links run from end to end as a right-angled link
    // would; the routes of the others are the ones they had.
    const straight = plain(dragged);
    for (const id of ['1', '4']) expect(frame.get(id)!.points, `link ${id}`).toEqual(straight.get(id)!.points);
    for (const id of ['2', '3']) expect(frame.get(id), `link ${id}`).toBe(base.layout.get(id));
    // And that run is not the way round: the wall is in it.
    expect(frame.get('1')!.points).not.toEqual(layout(dragged, edges).get('1')!.points);
  });

  it('finds its way round once the drop has been drawn', () => {
    const nodes = page();
    const routes = newRouteCache();
    const opts = (ns: ReturnType<typeof glyph>[]) => ({ shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(ns), routes });
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts(nodes));
    const dragged = nodes.map((n) => (n.id === 'a' ? { ...n, position: { x: 40, y: -30 } } : n));
    const frame = nextLayoutPass(first, dragged, edges, 'glyph', true, opts(dragged));
    const drop = nextLayoutPass(frame, dragged, edges, 'glyph', false, opts(dragged));
    expect(drop.dropped).toBe(true);
    expect(drop.layout.get('1')!.points).toEqual(plain(dragged).get('1')!.points);
    const settled = nextLayoutPass(drop, dragged, edges, 'glyph', false, opts(dragged));
    expect(settled.layout).toEqual(layout(dragged, edges));
  });

  it('leaves the ways it has no time to look for waiting, and finds them a few at a time', () => {
    const nodes = page();
    const routes = newRouteCache();
    let allowed = 1;
    const opts = { shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(nodes), routes, search: () => allowed-- > 0 };
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts);
    const want = layout(nodes, edges);
    // One way was looked for; the other three links are drawn plain and wait.
    expect(routes.waiting.map((w) => w.id)).toEqual(['2', '3', '4']);
    expect(first.layout.get('1')).toEqual(want.get('1'));
    for (const id of ['2', '3', '4']) {
      expect(first.layout.get(id)!.points, `link ${id}`).toEqual(plain(nodes).get(id)!.points);
      expect(first.layout.get(id)!.points, `link ${id}`).not.toEqual(want.get(id)!.points);
    }
    // A turn that has time for one more after its first: two found, one left.
    let more = 1;
    const second = nextRoutes(first, routes, () => more-- > 0);
    expect(second).not.toBe(first);
    expect(second.full.layout).toBe(second.layout);
    expect(routes.waiting.map((w) => w.id)).toEqual(['4']);
    expect(second.layout.get('2')).toEqual(want.get('2'));
    expect(second.layout.get('3')).toEqual(want.get('3'));
    // What did not change is the object it was.
    expect(second.layout.get('1')).toBe(first.layout.get('1'));
    expect(second.layout.get('4')).toBe(first.layout.get('4'));
    // A turn always finds one, however little time it has.
    const third = nextRoutes(second, routes, () => false);
    expect(routes.waiting).toEqual([]);
    expect(third.layout).toEqual(want);
    // Nothing waiting: the pass as it is.
    expect(nextRoutes(third, routes, () => true)).toBe(third);
    // And the next pass over the same page takes them all as found.
    let searched = 0;
    const again = layoutLinks(nodes, edges, { ...opts, search: () => (searched++, false) });
    expect(searched).toBe(0);
    expect(again).toEqual(want);
  });

  it('keeps the way a link had, while it waits, when a device was moved near it', () => {
    const nodes = page();
    const routes = newRouteCache();
    const opts = (ns: ReturnType<typeof glyph>[], search?: () => boolean) => ({ shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(ns), routes, search });
    const first = layoutLinks(nodes, edges, opts(nodes));
    // The wall's middle device moves a little: link 2's ends are where they
    // were, and its way round may not be.
    const moved = nodes.map((n) => (n.id === 'w2' ? { ...n, position: { x: 330, y: 220 } } : n));
    const held = layoutLinks(moved, edges, opts(moved, () => false));
    expect(held.get('2')!.points).toEqual(first.get('2')!.points);
    expect(routes.waiting.some((w) => w.id === '2')).toBe(true);
    // A pass before its turn came does not take the old way for a found one.
    const next = layoutLinks(moved, edges, opts(moved, () => false));
    expect(routes.waiting.some((w) => w.id === '2')).toBe(true);
    expect(next.get('2')!.points).toEqual(first.get('2')!.points);
    // Found, it is the way a pass with nothing kept finds.
    const pass = { nodes: moved, edges, nodeStyle: 'glyph', layout: next, full: { nodes: moved, layout: next }, frozen: false, dropped: false };
    expect(nextRoutes(pass, routes, () => true).layout).toEqual(layout(moved, edges));
  });

  it('gives a found way to the copies of a cable drawn as it, each the right way round', () => {
    const nodes = page();
    const ports = { sourcePortLabel: 'Port 8', targetPortLabel: 'Port 2' };
    const list = [routed('1', 'a', 'x', ports), routed('twin', 'a', 'x', ports), routed('back', 'x', 'a', { sourcePortLabel: 'Port 2', targetPortLabel: 'Port 8' })];
    const routes = newRouteCache();
    const opts = { shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(nodes), routes, search: () => false };
    const first = nextLayoutPass(null, nodes, list, 'glyph', false, opts);
    expect(routes.waiting.map((w) => w.id)).toEqual(['1']);
    const found = nextRoutes(first, routes, () => true);
    const want = layout(nodes, list);
    expect(found.layout).toEqual(want);
    expect(found.layout.get('twin')!.points).toBe(found.layout.get('1')!.points);
    expect(found.layout.get('back')!.points).toEqual([...found.layout.get('1')!.points!].reverse());
  });

  it('does not look for ways while a drag holds the page', () => {
    const nodes = page();
    const routes = newRouteCache();
    const opts = (ns: ReturnType<typeof glyph>[]) => ({ shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(ns), routes, search: () => false });
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts(nodes));
    const waiting = routes.waiting.length;
    expect(waiting).toBeGreaterThan(0);
    const dragged = nodes.map((n) => (n.id === 'z' ? { ...n, position: { x: 640, y: 500 } } : n));
    const frame = nextLayoutPass(first, dragged, edges, 'glyph', true, opts(dragged));
    expect(nextRoutes(frame, routes, () => true)).toBe(frame);
    expect(routes.waiting.length).toBe(waiting);
  });
});

describe('a cable written into the page more than once', () => {
  const ports = { sourcePortLabel: 'Port 8', targetPortLabel: 'internal2' };
  const nodes = [glyph('sw', 0, 0), glyph('fw', 0, 400, 'firewall'), glyph('host', 400, 400, 'workstation')];

  it('is laid out once: the first link takes the place a link alone would have, and the others are drawn as it', () => {
    const alone = layout(nodes, [link('a', 'sw', 'fw', ports), link('h', 'sw', 'host', { sourcePortLabel: 'Port 3' })]);
    const many = layout(nodes, [
      link('a', 'sw', 'fw', ports),
      link('h', 'sw', 'host', { sourcePortLabel: 'Port 3' }),
      ...Array.from({ length: 19 }, (_, i) => link(`a${i}`, 'sw', 'fw', ports)),
      ...Array.from({ length: 19 }, (_, i) => link(`h${i}`, 'sw', 'host', { sourcePortLabel: 'Port 3' })),
    ]);
    // Twenty of each cable leave the switch where one of each did: laid out
    // each for itself they were forty ends squeezed along its lower side.
    expect(many.get('a')!.s).toEqual(alone.get('a')!.s);
    expect(many.get('a')!.t).toEqual(alone.get('a')!.t);
    expect(many.get('a')!.points).toEqual(alone.get('a')!.points);
    expect(many.get('h')!.s).toEqual(alone.get('h')!.s);
    expect(many.get('a')!.same).toEqual(Array.from({ length: 19 }, (_, i) => `a${i}`));
    expect(many.get('a')!.under).toBeUndefined();
    for (let i = 0; i < 19; i++) {
      const twin = many.get(`a${i}`)!;
      expect(twin.under).toBe('a');
      expect(twin.same).toBeUndefined();
      expect(twin.s).toEqual(many.get('a')!.s);
      expect(twin.t).toEqual(many.get('a')!.t);
      expect(twin.points).toBe(many.get('a')!.points);
    }
    // And one path between them all.
    const drawn = new Set(['a', ...Array.from({ length: 19 }, (_, i) => `a${i}`)].map((id) => linkPath('smoothstep', many.get(id)!, [], undefined).path));
    expect(drawn.size).toBe(1);
  });

  it('has the ends of one written the other way round turned to its own devices', () => {
    const out = layout(nodes, [link('a', 'sw', 'fw', ports), link('back', 'fw', 'sw', { sourcePortLabel: 'internal2', targetPortLabel: 'Port 8' })]);
    expect(out.get('back')!.under).toBe('a');
    expect(out.get('back')!.s).toEqual(out.get('a')!.t);
    expect(out.get('back')!.t).toEqual(out.get('a')!.s);
    expect(out.get('back')!.points).toEqual([...out.get('a')!.points!].reverse());
    expect(out.get('back')!.sBottom).toBe(out.get('a')!.tBottom);
  });

  it('leaves two links that name no port side by side, as two cables', () => {
    const out = layout(nodes, [link('a', 'sw', 'fw'), link('b', 'sw', 'fw')]);
    expect(out.get('a')!.same).toBeUndefined();
    expect(out.get('b')!.under).toBeUndefined();
    expect(Math.abs(out.get('a')!.s.x - out.get('b')!.s.x)).toBeCloseTo(SLOT_GAP, 0);
  });

  it('follows a device as it is dragged, the copies with the first', () => {
    const edges = [link('a', 'sw', 'fw', ports), link('b', 'sw', 'fw', ports), link('h', 'sw', 'host', { sourcePortLabel: 'Port 3' })];
    const opts = { shapeOf: canvasShapeOf('glyph'), obstacles: () => obstaclesFor(nodes) };
    const base = layoutLinks(nodes, edges, opts);
    const dragged = nodes.map((n) => (n.id === 'fw' ? { ...n, position: { x: 200, y: 500 } } : n));
    const after = layoutLinksAfterMove({ nodes, layout: base }, dragged, edges, opts);
    const full = layoutLinks(dragged, edges, opts);
    expect(after.get('a')).toEqual(full.get('a'));
    expect(after.get('b')).toEqual(full.get('b'));
    expect(after.get('b')!.under).toBe('a');
    expect(after.get('b')!.t).toEqual(after.get('a')!.t);
  });
});

describe('a link along a row with something in it', () => {
  const KINDS = ['straight', 'bezier', 'smoothstep', 'step'];
  // A pair and a third device level with it, cabled to the far one of the two.
  const row = [glyph('a', 0, 100, 'core-switch'), glyph('b', 150, 100, 'core-switch'), glyph('c', 500, 100, 'core-switch')];
  /** The nearest a drawn line comes to a device's box: 0 where it runs in it. */
  const clear = (d: string, n: ReturnType<typeof glyph>, foot = 0) => {
    const p = flattenPath(d);
    let gap = Infinity;
    for (let i = 0; i + 3 < p.length; i += 2) {
      for (let k = 0; k <= 50; k += 1) {
        const x = p[i]! + ((p[i + 2]! - p[i]!) * k) / 50;
        const y = p[i + 1]! + ((p[i + 3]! - p[i + 1]!) * k) / 50;
        gap = Math.min(gap, Math.hypot(Math.max(n.position.x - x, 0, x - n.position.x - 76), Math.max(n.position.y - y, 0, y - n.position.y - 76 - foot)));
      }
    }
    return gap;
  };
  const drawn = (nodes: ReturnType<typeof glyph>[], edges: ReturnType<typeof link>[], id: string) =>
    linkPath(edges.find((e) => e.id === id)!.data.pathType as 'straight', layout(nodes, edges).get(id)!).path;

  it.each(KINDS)('goes over the other one of a pair with a clear gap, and not behind it: %s', (pathType) => {
    const edges = [link('ab', 'a', 'b', { pathType }), link('ac', 'a', 'c', { pathType }), link('bc', 'b', 'c', { pathType })];
    expect(clear(drawn(row, edges, 'ac'), row[1]!)).toBeGreaterThanOrEqual(16);
    // The two next to each other are joined straight across, as ever.
    expect(layout(row, edges).get('ab')!.s.side).toBe('r');
    expect(layout(row, edges).get('bc')!.s.side).toBe('r');
    // The same whichever way round the link was drawn.
    expect(clear(drawn(row, [link('ca', 'c', 'a', { pathType })], 'ca'), row[1]!)).toBeGreaterThanOrEqual(16);
  });

  it.each(KINDS)('goes under it and its name where something stands over the row: %s', (pathType) => {
    const nodes = [...row, glyph('up', 220, 0)];
    const edges = [link('ac', 'a', 'c', { pathType })];
    for (const n of [row[1]!, nodes[3]!]) expect(clear(drawn(nodes, edges, 'ac'), n, nameBlockHeight(n.data))).toBeGreaterThan(8);
  });

  it.each(KINDS)('is not laid on another that goes past the same device: %s', (pathType) => {
    const nodes = [...row, glyph('d', 700, 100)];
    const edges = [link('ac', 'a', 'c', { pathType }), link('ad', 'a', 'd', { pathType }), link('bd', 'b', 'd', { pathType })];
    const heights = edges.map((e) => Math.min(...layout(nodes, edges).get(e.id)!.points!.map((p) => p.y)));
    expect(new Set(heights).size).toBe(3);
  });

  it.each(KINDS)('goes over it from the ports its labels name as well, as the links of a discovery do: %s', (pathType) => {
    const ported = row.map((n) => ({ ...n, data: { ...n.data, portCount: 4, portNaming: 'Gi1/0/{n}' } }));
    const edges = [link('ac', 'a', 'c', { pathType, sourcePortLabel: 'Gi1/0/2', targetPortLabel: 'Gi1/0/3' }), link('ca', 'c', 'a', { pathType, sourcePortLabel: 'Gi1/0/1', targetPortLabel: 'Gi1/0/4' })];
    for (const e of edges) expect(clear(drawn(ported, edges, e.id), row[1]!), e.id).toBeGreaterThanOrEqual(16);
  });

  it('is left as it was put where an end was placed by hand, and goes straight where the row is clear', () => {
    const anchored = layout(row, [link('ac', 'a', 'c', { pathType: 'bezier', sourceAnchor: { x: 1, y: 0.5 }, pinnedSides: true })]).get('ac')!;
    expect(anchored.points).toBeNull();
    const open = layout([row[0]!, glyph('b', 150, 400), row[2]!], [link('ac', 'a', 'c', { pathType: 'bezier' })]).get('ac')!;
    expect(open.points).toBeNull();
    // A section, a title or a drawn box is no device in the way.
    const boxed = layout([row[0]!, { ...glyph('z', 120, 60, 'zone'), width: 200, height: 200 }, row[2]!], [link('ac', 'a', 'c', { pathType: 'bezier' })]).get('ac')!;
    expect(boxed.points).toBeNull();
  });

  it('keeps the sides it left by when a run of it is bent by hand', () => {
    const plain = layout(row, [link('ac', 'a', 'c')]).get('ac')!;
    const bent = layout(row, [link('ac', 'a', 'c', { waypoints: [{ x: plain.s.x, y: 20 }, { x: plain.t.x, y: 20 }] })]).get('ac')!;
    expect([bent.s.side, bent.t.side]).toEqual(['t', 't']);
  });

  it('is laid out afresh when a device is let go in its row, or leaves it, by a drop that touched neither end', () => {
    const edges = [link('ac', 'a', 'c', { pathType: 'bezier' })];
    const opts = { shapeOf: canvasShapeOf('glyph') };
    const away = [row[0]!, glyph('b', 150, 500, 'core-switch'), row[2]!];
    for (const [from, to] of [[away, row], [row, away]] as const) {
      const base = { nodes: from, layout: layoutLinks(from, edges, opts) };
      // The one device that moved is an object of its own; the others are not.
      const after = to.map((n, i) => (i === 1 ? n : from[i]!));
      expect([...layoutLinksAfterDrop(base, after, edges, opts)!]).toEqual([...layoutLinks(after, edges, opts)]);
    }
    expect(layoutLinks(row, edges, opts).get('ac')!.past).toBe(true);
  });

  /** How often the lines of two links cross each other. */
  const crossings = (a: string, b: string) => {
    const [p, q] = [flattenPath(a), flattenPath(b)];
    const turn = (ax: number, ay: number, bx: number, by: number, x: number, y: number) => Math.sign((bx - ax) * (y - ay) - (by - ay) * (x - ax));
    let n = 0;
    for (let i = 0; i + 3 < p.length; i += 2) {
      for (let k = 0; k + 3 < q.length; k += 2) {
        const [a1, a2, b1, b2] = [p[i]!, p[i + 1]!, p[i + 2]!, p[i + 3]!];
        const [c1, c2, d1, d2] = [q[k]!, q[k + 1]!, q[k + 2]!, q[k + 3]!];
        if (turn(a1, a2, b1, b2, c1, c2) * turn(a1, a2, b1, b2, d1, d2) < 0 && turn(c1, c2, d1, d2, a1, a2) * turn(c1, c2, d1, d2, b1, b2) < 0) n += 1;
      }
    }
    return n;
  };

  it('is judged by the line it is drawn along, where one of its devices is lower than the other', () => {
    const ends = [glyph('a', 0, 0), glyph('c', 400, 110)];
    // Level with the first of them: the run out of it goes through this one,
    // and the straight line between the two passes under it.
    const high = [...ends, glyph('b', 120, -30)];
    // Level with the second, before the run turns down: the other way round.
    const low = [...ends, glyph('b', 120, 70)];
    const at = (nodes: ReturnType<typeof glyph>[], pathType: string) => layout(nodes, [link('ac', 'a', 'c', { pathType })]).get('ac')!;
    for (const pathType of ['smoothstep', 'step', 'bezier']) {
      expect(at(high, pathType).past, pathType).toBe(true);
      expect(clear(drawn(high, [link('ac', 'a', 'c', { pathType })], 'ac'), high[2]!), pathType).toBeGreaterThanOrEqual(16);
      // The same from the other end of it.
      expect(layout(high, [link('ca', 'c', 'a', { pathType })]).get('ca')!.past, pathType).toBe(true);
    }
    for (const pathType of ['smoothstep', 'step']) {
      expect(at(low, pathType).past, pathType).toBeUndefined();
      expect(at(low, pathType).s.side, pathType).toBe('r');
      expect(clear(drawn(low, [link('ac', 'a', 'c', { pathType })], 'ac'), low[2]!), pathType).toBeGreaterThan(16);
    }
    expect(at(high, 'straight').past).toBeUndefined();
    expect(at(low, 'straight').past).toBe(true);
  });

  it('goes past only what is drawn', () => {
    const edges = [link('ac', 'a', 'c')];
    const opts = (drawnIds: string[]) => ({ shapeOf: canvasShapeOf('glyph'), drawn: new Set(drawnIds) });
    const all = nextLayoutPass(null, row, edges, 'glyph', false, opts(['a', 'b', 'c']));
    expect(all.layout.get('ac')!.past).toBe(true);
    // A filter takes the one between off the page, and gives it back.
    const hidden = nextLayoutPass(all, row, edges, 'glyph', false, opts(['a', 'c']));
    expect(hidden.layout.get('ac')!.past).toBeUndefined();
    expect(hidden.layout.get('ac')!.s.side).toBe('r');
    expect(nextLayoutPass(hidden, row, edges, 'glyph', false, opts(['a', 'b', 'c'])).layout.get('ac')!.past).toBe(true);
  });

  it.each(KINDS)('runs within another that turns the same way, and never across it: %s', (pathType) => {
    const five = [...row, glyph('d', 700, 100), glyph('e', 900, 100)];
    const sets = [
      // From one device to two further on, whichever way each is drawn.
      [link('1', 'a', 'c', { pathType }), link('2', 'a', 'd', { pathType }), link('3', 'e', 'a', { pathType })],
      [link('1', 'e', 'c', { pathType }), link('2', 'a', 'e', { pathType }), link('3', 'b', 'e', { pathType })],
      // Several cables between the same two.
      [link('1', 'a', 'c', { pathType }), link('2', 'c', 'a', { pathType }), link('3', 'a', 'c', { pathType })],
      // To either side of one in the middle.
      [link('1', 'c', 'a', { pathType }), link('2', 'c', 'e', { pathType })],
    ];
    for (const nodes of [five, [...five, glyph('up', 220, 0), glyph('up-2', 620, 0)]]) {
      for (const edges of sets) {
        const lines = edges.map((e) => drawn(nodes, edges, e.id));
        for (let i = 0; i < lines.length; i += 1) for (let k = i + 1; k < lines.length; k += 1) expect(crossings(lines[i]!, lines[k]!), `${edges[i]!.source}${edges[i]!.target} ${edges[k]!.source}${edges[k]!.target}`).toBe(0);
      }
    }
  });

  it('keeps a height set by hand when the device between is taken away, or its own devices are moved along', () => {
    const plain = layout(row, [link('ac', 'a', 'c')]).get('ac')!;
    const waypoints = [{ x: plain.s.x, y: 20 }, { x: plain.t.x, y: 20 }];
    const bent = [link('ac', 'a', 'c', { waypoints })];
    const heights = (nodes: ReturnType<typeof glyph>[]) => {
      const lay = layout(nodes, bent).get('ac')!;
      expect([lay.s.side, lay.t.side]).toEqual(['t', 't']);
      return linkPath('smoothstep', lay, waypoints).corners!.map((p) => p.y);
    };
    expect(heights([row[0]!, row[2]!])).toEqual([94, 20, 20, 94]);
    expect(heights([row[0]!, glyph('b', 150, 500), row[2]!])).toEqual([94, 20, 20, 94]);
    expect(heights([glyph('a', -100, 100), row[2]!])).toEqual([94, 20, 20, 94]);
    // Under the two as well.
    const under = layout([row[0]!, row[2]!], [link('ac', 'a', 'c', { waypoints: waypoints.map((p) => ({ ...p, y: 260 })) })]).get('ac')!;
    expect([under.s.side, under.t.side]).toEqual(['b', 'b']);
    // And the pass for the drop alone says what the full one does.
    const opts = { shapeOf: canvasShapeOf('glyph') };
    const away = [row[0]!, glyph('b', 150, 500, 'core-switch'), row[2]!];
    expect([...layoutLinksAfterDrop({ nodes: row, layout: layoutLinks(row, bent, opts) }, away, bent, opts)!]).toEqual([...layoutLinks(away, bent, opts)]);
    // A link bent between its two sides goes on leaving by them.
    const side = layout([row[0]!, row[2]!], [link('ac', 'a', 'c', { waypoints: [{ x: 250, y: 138 }, { x: 250, y: 20 }, { x: 400, y: 20 }, { x: 400, y: 138 }] })]).get('ac')!;
    expect([side.s.side, side.t.side]).toEqual(['r', 'l']);
  });

  it.each(KINDS)('goes under the lines of text under its own two devices as well: %s', (pathType) => {
    const shown = { showDetails: true, addresses: [{ address: '192.0.2.7' }] };
    const nodes = [{ ...row[0]!, data: { ...row[0]!.data, ...shown } }, row[1]!, row[2]!, glyph('up', 220, 0)];
    const lay = layout(nodes, [link('ac', 'a', 'c', { pathType })]).get('ac')!;
    expect(lay.s.side).toBe('b');
    expect(Math.max(...lay.points!.map((p) => p.y))).toBeGreaterThanOrEqual(176 + nameBlockHeight(nodes[0]!.data) + 8);
  });

  it('moves out from under a device whose details are turned on', () => {
    const nodes = [...row.map((n) => ({ ...n, data: { ...n.data, addresses: [{ address: '192.0.2.7' }] } })), glyph('up', 220, 0)];
    const edges = [link('ac', 'a', 'c')];
    const opts = { shapeOf: canvasShapeOf('glyph') };
    const first = nextLayoutPass(null, nodes, edges, 'glyph', false, opts);
    const open = nodes.map((n, i) => (i === 1 ? { ...n, data: { ...n.data, showDetails: true } } : n));
    const next = nextLayoutPass(first, open, edges, 'glyph', false, opts);
    expect(clear(linkPath('smoothstep', next.layout.get('ac')!).path, open[1]!, nameBlockHeight(open[1]!.data))).toBeGreaterThan(8);
    expect(next.layout).toEqual(layoutLinks(open, edges, opts));
  });
});
