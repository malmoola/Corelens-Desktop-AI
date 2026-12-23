import { describe, expect, it } from 'vitest';
import { routeAround, simplify, type Pt, type Rect, type Side } from './avoidRoute';

// The search marks what is in the way once per obstacle and keeps its
// distances in arrays. It has to find the very route the plain search finds:
// the same corners, among routes of equal cost the same one. The plain
// search is kept here to be compared with, on pages made from a seed.

const MARGIN = 16;
const BEND_COST = 60;
const NEAR = 400;
const MAX_OBSTACLES = 60;

function inflate(r: Rect, m: number): Rect {
  return { x: r.x - m, y: r.y - m, w: r.w + 2 * m, h: r.h + 2 * m };
}

/** Strictly inside: a route may run along an inflated edge, not through it. */
function inside(p: Pt, r: Rect): boolean {
  return p.x > r.x && p.x < r.x + r.w && p.y > r.y && p.y < r.y + r.h;
}

function segmentHits(a: Pt, b: Pt, r: Rect): boolean {
  if (a.x === b.x) {
    if (a.x <= r.x || a.x >= r.x + r.w) return false;
    const [y1, y2] = a.y < b.y ? [a.y, b.y] : [b.y, a.y];
    return y2 > r.y && y1 < r.y + r.h;
  }
  if (a.y <= r.y || a.y >= r.y + r.h) return false;
  const [x1, x2] = a.x < b.x ? [a.x, b.x] : [b.x, a.x];
  return x2 > r.x && x1 < r.x + r.w;
}

function stub(p: Pt, side: Side, m: number): Pt {
  switch (side) {
    case 'top':
      return { x: p.x, y: p.y - m };
    case 'bottom':
      return { x: p.x, y: p.y + m };
    case 'left':
      return { x: p.x - m, y: p.y };
    default:
      return { x: p.x + m, y: p.y };
  }
}

/** The search as it was first written: every obstacle asked at every step,
 *  the distances in maps. What it finds is what the search has to find. */
