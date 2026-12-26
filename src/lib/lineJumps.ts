/**
 * Little hops where one link crosses another.
 *
 * On a meshed diagram lines cross, and two lines meeting at a point look
 * exactly like two lines joined at a point. A hop is the convention every
 * schematic uses to say "these pass, they do not connect", and it is worth
 * more than any amount of routing because the crossings that remain are the
 * ones that cannot be routed away.
 *
 * The work is done on the path strings the edges already produce, so nothing
 * here needs to know how a link was routed or what shape it is.
 */

export interface Point {
  x: number;
  y: number;
}

interface Segment extends Point {
  /** The other end. */
  x2: number;
  y2: number;
  /** A piece of a flattened curve rather than a straight run. Its
   *  ends are sampling joints, not corners, so a crossing at one is real. */
  curved?: boolean;
}

/** How finely a cubic curve is cut into straight pieces. Fine enough
 *  that a hop cut into the pieces cannot be told from one on the curve. */
const CURVE_PIECES = 32;

/** A point on a cubic bezier. */
function cubicAt(p0: Point, c1: Point, c2: Point, p1: Point, t: number): Point {
  const u = 1 - t;
  return {
    x: u * u * u * p0.x + 3 * u * u * t * c1.x + 3 * u * t * t * c2.x + t * t * t * p1.x,
    y: u * u * u * p0.y + 3 * u * u * t * c1.y + 3 * u * t * t * c2.y + t * t * t * p1.y,
  };
}

/** A point on a quadratic bezier. */
function quadAt(p0: Point, c: Point, p1: Point, t: number): Point {
  const u = 1 - t;
  return { x: u * u * p0.x + 2 * u * t * c.x + t * t * p1.x, y: u * u * p0.y + 2 * u * t * c.y + t * t * p1.y };
}

/**
 * The straight runs of a path.
 *
 * Only `L` segments: a crossing lands on a long horizontal or vertical run
 * essentially always, and the rounded corners a step path uses are 12px of
 * arc that a hop would sit awkwardly on. Curves are skipped rather than
 * approximated, which keeps the geometry exact for the paths it does handle.
 */
export function straightRuns(d: string): Segment[] {
  const out: Segment[] = [];
  // Commands are single letters followed by numbers. Only M, L and Q appear
  // in the paths this app draws.
  const tokens = d.match(/[MLQCA][^MLQCA]*/gi) ?? [];
  let at: Point | null = null;
  for (const token of tokens) {
    const kind = token[0]!.toUpperCase();
    const nums = (token.slice(1).match(/-?\d*\.?\d+(?:e-?\d+)?/g) ?? []).map(Number);
    if (kind === 'M' && nums.length >= 2) {
      at = { x: nums[0]!, y: nums[1]! };
    } else if (kind === 'L' && nums.length >= 2) {
      const next = { x: nums[0]!, y: nums[1]! };
      if (at) out.push({ x: at.x, y: at.y, x2: next.x, y2: next.y });
      at = next;
    } else if (kind === 'C' && nums.length >= 6 && at) {
      // A bezier link is one cubic curve, and skipping curves meant
      // bezier links never hopped and nothing hopped over them. Cut into
      // short pieces instead. Smooth-step's small `Q` corners stay skipped, as
      // above — a hop does not belong on a 12px corner.
      const c1 = { x: nums[0]!, y: nums[1]! };
      const c2 = { x: nums[2]!, y: nums[3]! };
      const end = { x: nums[4]!, y: nums[5]! };
      let prev = at;
      for (let i = 1; i <= CURVE_PIECES; i++) {
        const p = cubicAt(at, c1, c2, end, i / CURVE_PIECES);
        out.push({ x: prev.x, y: prev.y, x2: p.x, y2: p.y, curved: true });
        prev = p;
      }
      at = end;
    } else if (nums.length >= 2) {
      // Any curve: move the pen to its end without recording a run.
      at = { x: nums[nums.length - 2]!, y: nums[nums.length - 1]! };
    }
  }
  return coalesceCollinear(out);
}

/** Merge consecutive runs that lie on one straight line.
 *
 *  React Flow's smoothstep emits its 20px border offsets as extra waypoints,
 *  so one visually straight segment arrives as two or three collinear runs
 *  (`186.5→206.5→341.5→476.5`, all on the same y). A crossing that lands near
 *  one of those internal joints then falls at a run boundary and the hop is
 *  dropped for being too close to an end — which is why crossings under a
 *  smoothstep link stopped hopping. Coalescing makes each straight line one
 *  run again, so a crossing anywhere along it is comfortably mid-run. */
