/**
 * Orthogonal links that go round the devices in their way.
 *
 * A step link turns once or twice at fixed points and runs straight through
 * whatever is between its ends. This one finds a route of horizontal and
 * vertical runs that stays a margin clear of every other device, preferring the
 * shortest route with the fewest turns.
 *
 * The search is on a grid made only of the lines that matter — each device's
 * edges pushed out by the margin, and the two ends' own lines — so it is small
 * however far apart the ends are. Only devices near the link are obstacles,
 * which keeps it cheap on a large diagram; a device far off cannot be in the
 * way. A device lying over one of the ends is not treated as in the way — there
 * is no going round what a link starts inside. When there is no route at all
 * (an end walled in on every side), it says so and the link falls back to a step
 * path.
 *
 * Pure geometry, shared by the canvas and the export so a routed link is drawn
 * the same in both.
 */

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface Pt {
  x: number;
  y: number;
}

export type Side = 'top' | 'right' | 'bottom' | 'left';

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

/**
 * The route between two link ends — each a point on its device's outline and
 * the side it leaves by — round `obstacles`, as the list of corner points from
 * one end to the other; `null` when there is no way through.
 */
export function routeAround(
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
  const nx = X.length;
  const ny = Y.length;
  const cells = nx * ny;
  const xAt = new Map<number, number>();
  const yAt = new Map<number, number>();
  for (let i = 0; i < nx; i++) xAt.set(X[i]!, i);
  for (let j = 0; j < ny; j++) yAt.set(Y[j]!, j);

  // What is in the way, marked once per obstacle over the lines it covers,
  // rather than asked of every obstacle at every step of the search: a grid
  // point strictly inside one (`taken`), and a step to the next line that
  // passes through one (`wallRight` from a point to the one on its right,
  // `wallDown` to the one below).
  const room = scratch(cells);
  const taken = room.taken;
  const wallRight = room.wallRight;
  const wallDown = room.wallDown;
  taken.fill(0, 0, cells);
  wallRight.fill(0, 0, cells);
  wallDown.fill(0, 0, cells);
  for (const r of blocks) {
    const i1 = xAt.get(r.x)!;
    const i2 = xAt.get(r.x + r.w)!;
    const j1 = yAt.get(r.y)!;
    const j2 = yAt.get(r.y + r.h)!;
    for (let i = i1 + 1; i < i2; i++) {
      const col = i * ny;
      for (let j = j1 + 1; j < j2; j++) taken[col + j] = 1;
      for (let j = j1; j < j2; j++) wallDown[col + j] = 1;
    }
    for (let i = i1; i < i2; i++) {
      const col = i * ny;
      for (let j = j1 + 1; j < j2; j++) wallRight[col + j] = 1;
    }
  }

  // Dijkstra over (grid point, heading), so a turn costs extra. A state is
  // `point * 4 + heading`; the headings are right, left, down, up.
  const start = xAt.get(a.x)! * ny + yAt.get(a.y)!;
  const goal = xAt.get(b.x)! * ny + yAt.get(b.y)!;
  const initialDir = fromSide === 'left' || fromSide === 'right' ? (fromSide === 'right' ? 0 : 1) : fromSide === 'bottom' ? 2 : 3;
  const dist = room.dist;
  const prev = room.prev;
  dist.fill(Infinity, 0, cells * 4);
  prev.fill(-1, 0, cells * 4);
  // A binary heap keyed on cost: the costs and the states side by side.
  const heapCost: number[] = [];
  const heapState: number[] = [];
  const push = (cost: number, s: number) => {
    let i = heapCost.length;
    heapCost.push(cost);
    heapState.push(s);
    while (i > 0) {
      const p = (i - 1) >> 1;
      if (heapCost[p]! <= heapCost[i]!) break;
      const c = heapCost[p]!;
      heapCost[p] = heapCost[i]!;
      heapCost[i] = c;
      const t = heapState[p]!;
      heapState[p] = heapState[i]!;
      heapState[i] = t;
      i = p;
    }
  };
  const s0 = start * 4 + initialDir;
  dist[s0] = 0;
  push(0, s0);
  let found = -1;
  while (heapCost.length) {
    const cost = heapCost[0]!;
    const s = heapState[0]!;
    const lastCost = heapCost.pop()!;
    const lastState = heapState.pop()!;
    const size = heapCost.length;
    if (size) {
      heapCost[0] = lastCost;
      heapState[0] = lastState;
      let i = 0;
      for (;;) {
        const l = 2 * i + 1;
        const r = l + 1;
        let m = i;
        if (l < size && heapCost[l]! < heapCost[m]!) m = l;
        if (r < size && heapCost[r]! < heapCost[m]!) m = r;
        if (m === i) break;
        const c = heapCost[m]!;
        heapCost[m] = heapCost[i]!;
        heapCost[i] = c;
        const t = heapState[m]!;
        heapState[m] = heapState[i]!;
        heapState[i] = t;
        i = m;
      }
    }
    if (cost > dist[s]!) continue;
    const k = s >> 2;
    const d = s & 3;
    if (k === goal) {
      found = s;
      break;
    }
    const i = (k / ny) | 0;
    const j = k - i * ny;
    for (let nd = 0; nd < 4; nd++) {
      // Never straight back the way it came: right and left are 0 and 1,
      // down and up 2 and 3.
      if ((nd ^ 1) === d) continue;
      let nk: number;
      let step: number;
      if (nd === 0) {
        if (i + 1 >= nx || wallRight[k]) continue;
        nk = k + ny;
        step = X[i + 1]! - X[i]!;
      } else if (nd === 1) {
        if (i === 0 || wallRight[k - ny]) continue;
        nk = k - ny;
        step = X[i]! - X[i - 1]!;
      } else if (nd === 2) {
        if (j + 1 >= ny || wallDown[k]) continue;
        nk = k + 1;
        step = Y[j + 1]! - Y[j]!;
      } else {
        if (j === 0 || wallDown[k - 1]) continue;
        nk = k - 1;
        step = Y[j]! - Y[j - 1]!;
      }
      if (taken[nk]) continue;
      const ns = nk * 4 + nd;
      const nc = cost + step + (nd === d ? 0 : BEND_COST);
      if (nc < dist[ns]!) {
        dist[ns] = nc;
        prev[ns] = s;
        push(nc, ns);
      }
    }
  }
  if (found < 0) return null;

  const path: Pt[] = [];
  for (let s = found; s >= 0; s = prev[s]!) {
    const k = s >> 2;
    const i = (k / ny) | 0;
    path.push({ x: X[i]!, y: Y[k - i * ny]! });
  }
  path.reverse();
  return simplify([from, ...path, to]);
}