function searchedBefore(
  from: Pt,
  fromSide: Side,
  to: Pt,
  toSide: Side,
  obstacles: readonly Rect[],
): Pt[] | null {
  const a = stub(from, fromSide, MARGIN);
  const b = stub(to, toSide, MARGIN);
  const span = {
    x: Math.min(a.x, b.x) - NEAR,
    y: Math.min(a.y, b.y) - NEAR,
    w: Math.abs(a.x - b.x) + 2 * NEAR,
    h: Math.abs(a.y - b.y) + 2 * NEAR,
  };
  const overlaps = (r: Rect) => r.x < span.x + span.w && r.x + r.w > span.x && r.y < span.y + span.h && r.y + r.h > span.y;
  const mid = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
  const near = obstacles
    .filter(overlaps)
    .sort((p, q) => Math.hypot(p.x + p.w / 2 - mid.x, p.y + p.h / 2 - mid.y) - Math.hypot(q.x + q.w / 2 - mid.x, q.y + q.h / 2 - mid.y))
    .slice(0, MAX_OBSTACLES);

  // A device lying over an end cannot be gone round — the link starts inside
  // it — so it is not an obstacle; everything else still is. One that only
  // comes *close* to an end — its clearance reaches the end, the device
  // itself does not — is still gone round, hugged rather than given its full
  // margin: dropping it sent the link straight through a note sitting a
  // finger's width above the device it was heading for.
  const blocks: Rect[] = [];
  for (const r of near) {
    const roomy = inflate(r, MARGIN - 1);
    if (!inside(a, roomy) && !inside(b, roomy)) {
      blocks.push(roomy);
      continue;
    }
    // As much clearance as leaves both ends outside it.
    let room = MARGIN - 1;
    for (const p of [a, b]) {
      if (!inside(p, roomy)) continue;
      const out = Math.max(r.x - p.x, p.x - (r.x + r.w), r.y - p.y, p.y - (r.y + r.h));
      room = Math.min(room, out - 1);
    }
    if (room >= 0) blocks.push(inflate(r, room));
  }

  const xs = new Set<number>([a.x, b.x]);
  const ys = new Set<number>([a.y, b.y]);
  for (const r of blocks) {
    xs.add(r.x);
    xs.add(r.x + r.w);
    ys.add(r.y);
    ys.add(r.y + r.h);
  }
  const X = [...xs].sort((p, q) => p - q);
  const Y = [...ys].sort((p, q) => p - q);
  const key = (i: number, j: number) => i * Y.length + j;
  const free = (i: number, j: number) => !blocks.some((r) => inside({ x: X[i]!, y: Y[j]! }, r));

  // Dijkstra over (grid point, heading), so a turn costs extra.
  const start = key(X.indexOf(a.x), Y.indexOf(a.y));
  const goal = key(X.indexOf(b.x), Y.indexOf(b.y));
  const DIRS = [
    [1, 0],
    [-1, 0],
    [0, 1],
    [0, -1],
  ] as const;
  const initialDir = fromSide === 'left' || fromSide === 'right' ? (fromSide === 'right' ? 0 : 1) : fromSide === 'bottom' ? 2 : 3;
  const dist = new Map<number, number>();
  const prev = new Map<number, number>();
  const state = (k: number, d: number) => k * 4 + d;
  // A small binary heap keyed on cost.
  const heap: [number, number][] = [];
  const push = (cost: number, s: number) => {
    heap.push([cost, s]);
    let i = heap.length - 1;
    while (i > 0) {
      const p = (i - 1) >> 1;
      if (heap[p]![0] <= heap[i]![0]) break;
      [heap[p], heap[i]] = [heap[i]!, heap[p]!];
      i = p;
    }
  };
  const pop = (): [number, number] | undefined => {
    const top = heap[0];
    const last = heap.pop();
    if (heap.length && last) {
      heap[0] = last;
      let i = 0;
      for (;;) {
        const l = 2 * i + 1;
        const r = l + 1;
        let m = i;
        if (l < heap.length && heap[l]![0] < heap[m]![0]) m = l;
        if (r < heap.length && heap[r]![0] < heap[m]![0]) m = r;
        if (m === i) break;
        [heap[m], heap[i]] = [heap[i]!, heap[m]!];
        i = m;
      }
    }
    return top;
  };
  const s0 = state(start, initialDir);
  dist.set(s0, 0);
  push(0, s0);
  let found: number | null = null;
  while (heap.length) {
    const [cost, s] = pop()!;
    if (cost > (dist.get(s) ?? Infinity)) continue;
    const k = Math.floor(s / 4);
    const d = s % 4;
    if (k === goal) {
      found = s;
      break;
    }
    const i = Math.floor(k / Y.length);
    const j = k % Y.length;
    for (let nd = 0; nd < 4; nd++) {
      const [di, dj] = DIRS[nd]!;
      // Never straight back the way it came.
      if (DIRS[d]![0] === -di && DIRS[d]![1] === -dj) continue;
      const ni = i + di;
      const nj = j + dj;
      if (ni < 0 || nj < 0 || ni >= X.length || nj >= Y.length) continue;
      if (!free(ni, nj)) continue;
      const p1 = { x: X[i]!, y: Y[j]! };
      const p2 = { x: X[ni]!, y: Y[nj]! };
      if (blocks.some((r) => segmentHits(p1, p2, r))) continue;
      const step = Math.abs(p2.x - p1.x) + Math.abs(p2.y - p1.y) + (nd === d ? 0 : BEND_COST);
      const ns = state(key(ni, nj), nd);
      const nc = cost + step;
      if (nc < (dist.get(ns) ?? Infinity)) {
        dist.set(ns, nc);
        prev.set(ns, s);
        push(nc, ns);
      }
    }
  }
  if (found === null) return null;

  const path: Pt[] = [];
  for (let s: number | undefined = found; s !== undefined; s = prev.get(s)) {
    const k = Math.floor(s / 4);
    path.push({ x: X[Math.floor(k / Y.length)]!, y: Y[k % Y.length]! });
  }
  path.reverse();
  return simplify([from, ...path, to]);
}