function coalesceCollinear(runs: Segment[]): Segment[] {
  const out: Segment[] = [];
  for (const r of runs) {
    if (r.x === r.x2 && r.y === r.y2) continue; // a zero-length joint
    const last = out[out.length - 1];
    if (last && !last.curved && !r.curved) {
      const a = { x: last.x2 - last.x, y: last.y2 - last.y };
      const b = { x: r.x2 - r.x, y: r.y2 - r.y };
      const joined = last.x2 === r.x && last.y2 === r.y;
      const collinear = Math.abs(a.x * b.y - a.y * b.x) < 1e-6 && a.x * b.x + a.y * b.y > 0;
      if (joined && collinear) {
        last.x2 = r.x2;
        last.y2 = r.y2;
        continue;
      }
    }
    out.push({ ...r });
  }
  return out;
}

let comparisons = 0;

/** How many pairs of runs have been compared since the module was loaded.
 *  Finding crossings is this module's work, and this is its measure: a test
 *  holds the cost of a large diagram to a count of it, not to a clock. */
export function runComparisons(): number {
  return comparisons;
}

/** How near its own end a straight run's crossing is no crossing, as a
 *  fraction of the run. */
const MARGIN = 0.02;

/** The sine of the angle under which two runs are taken to lie along one
 *  another instead of crossing: one degree. */
const ALONG = 0.01745;

/** How far along the second run the last crossing `meet` found lies. */
let alongOther = 0;

/**
 * How far along `a` it crosses `b`, as a fraction of its length; NaN where
 * they do not cross. The fraction along `b` is left in `alongOther`, so one
 * comparison answers for both links: asked the other way round, the two
 * fractions come out exchanged and otherwise exactly the same.
 */
function meet(a: Segment, b: Segment): number {
  comparisons += 1;
  const rx = a.x2 - a.x;
  const ry = a.y2 - a.y;
  const sx = b.x2 - b.x;
  const sy = b.y2 - b.y;
  const denom = rx * sy - ry * sx;
  // Parallel, including two runs lying along one another. A hop on a line
  // that shares its whole length with another says nothing useful.
  if (!(Math.abs(denom) >= 1e-6)) return NaN;
  // And two runs within a degree of one direction: they are one line for as
  // far as they are within a line's width of each other, which is many
  // times a hop's width, and where exactly they pass through each other is
  // an accident of rounding. Two copies of one link a hair apart, or two
  // links sharing a stretch, crossed each other at such points all along.
  if (denom * denom < ALONG * ALONG * (rx * rx + ry * ry) * (sx * sx + sy * sy)) return NaN;
  const t = ((b.x - a.x) * sy - (b.y - a.y) * sx) / denom;
  const u = ((b.x - a.x) * ry - (b.y - a.y) * rx) / denom;
  // Strictly inside both, with a margin: a crossing right at an endpoint is
  // two links meeting at a device, which is a join and not a crossing.
  //
  // A piece of a flattened curve has sampling joints for ends, and a
  // crossing at one is a real crossing, so it takes [0, 1) instead — the open
  // end stops one crossing being counted on two neighbouring pieces. Where a
  // curve's link actually meets a device is handled by whoever asked.
  if (a.curved ? !(t >= 0 && t < 1) : !(t > MARGIN && t < 1 - MARGIN)) return NaN;
  if (b.curved ? !(u >= 0 && u < 1) : !(u > MARGIN && u < 1 - MARGIN)) return NaN;
  alongOther = u;
  return t;
}

/** Where two straight runs cross, or null. Touching ends do not count. */
export function crossing(a: Segment, b: Segment): Point | null {
  const t = meet(a, b);
  if (Number.isNaN(t)) return null;
  return { x: a.x + t * (a.x2 - a.x), y: a.y + t * (a.y2 - a.y) };
}

/** The rectangle a set of runs sits in. */
function boxOf(runs: Segment[]): { x1: number; y1: number; x2: number; y2: number } {
  let x1 = Infinity;
  let y1 = Infinity;
  let x2 = -Infinity;
  let y2 = -Infinity;
  for (const r of runs) {
    x1 = Math.min(x1, r.x, r.x2);
    y1 = Math.min(y1, r.y, r.y2);
    x2 = Math.max(x2, r.x, r.x2);
    y2 = Math.max(y2, r.y, r.y2);
  }
  return { x1, y1, x2, y2 };
}