/** The search's working room, kept between searches and grown when a page
 *  needs more: a search is run for every routed link of a page. */
let kept: { cells: number; taken: Uint8Array; wallRight: Uint8Array; wallDown: Uint8Array; dist: Float64Array; prev: Int32Array } | null = null;
function scratch(cells: number): NonNullable<typeof kept> {
  if (!kept || kept.cells < cells) {
    const n = Math.max(cells, 1024);
    kept = { cells: n, taken: new Uint8Array(n), wallRight: new Uint8Array(n), wallDown: new Uint8Array(n), dist: new Float64Array(n * 4), prev: new Int32Array(n * 4) };
  }
  return kept;
}

/** Drops repeated points and points in the middle of a straight run. */
export function simplify(points: readonly Pt[]): Pt[] {
  const out: Pt[] = [];
  for (const p of points) {
    const last = out[out.length - 1];
    if (last && last.x === p.x && last.y === p.y) continue;
    const before = out[out.length - 2];
    if (before && last && ((before.x === last.x && last.x === p.x) || (before.y === last.y && last.y === p.y))) {
      out[out.length - 1] = p;
      continue;
    }
    out.push(p);
  }
  return out;
}

/** How round an orthogonal link's corners are, everywhere one is drawn. */
export const CORNER_RADIUS = 8;

/** The route as an SVG path with rounded corners, and the point halfway along
 *  it for the label. */