/** A generator of the same numbers every run. */
function seeded(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const SIDES: Side[] = ['top', 'right', 'bottom', 'left'];

/** A page of boxes on or off a grid, and a link between two of them. */
function scene(rand: () => number, count: number, snapped: boolean, walled = false): { from: Pt; fromSide: Side; to: Pt; toSide: Side; rects: Rect[] } {
  const span = 300 + Math.sqrt(count) * 260;
  const at = () => (snapped ? Math.round((rand() * span) / 20) * 20 : Math.round(rand() * span * 100) / 100);
  const rects: Rect[] = [];
  for (let i = 0; i < count; i++) {
    const big = rand() < 0.1;
    rects.push({ x: at(), y: at(), w: big ? 160 + Math.round(rand() * 200) : 76, h: big ? 90 + Math.round(rand() * 160) : 76 });
  }
  const end = (r: Rect, side: Side): Pt =>
    side === 'top' ? { x: r.x + r.w / 2, y: r.y }
      : side === 'bottom' ? { x: r.x + r.w / 2, y: r.y + r.h }
        : side === 'left' ? { x: r.x, y: r.y + r.h / 2 }
          : { x: r.x + r.w, y: r.y + r.h / 2 };
  const a = rects[Math.floor(rand() * count)]!;
  let b = rects[Math.floor(rand() * count)]!;
  if (b === a) b = rects[(rects.indexOf(a) + 1) % count]!;
  const fromSide = SIDES[Math.floor(rand() * 4)]!;
  const toSide = SIDES[Math.floor(rand() * 4)]!;
  // Four long boxes closed round the far device: no way in.
  if (walled) {
    rects.push(
      { x: b.x - 120, y: b.y - 120, w: b.w + 240, h: 60 },
      { x: b.x - 120, y: b.y + b.h + 60, w: b.w + 240, h: 60 },
      { x: b.x - 120, y: b.y - 120, w: 60, h: b.h + 240 },
      { x: b.x + b.w + 60, y: b.y - 120, w: 60, h: b.h + 240 },
    );
  }
  return { from: end(a, fromSide), fromSide, to: end(b, toSide), toSide, rects };
}

describe('the route search finds what the plain search finds', () => {
  for (const [name, snapped] of [['devices on a grid', true], ['devices anywhere', false]] as const) {
    it(`${name}: the same corners on 250 pages of 2 to 140 devices`, () => {
      const rand = seeded(snapped ? 20261223 : 77001);
      let routed = 0;
      let walled = 0;
      for (let n = 0; n < 250; n++) {
        const count = 2 + Math.floor(rand() * (n % 10 === 0 ? 139 : 40));
        const s = scene(rand, count, snapped, n % 13 === 5);
        const want = searchedBefore(s.from, s.fromSide, s.to, s.toSide, s.rects);
        const got = routeAround(s.from, s.fromSide, s.to, s.toSide, s.rects);
        expect(got, `page ${n} of ${count} devices`).toEqual(want);
        if (want) routed++;
        else walled++;
      }
      // The pages are worth comparing on: most links find a way, some none.
      expect(routed).toBeGreaterThan(150);
      expect(walled).toBeGreaterThan(5);
    });
  }

  it('one search after another does not read what the one before left', () => {
    const rand = seeded(5);
    const big = scene(rand, 120, true);
    const small = scene(rand, 3, true);
    const alone = routeAround(small.from, small.fromSide, small.to, small.toSide, small.rects);
    routeAround(big.from, big.fromSide, big.to, big.toSide, big.rects);
    expect(routeAround(small.from, small.fromSide, small.to, small.toSide, small.rects)).toEqual(alone);
  });
});