/** A path's first and last points. */
function endsOf(d: string): Point[] {
  const nums = (d.match(/-?\d*\.?\d+(?:e-?\d+)?/g) ?? []).map(Number);
  if (nums.length < 4) return [];
  return [
    { x: nums[0]!, y: nums[1]! },
    { x: nums[nums.length - 2]!, y: nums[nums.length - 1]! },
  ];
}

/**
 * A path's runs, the rectangle they sit in and its two ends, read once.
 *
 * Every link asks about every other link's path, so each path used to be
 * taken apart once per link asking — the square of the number of links, in
 * regular expressions. A path is now read the first time anyone asks and
 * remembered by its text, which is all that identifies it.
 */
const PARSED_LIMIT = 20_000;
const parsedPaths = new Map<string, { runs: Segment[]; box: ReturnType<typeof boxOf>; ends: Point[] }>();
function parsed(d: string) {
  let hit = parsedPaths.get(d);
  if (!hit) {
    const runs = straightRuns(d);
    hit = { runs, box: boxOf(runs), ends: endsOf(d) };
    // Paths come and go as devices are dragged; nothing here is worth keeping
    // once there is this much of it.
    if (parsedPaths.size >= PARSED_LIMIT) parsedPaths.clear();
    parsedPaths.set(d, hit);
  }
  return hit;
}

/** How close to a link's own end a crossing is taken to be two links meeting
 *  at a device rather than crossing (for curves; straight runs keep
 *  their own margin). */
const END_GAP = 8;

/**
 * Which of two crossing links should hop.
 *
 * Both hopping at the same point draws two arcs through each other, which is
 * worse than no hop at all. The rule is the schematic one: the horizontal run
 * hops over the vertical. Where both runs are at the same angle the id breaks
 * the tie, so the choice is stable — it must not depend on which edge happened
 * to render first, or the hop would flicker between them.
 */
export function shouldHop(mine: Segment, theirs: Segment, myId: string, theirId: string): boolean {
  const myHorizontal = Math.abs(mine.y2 - mine.y) < Math.abs(mine.x2 - mine.x);
  const theirHorizontal = Math.abs(theirs.y2 - theirs.y) < Math.abs(theirs.x2 - theirs.x);
  if (myHorizontal !== theirHorizontal) return myHorizontal;
  return myId < theirId;
}

/**
 * Every point on this path that should carry a hop.
 *
 * `others` is every other path on the diagram, by id.
 */
export function jumpsFor(
  id: string,
  d: string,
  others: Iterable<[string, string]>,
  minGap = 10,
): Point[] {
  const { runs: mine, box: myBox, ends: myEnds } = parsed(d);
  if (mine.length === 0) return [];
  const points: Point[] = [];
  for (const [otherId, otherD] of others) {
    if (otherId === id) continue;
    const { runs: theirRuns, box, ends: theirEnds } = parsed(otherD);
    // A curve is 32 pieces, so links that cannot meet are dropped
    // before any piece is compared with any other.
    if (box.x1 > myBox.x2 || box.x2 < myBox.x1 || box.y1 > myBox.y2 || box.y2 < myBox.y1) continue;
    for (const theirs of theirRuns) {
      for (const run of mine) {
        const at = crossing(run, theirs);
        if (!at) continue;
        // Two links meeting where one ends is a join at a device, not a
        // crossing — the curve pieces have no margin of their own to say so.
        if ((run.curved || theirs.curved) &&
          [...myEnds, ...theirEnds].some((e) => Math.hypot(e.x - at.x, e.y - at.y) < END_GAP)) continue;
        if (!shouldHop(run, theirs, id, otherId)) continue;
        // Two links crossing the same run within a hop's width would draw
        // overlapping arcs; one hop reads better than a scallop.
        if (points.some((p) => Math.hypot(p.x - at.x, p.y - at.y) < minGap)) continue;
        points.push(at);
      }
    }
  }
  return points;
}

/**
 * The most hops one link is drawn with. Past it the link's remaining
 * crossings are drawn plain: a link hopping every few pixels of its length
 * is a scalloped line that says nothing a plain one does not, and each hop
 * is an arc cut into its path.
 */
export const MAX_HOPS_PER_LINK = 200;
/**
 * The most hops one page is drawn with. A diagram arranged in layers or on
 * a grid stays under it at a thousand devices; one that goes over is a
 * tangle in which every link crosses dozens of others, where the hops are
 * what the window spends its time and memory drawing. The links with the
 * fewest crossings keep their hops, the rest are drawn plain.
 */
export const MAX_HOPS_PER_PAGE = 24_000;