export function routePath(points: readonly Pt[], radius = CORNER_RADIUS): { path: string; labelAt: Pt } {
  if (points.length < 2) return { path: '', labelAt: points[0] ?? { x: 0, y: 0 } };
  let d = `M${points[0]!.x},${points[0]!.y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const p = points[i]!;
    const a = points[i - 1]!;
    const b = points[i + 1]!;
    const r = Math.min(radius, Math.hypot(p.x - a.x, p.y - a.y) / 2, Math.hypot(b.x - p.x, b.y - p.y) / 2);
    // A square corner, or one too tight to round, is just a corner.
    if (r < 0.5) {
      d += `L${p.x},${p.y}`;
      continue;
    }
    const inX = p.x + Math.sign(a.x - p.x) * r;
    const inY = p.y + Math.sign(a.y - p.y) * r;
    const outX = p.x + Math.sign(b.x - p.x) * r;
    const outY = p.y + Math.sign(b.y - p.y) * r;
    d += `L${inX},${inY}Q${p.x},${p.y} ${outX},${outY}`;
  }
  const end = points[points.length - 1]!;
  d += `L${end.x},${end.y}`;
  // Halfway along by length.
  const lengths = points.slice(1).map((p, i) => Math.hypot(p.x - points[i]!.x, p.y - points[i]!.y));
  let remaining = lengths.reduce((s, l) => s + l, 0) / 2;
  let labelAt = points[0]!;
  for (let i = 0; i < lengths.length; i++) {
    if (remaining <= lengths[i]!) {
      const a = points[i]!;
      const b = points[i + 1]!;
      const t = lengths[i]! === 0 ? 0 : remaining / lengths[i]!;
      labelAt = { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
      break;
    }
    remaining -= lengths[i]!;
  }
  return { path: d, labelAt };
}

/** The devices a link routes round: every device and drawn shape on the page,
 *  its own two ends included — so it cannot cut through its own device to reach
 *  the far side — but not sections or text (backgrounds and words, not things
 *  in the way) or notes. Each end's first step out clears its own device. */
export function obstaclesFor(
  nodes: readonly { id: string; type?: string; position: Pt; width?: number; height?: number; measured?: { width?: number; height?: number }; data?: unknown }[],
): Rect[] {
  return nodes
    .filter((n) => {
      // A note is in the way too — a cable drawn through a sticky
      // note reads as part of it.
      if (n.type === 'note') return true;
      if (n.type !== 'device') return false;
      const kind = (n.data as { deviceType?: string } | undefined)?.deviceType;
      return kind !== 'zone' && kind !== 'text';
    })
    .map((n) => ({
      x: n.position.x,
      y: n.position.y,
      w: n.width ?? n.measured?.width ?? 76,
      h: n.height ?? n.measured?.height ?? 76,
    }));
}


/**
 * Parallel links kept in lanes. Two routed links between the same
 * pair of devices find the same route and lie on top of each other; each is
 * shifted sideways by its lane so the bundle reads as several cables. The
 * interior segments move by `d` along their left-hand normal and the corners
 * are where the shifted segments meet; the two ends stay where they are, so
 * the link still leaves and arrives at its anchor.
 */
export function laneOffset(points: readonly Pt[], d: number): Pt[] {
  if (d === 0 || points.length < 3) return [...points];
  // Each segment as a shifted line: horizontal → y moved, vertical → x moved.
  const lines = points.slice(1).map((p, i) => {
    const a = points[i]!;
    const horizontal = a.y === p.y;
    const dir = horizontal ? Math.sign(p.x - a.x) : Math.sign(p.y - a.y);
    // Left of travel: for a run to the right, up (−y); for a run down, right (+x).
    return horizontal ? { horizontal, at: a.y - dir * d } : { horizontal, at: a.x + dir * d };
  });
  const out: Pt[] = [points[0]!];
  for (let i = 1; i < points.length - 1; i++) {
    const before = lines[i - 1]!;
    const after = lines[i]!;
    if (before.horizontal === after.horizontal) {
      // Two runs the same way (a straight corner the simplifier left): slide along.
      out.push(before.horizontal ? { x: points[i]!.x, y: before.at } : { x: before.at, y: points[i]!.y });
      continue;
    }
    out.push(before.horizontal ? { x: after.at, y: before.at } : { x: before.at, y: after.at });
  }
  out.push(points[points.length - 1]!);
  return out;
}

/** Which lane a link takes among those joining the same two devices, and
 *  how many there are — by id, so the order is the same on the canvas and
 *  in the export. */
export function laneAmong(edges: readonly { id: string; source: string; target: string }[], id: string): { index: number; count: number } {
  const me = edges.find((e) => e.id === id);
  if (!me) return { index: 0, count: 1 };
  const pair = [me.source, me.target].sort().join('\u0000');
  const siblings = edges.filter((e) => [e.source, e.target].sort().join('\u0000') === pair).map((e) => e.id).sort();
  return { index: Math.max(0, siblings.indexOf(id)), count: siblings.length };
}

/** The lanes' sideways spacing, and a lane's offset from the middle one. */
export const LANE_GAP = 10;
export function laneShift(lane: { index: number; count: number }): number {
  return (lane.index - (lane.count - 1) / 2) * LANE_GAP;
}