/**
 * The links that give up their hops for a page to stay within `most`: none
 * while the page's hops fit. Otherwise links keep theirs in order of how few
 * they have, a hop on a link with three crossings saying more than one on a
 * link with three hundred, until the next would go over; that one and those
 * with more are returned. Among links with as many hops, the order given
 * decides.
 */
export function overPageLimit(counts: readonly (readonly [string, number])[], most = MAX_HOPS_PER_PAGE): Set<string> {
  let total = 0;
  for (const [, n] of counts) total += n;
  const plain = new Set<string>();
  if (total <= most) return plain;
  const order = counts.map(([id, n], i) => ({ id, n, i })).sort((a, b) => a.n - b.n || a.i - b.i);
  let kept = 0;
  for (const { id, n } of order) {
    if (n === 0) continue;
    if (plain.size === 0 && kept + n <= most) kept += n;
    else plain.add(id);
  }
  return plain;
}

/** One crossing a link hops at, and where it comes in that link's own order
 *  of looking: the other link's place among the paths, then that link's run,
 *  then this link's. */
interface Found extends Point {
  other: number;
  theirs: number;
  mine: number;
}

/**
 * The hops of every link of a diagram, worked out together.
 *
 * `step` does a bounded amount of the work and says whether it is finished,
 * so whoever runs it can do a large diagram a slice at a time and let the
 * window draw in between; `jumpsOf` answers once it is.
 */
export interface JumpPass {
  /** Does about `budget` units of work (a unit is roughly one pair of runs
   *  compared) and returns true once every hop is known. */
  step(budget: number): boolean;
  readonly done: boolean;
  /** The points this link hops at, as `jumpsFor` gives them for it against
   *  all the others, up to `MAX_HOPS_PER_LINK` of them. A link whose path
   *  is another's, point for point, has that link's hops. Empty until the
   *  pass is done. */
  jumpsOf(id: string, minGap?: number): Point[];
  /** Whether a link asked about so far had more crossings than it is drawn
   *  with hops. */
  readonly cut: boolean;
}

/** The smallest square of the grid the runs are sorted into: below this the
 *  runs of an ordinary link spread over more squares than they save. */
const MIN_CELL = 96;
/** How many squares' worth of line the grid is sized for. A diagram spread
 *  over a huge sheet gets larger squares instead of more of them. */
const GRID_SPANS = 120_000;
/** A run reaches this far past its ends into the grid, so that two runs
 *  crossing exactly on a square's edge are still found in one square. */
const REACH = 0.5;
/** Grid squares are numbered from the middle of this many each way. */
const HALF = 2 ** 25;
/** What reading one path costs, in the units `step` is budgeted in. */
const READ_COST = 400;

/**
 * Every link's hops at once.
 *
 * `jumpsFor` asks one link's question by comparing it with every other link,
 * which for a whole diagram is every link against every other and, for two
 * curves, every piece against every piece: a thousand links were hundreds of
 * millions of comparisons, most between links nowhere near each other, or
 * between the links of one device, which lie in each other's rectangles and
 * meet only at it. Here every run is sorted into a grid of squares once, and
 * a run is compared only with the runs that share a square with it. A pair
 * that crosses is found once and given to whichever of the two hops.
 *
 * The answer is `jumpsFor`'s, point for point and in its order: the same
 * comparison, the same rule for which link hops, the same closeness to a
 * link's end and to an earlier hop.
 *
 * Links drawn along exactly the same path are one line to look at, and are
 * searched as one: the first of them stands for all, the others are given
 * its hops, and a link crossing them hops once. Searched each for itself,
 * twenty copies of every link made four hundred crossings of every one, and
 * which copy hopped over which went by their ids.
 */
export function jumpPass(paths: Iterable<[string, string]>): JumpPass {
  // By id, as the register holds them: a later path of one id replaces it.
  const order = new Map<string, number>();
  const entries: [string, string][] = [];
  const firstWith = new Map<string, number>();
  for (const [id, d] of new Map(paths)) {
    const first = firstWith.get(d);
    if (first !== undefined) {
      order.set(id, first);
      continue;
    }
    firstWith.set(d, entries.length);
    order.set(id, entries.length);
    entries.push([id, d]);
  }
  firstWith.clear();
  const count = entries.length;

  const runs: Segment[] = [];
  /** Which link each run belongs to, and where that link's runs start. */
  const linkOf: number[] = [];
  const firstRun: number[] = [];
  const ends: Point[][] = [];
  const found: Found[][] = entries.map(() => []);
  let length = 0;

  let cell = MIN_CELL;
  const grid = new Map<number, number[]>();
  let seen = new Int32Array(0);
  const squares: number[] = [];

  /** The grid squares run `a` passes through, into `squares`. The run is
   *  taken a square's length at a time, so a long diagonal claims the
   *  squares along it and not the whole rectangle it spans. */
  const squaresOf = (a: number): void => {
    squares.length = 0;
    const r = runs[a]!;
    const span = Math.hypot(r.x2 - r.x, r.y2 - r.y);
    if (!Number.isFinite(span)) return;
    const parts = Math.max(1, Math.ceil(span / cell));
    // The squares the part before covered, which this one need not repeat.
    let px0 = 1;
    let px1 = 0;
    let py0 = 1;
    let py1 = 0;
    let fromX = r.x;
    let fromY = r.y;
    for (let i = 1; i <= parts; i++) {
      const toX = i === parts ? r.x2 : r.x + ((r.x2 - r.x) * i) / parts;
      const toY = i === parts ? r.y2 : r.y + ((r.y2 - r.y) * i) / parts;
      const x0 = clampSquare(Math.floor((Math.min(fromX, toX) - REACH) / cell));
      const x1 = clampSquare(Math.floor((Math.max(fromX, toX) + REACH) / cell));
      const y0 = clampSquare(Math.floor((Math.min(fromY, toY) - REACH) / cell));
      const y1 = clampSquare(Math.floor((Math.max(fromY, toY) + REACH) / cell));
      for (let cx = x0; cx <= x1; cx++) {
        for (let cy = y0; cy <= y1; cy++) {
          if (cx >= px0 && cx <= px1 && cy >= py0 && cy <= py1) continue;
          squares.push((cx + HALF) * (2 * HALF) + (cy + HALF));
        }
      }
      px0 = x0;
      px1 = x1;
      py0 = y0;
      py1 = y1;
      fromX = toX;
      fromY = toY;
    }
  };

  /** A crossing of runs `a` and `b`, given to the link that hops there. */
  const record = (a: number, b: number, t: number, u: number): void => {
    const ra = runs[a]!;
    const rb = runs[b]!;
    const la = linkOf[a]!;
    const lb = linkOf[b]!;
    // One of the two hops, never both: the rule is the same asked from
    // either side. The point is where the hopping link finds it on its own
    // run.
    const aHops = shouldHop(ra, rb, entries[la]![0], entries[lb]![0]);
    const mine = aHops ? ra : rb;
    const f = aHops ? t : u;
    const x = mine.x + f * (mine.x2 - mine.x);
    const y = mine.y + f * (mine.y2 - mine.y);
    // Two links meeting where one ends is a join at a device, not a
    // crossing — the curve pieces have no margin of their own to say so.
    if (ra.curved || rb.curved) {
      for (const e of ends[la]!) if (Math.hypot(e.x - x, e.y - y) < END_GAP) return;
      for (const e of ends[lb]!) if (Math.hypot(e.x - x, e.y - y) < END_GAP) return;
    }
    if (aHops) found[la]!.push({ x, y, other: lb, theirs: b - firstRun[lb]!, mine: a - firstRun[la]! });
    else found[lb]!.push({ x, y, other: la, theirs: a - firstRun[la]!, mine: b - firstRun[lb]! });
  };

  type Phase = 'read' | 'size' | 'sort' | 'compare' | 'order' | 'done';
  let phase: Phase = 'read';
  let at = 0;

  const step = (budget: number): boolean => {
    let left = budget;
    while (phase !== 'done' && left > 0) {
      if (phase === 'read') {
        if (at >= count) {
          phase = 'size';
          continue;
        }
        const p = parsed(entries[at]![1]);
        firstRun.push(runs.length);
        ends.push(p.ends);
        for (const r of p.runs) {
          runs.push(r);
          linkOf.push(at);
          const span = Math.hypot(r.x2 - r.x, r.y2 - r.y);
          if (Number.isFinite(span)) length += span;
        }
        at += 1;
        left -= READ_COST;
      } else if (phase === 'size') {
        cell = Math.max(MIN_CELL, length / GRID_SPANS);
        seen = new Int32Array(runs.length).fill(-1);
        phase = 'sort';
        at = 0;
      } else if (phase === 'sort') {
        if (at >= runs.length) {
          phase = 'compare';
          at = 0;
          continue;
        }
        squaresOf(at);
        for (const key of squares) {
          const list = grid.get(key);
          if (!list) grid.set(key, [at]);
          else if (list[list.length - 1] !== at) list.push(at);
        }
        left -= squares.length + 1;
        at += 1;
      } else if (phase === 'compare') {
        if (at >= runs.length) {
          grid.clear();
          phase = 'order';
          at = 0;
          continue;
        }
        const a = at;
        const link = linkOf[a]!;
        const mine = runs[a]!;
        squaresOf(a);
        let looked = 1;
        for (const key of squares) {
          const list = grid.get(key)!;
          // Runs went in in order, so those after this one are at the end:
          // each pair is met from its earlier run and never twice.
          for (let i = list.length - 1; i >= 0; i--) {
            const b = list[i]!;
            if (b <= a) break;
            looked += 1;
            if (seen[b] === a) continue;
            seen[b] = a;
            if (linkOf[b] === link) continue;
            const t = meet(mine, runs[b]!);
            if (!Number.isNaN(t)) record(a, b, t, alongOther);
          }
        }
        left -= looked;
        at += 1;
      } else {
        if (at >= count) {
          phase = 'done';
          continue;
        }
        // The order one link meets its crossings in when it looks at every
        // other link in turn, which decides which of two close hops is kept.
        const list = found[at]!;
        if (list.length > 1) list.sort((p, q) => p.other - q.other || p.theirs - q.theirs || p.mine - q.mine);
        left -= list.length + 1;
        at += 1;
      }
    }
    return phase === 'done';
  };

  let cut = false;
  return {
    step,
    get done() {
      return phase === 'done';
    },
    jumpsOf(id, minGap = 10) {
      const i = order.get(id);
      if (phase !== 'done' || i === undefined) return [];
      const points = apart(found[i]!, minGap, MAX_HOPS_PER_LINK + 1);
      if (points.length <= MAX_HOPS_PER_LINK) return points;
      cut = true;
      points.length = MAX_HOPS_PER_LINK;
      return points;
    },
    get cut() {
      return cut;
    },
  };
}

function clampSquare(c: number): number {
  return c < -HALF ? -HALF : c >= HALF ? HALF - 1 : c;
}

/** Past this many hops on one link, earlier hops are looked up by where they
 *  are instead of walked through for each new one. */
const WALK_LIMIT = 24;

/**
 * The crossings a link keeps, in order: one that falls within a hop's width
 * of one already kept is dropped. Two links crossing the same run that close
 * would draw overlapping arcs; one hop reads better than a scallop. No more
 * than `most` are kept.
 */
function apart(list: readonly Point[], minGap: number, most = Infinity): Point[] {
  const points: Point[] = [];
  if (list.length <= WALK_LIMIT || !(minGap > 0)) {
    for (const at of list) {
      if (points.length >= most) break;
      if (points.some((p) => Math.hypot(p.x - at.x, p.y - at.y) < minGap)) continue;
      points.push({ x: at.x, y: at.y });
    }
    return points;
  }
  // The same rule, with the kept hops filed by the square of `minGap` they
  // are in: anything closer than that is in the same square or one beside it.
  const kept = new Map<number, Point[]>();
  for (const at of list) {
    if (points.length >= most) break;
    const cx = clampSquare(Math.floor(at.x / minGap));
    const cy = clampSquare(Math.floor(at.y / minGap));
    let close = false;
    for (let dx = -1; dx <= 1 && !close; dx++) {
      for (let dy = -1; dy <= 1 && !close; dy++) {
        const near = kept.get((cx + dx + HALF) * (2 * HALF) + (cy + dy + HALF));
        if (near && near.some((p) => Math.hypot(p.x - at.x, p.y - at.y) < minGap)) close = true;
      }
    }
    if (close) continue;
    const point = { x: at.x, y: at.y };
    points.push(point);
    const key = (cx + HALF) * (2 * HALF) + (cy + HALF);
    const here = kept.get(key);
    if (here) here.push(point);
    else kept.set(key, [point]);
  }
  return points;
}

/** How the hops of a path are drawn, and how many were. */
export interface HopsDrawn {
  /** Each hop left out of the path, which stops where the hop begins and
   *  starts again where it ends, and its arc added to `d` here: the hops as
   *  a path of their own, to be drawn beside the line. An arc in a path
   *  that runs the length of a page costs the engine that paints on the
   *  processor far more than it shows: sixty-five of them on such links
   *  were half of every frame of a pan, and the same arcs in a short path
   *  of their own, beside a line of straight runs, were none of it. */
  apart?: { d: string };
  /** Counts the hops cut into the path. */
  tally?: { hops: number };
}

const round2 = (n: number) => Math.round(n * 100) / 100;

/** A hop from `a` to `b`, both already on the line. */
function hop(a: Point, b: Point, radius: number, how: HopsDrawn | undefined): string {
  if (how?.tally) how.tally.hops += 1;
  const from = `${round2(a.x)},${round2(a.y)}`;
  const arc = `A${radius},${radius} 0 0 1 ${round2(b.x)},${round2(b.y)}`;
  if (!how?.apart) return `L${from}${arc}`;
  how.apart.d += `M${from}${arc}`;
  return `L${from}M${round2(b.x)},${round2(b.y)}`;
}

/**
 * The same path with a little arc at each crossing.
 *
 * Only `L` runs are rewritten, so the rounded corners of a step path and any
 * curve are handed back untouched.
 */
export function withJumps(d: string, jumps: Point[], radius = 5, how?: HopsDrawn): string {
  if (jumps.length === 0) return d;
  // A path with a cubic curve has no straight run to cut the hop into,
  // so it is drawn as a fine polyline with the hop cut in by distance along it.
  if (/C/i.test(d)) return withJumpsAlongCurve(d, jumps, radius, how);
  const tokens = d.match(/[MLQCA][^MLQCA]*/gi) ?? [];
  let at: Point | null = null;
  let out = '';
  // Consecutive collinear `L` runs are one straight line for hop purposes —
  // smoothstep splits a straight segment at its border offsets, and a hop
  // near one of those joints was being dropped for sitting at a run's end
  // (the crossings-do-not-hop bug). Buffer a straight run's start and end,
  // and flush it as one span the moment the direction changes.
  let runStart: Point | null = null;
  const flushRun = (end: Point) => {
    if (runStart) out += rewriteRun(runStart, end, jumps, radius, how);
    else out += `L${end.x},${end.y}`;
    runStart = null;
  };

  for (const token of tokens) {
    const kind = token[0]!.toUpperCase();
    const nums = (token.slice(1).match(/-?\d*\.?\d+(?:e-?\d+)?/g) ?? []).map(Number);
    if (kind === 'L' && nums.length >= 2 && at) {
      const end = { x: nums[0]!, y: nums[1]! };
      if (end.x === at.x && end.y === at.y) continue; // zero-length joint
      if (runStart) {
        const a = { x: at.x - runStart.x, y: at.y - runStart.y };
        const b = { x: end.x - at.x, y: end.y - at.y };
        const collinear = Math.abs(a.x * b.y - a.y * b.x) < 1e-6 && a.x * b.x + a.y * b.y > 0;
        if (!collinear) flushRun(at);
      }
      if (!runStart) runStart = at;
      at = end;
      continue;
    }
    if (runStart && at) flushRun(at);
    out += token;
    if (nums.length >= 2) at = { x: nums[nums.length - 2]!, y: nums[nums.length - 1]! };
  }
  if (runStart && at) flushRun(at);
  return out;
}

/** One straight run, cut at each hop and stitched back with arcs. */
function rewriteRun(from: Point, to: Point, jumps: Point[], radius: number, how?: HopsDrawn): string {
  const length = Math.hypot(to.x - from.x, to.y - from.y);
  if (length < radius * 3) return `L${to.x},${to.y}`;
  const ux = (to.x - from.x) / length;
  const uy = (to.y - from.y) / length;

  const along = jumps
    .map((j) => ({ j, t: (j.x - from.x) * ux + (j.y - from.y) * uy }))
    // On this run, and far enough from either end that the arc is not cut off.
    .filter(({ j, t }) => {
      if (t <= radius * 1.2 || t >= length - radius * 1.2) return false;
      const px = from.x + ux * t;
      const py = from.y + uy * t;
      return Math.hypot(px - j.x, py - j.y) < 0.6;
    })
    .sort((a, b) => a.t - b.t);

  if (along.length === 0) return `L${to.x},${to.y}`;

  let out = '';
  for (const { t } of along) {
    const ax = from.x + ux * (t - radius);
    const ay = from.y + uy * (t - radius);
    const bx = from.x + ux * (t + radius);
    const by = from.y + uy * (t + radius);
    // sweep 1 so every hop bows the same way along the line's direction,
    // which is what makes a row of them look deliberate rather than random.
    out += hop({ x: ax, y: ay }, { x: bx, y: by }, radius, how);
  }
  return `${out}L${to.x},${to.y}`;
}

/** A path as a fine polyline: straight runs kept, curves cut into pieces. */
function flatten(d: string): Point[] {
  const tokens = d.match(/[MLQCA][^MLQCA]*/gi) ?? [];
  const pts: Point[] = [];
  let at: Point | null = null;
  for (const token of tokens) {
    const kind = token[0]!.toUpperCase();
    const nums = (token.slice(1).match(/-?\d*\.?\d+(?:e-?\d+)?/g) ?? []).map(Number);
    if (kind === 'M' && nums.length >= 2) {
      at = { x: nums[0]!, y: nums[1]! };
      pts.push(at);
    } else if (kind === 'L' && nums.length >= 2) {
      at = { x: nums[0]!, y: nums[1]! };
      pts.push(at);
    } else if (kind === 'C' && nums.length >= 6 && at) {
      const c1 = { x: nums[0]!, y: nums[1]! };
      const c2 = { x: nums[2]!, y: nums[3]! };
      const end = { x: nums[4]!, y: nums[5]! };
      for (let i = 1; i <= CURVE_PIECES; i++) pts.push(cubicAt(at, c1, c2, end, i / CURVE_PIECES));
      at = end;
    } else if (kind === 'Q' && nums.length >= 4 && at) {
      const c = { x: nums[0]!, y: nums[1]! };
      const end = { x: nums[2]!, y: nums[3]! };
      for (let i = 1; i <= 8; i++) pts.push(quadAt(at, c, end, i / 8));
      at = end;
    } else if (nums.length >= 2) {
      at = { x: nums[nums.length - 2]!, y: nums[nums.length - 1]! };
      pts.push(at);
    }
  }
  return pts;
}

/**
 * Hops on a path that curves: the path redrawn as a fine polyline,
 * with each hop cut in by its distance along the line, so a hop may span
 * several pieces of the curve and still read as one arc.
 */
function withJumpsAlongCurve(d: string, jumps: Point[], radius: number, how?: HopsDrawn): string {
  const pts = flatten(d);
  if (pts.length < 2) return d;
  const cum = [0];
  for (let i = 1; i < pts.length; i++) {
    cum.push(cum[i - 1]! + Math.hypot(pts[i]!.x - pts[i - 1]!.x, pts[i]!.y - pts[i - 1]!.y));
  }
  const total = cum[cum.length - 1]!;
  const pointAt = (s: number): Point => {
    let i = 1;
    while (i < pts.length - 1 && cum[i]! < s) i++;
    const span = cum[i]! - cum[i - 1]! || 1;
    const f = (s - cum[i - 1]!) / span;
    return { x: pts[i - 1]!.x + (pts[i]!.x - pts[i - 1]!.x) * f, y: pts[i - 1]!.y + (pts[i]!.y - pts[i - 1]!.y) * f };
  };
  // Each hop's distance along the line: the nearest point on the polyline.
  const along: number[] = [];
  for (const j of jumps) {
    let best = Infinity;
    let bestS = 0;
    for (let i = 1; i < pts.length; i++) {
      const a = pts[i - 1]!;
      const b = pts[i]!;
      const len = Math.hypot(b.x - a.x, b.y - a.y) || 1;
      const t = Math.max(0, Math.min(1, ((j.x - a.x) * (b.x - a.x) + (j.y - a.y) * (b.y - a.y)) / (len * len)));
      const px = a.x + (b.x - a.x) * t;
      const py = a.y + (b.y - a.y) * t;
      const dist = Math.hypot(px - j.x, py - j.y);
      if (dist < best) {
        best = dist;
        bestS = cum[i - 1]! + len * t;
      }
    }
    if (best < 1 && bestS > radius * 1.2 && bestS < total - radius * 1.2) along.push(bestS);
  }
  if (along.length === 0) return d;
  along.sort((a, b) => a - b);

  const round = (n: number) => Math.round(n * 100) / 100;
  let out = `M${round(pts[0]!.x)},${round(pts[0]!.y)}`;
  let i = 1;
  let skipTo = -Infinity;
  for (const s of along) {
    if (s - radius < skipTo) continue; // overlapping hops read as one
    while (i < pts.length && cum[i]! < s - radius) {
      if (cum[i]! > skipTo) out += `L${round(pts[i]!.x)},${round(pts[i]!.y)}`;
      i++;
    }
    const a = pointAt(s - radius);
    const b = pointAt(s + radius);
    out += hop(a, b, radius, how);
    skipTo = s + radius;
    while (i < pts.length && cum[i]! <= skipTo) i++;
  }
  for (; i < pts.length; i++) out += `L${round(pts[i]!.x)},${round(pts[i]!.y)}`;
  return out;
}
