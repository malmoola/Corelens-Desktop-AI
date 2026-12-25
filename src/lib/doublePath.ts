/**
 * The two thin lines a bundle is drawn as, worked out from its one line.
 *
 * They are two parallel paths, not one wide stroke with its middle cut out
 * by a mask. WebKit, the window on a Mac and on Linux, paints a mask into a
 * picture once, at the zoom it is first asked for, and at another zoom lays
 * that same picture over a line drawn at the new size: after a zoom the
 * line was gone but for slivers, until the page was opened again. Whatever
 * is under the link still shows between the two.
 *
 * The commands are the ones a drawn link has: M, L, Q, C, and A for a hop
 * over a crossing. Both lines go the way the link goes, so a dash starts at
 * the same end of each.
 */
interface Pt { x: number; y: number }
/** A straight run (two points) or a cubic (four). */
type Piece = Pt[];

const CURVE_PIECES = 8;
const CORNER_PIECES = 2;

const mid = (a: Pt, b: Pt, t: number): Pt => ({ x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t });

/** A cubic cut into `n` cubics of the same length in t. */
function cut(c: Piece, n: number): Piece[] {
  const out: Piece[] = [];
  let rest = c;
  for (let i = n; i > 1; i--) {
    const t = 1 / i;
    const [p0, p1, p2, p3] = rest as [Pt, Pt, Pt, Pt];
    const a = mid(p0, p1, t);
    const b = mid(p1, p2, t);
    const d = mid(p2, p3, t);
    const ab = mid(a, b, t);
    const bd = mid(b, d, t);
    const at = mid(ab, bd, t);
    out.push([p0, a, ab, at]);
    rest = [at, bd, d, p3];
  }
  out.push(rest);
  return out;
}

/** An arc of a circle, as an SVG path has it, as cubics. */
function arc(from: Pt, r0: number, large: boolean, sweep: boolean, to: Pt): Piece[] {
  const half = Math.hypot(to.x - from.x, to.y - from.y) / 2;
  if (half === 0) return [];
  // A radius too small to reach is grown until it does, as SVG says.
  const r = Math.max(r0, half);
  const h = Math.sqrt(Math.max(0, r * r - half * half)) * (large === sweep ? -1 : 1);
  const cx = (from.x + to.x) / 2 - (h * (to.y - from.y)) / (2 * half);
  const cy = (from.y + to.y) / 2 + (h * (to.x - from.x)) / (2 * half);
  const start = Math.atan2(from.y - cy, from.x - cx);
  let turn = Math.atan2(to.y - cy, to.x - cx) - start;
  if (sweep && turn <= 0) turn += 2 * Math.PI;
  if (!sweep && turn >= 0) turn -= 2 * Math.PI;
  const n = Math.max(1, Math.ceil(Math.abs(turn) / (Math.PI / 2) - 1e-6));
  const step = turn / n;
  const k = (4 / 3) * Math.tan(step / 4) * r;
  const out: Piece[] = [];
  let p = from;
  for (let i = 1; i <= n; i++) {
    const a = start + step * (i - 1);
    const b = start + step * i;
    const q = i === n ? to : { x: cx + r * Math.cos(b), y: cy + r * Math.sin(b) };
    out.push([p, { x: p.x - k * Math.sin(a), y: p.y + k * Math.cos(a) }, { x: q.x + k * Math.sin(b), y: q.y - k * Math.cos(b) }, q]);
    p = q;
  }
  return out;
}

/** A path as runs of pieces, a run for each M. */
function piecesOf(d: string): Piece[][] {
  const runs: Piece[][] = [];
  let run: Piece[] = [];
  let at: Pt = { x: 0, y: 0 };
  const go = (pieces: Piece[], to: Pt) => {
    run.push(...pieces);
    at = to;
  };
  for (const token of d.match(/[MLQCA][^MLQCA]*/gi) ?? []) {
    const kind = token[0]!.toUpperCase();
    const n = (token.slice(1).match(/-?\d*\.?\d+(?:e-?\d+)?/g) ?? []).map(Number);
    const end = { x: n[n.length - 2]!, y: n[n.length - 1]! };
    if (kind === 'M' && n.length >= 2) {
      run = [];
      runs.push(run);
      at = end;
    } else if (kind === 'L' && n.length >= 2) {
      if (end.x !== at.x || end.y !== at.y) go([[at, end]], end);
    } else if (kind === 'Q' && n.length >= 4) {
      const c = { x: n[0]!, y: n[1]! };
      go(cut([at, mid(at, c, 2 / 3), mid(end, c, 2 / 3), end], CORNER_PIECES), end);
    } else if (kind === 'C' && n.length >= 6) {
      go(cut([at, { x: n[0]!, y: n[1]! }, { x: n[2]!, y: n[3]! }, end], CURVE_PIECES), end);
    } else if (kind === 'A' && n.length >= 7) {
      go(arc(at, n[0]!, n[3] === 1, n[4] === 1, end), end);
    }
  }
  return runs;
}

/** The way a piece goes at one of its points, as a unit; null when all of
 *  it is one point. */
function wayAt(p: Piece, from: 'start' | 'end'): Pt | null {
  const pts = from === 'start' ? p : [...p].reverse();
  for (let i = 1; i < pts.length; i++) {
    const dx = pts[i]!.x - pts[0]!.x;
    const dy = pts[i]!.y - pts[0]!.y;
    const len = Math.hypot(dx, dy);
    if (len > 1e-6) return from === 'start' ? { x: dx / len, y: dy / len } : { x: -dx / len, y: -dy / len };
  }
  return null;
}

/** A corner of the parallel line: `p` moved off both ways that meet there. */
function corner(p: Pt, a: Pt, b: Pt, off: number): Pt {
  const dot = a.x * b.x + a.y * b.y;
  // Turning back on itself has no corner to go round: straight off the line.
  const k = dot < -0.6 ? off : off / (1 + dot);
  const nx = dot < -0.6 ? -b.y : -(a.y + b.y);
  const ny = dot < -0.6 ? b.x : a.x + b.x;
  return { x: p.x + nx * k, y: p.y + ny * k };
}

const say = (p: Pt) => `${Math.round(p.x * 100) / 100},${Math.round(p.y * 100) / 100}`;

function parallel(run: Piece[], off: number): string {
  const kept = run.map((p) => ({ p, start: wayAt(p, 'start'), end: wayAt(p, 'end') })).filter((x) => x.start && x.end) as { p: Piece; start: Pt; end: Pt }[];
  if (kept.length === 0) return '';
  let out = `M${say(corner(kept[0]!.p[0]!, kept[0]!.start, kept[0]!.start, off))}`;
  kept.forEach(({ p, start, end }, i) => {
    const to = corner(p[p.length - 1]!, end, kept[i + 1]?.start ?? end, off);
    if (p.length === 2) {
      out += `L${say(to)}`;
      return;
    }
    // Each leg of the curve's frame moved over by the same distance, and
    // met with the next: the parallel of a short piece of curve to well
    // under a hundredth of the piece.
    const between = Math.hypot(p[2]!.x - p[1]!.x, p[2]!.y - p[1]!.y) > 1e-6
      ? { x: p[2]!.x - p[1]!.x, y: p[2]!.y - p[1]!.y }
      : start;
    const len = Math.hypot(between.x, between.y);
    const middle = { x: between.x / len, y: between.y / len };
    out += `C${say(corner(p[1]!, start, middle, off))} ${say(corner(p[2]!, middle, end, off))} ${say(to)}`;
  });
  return out;
}

/** The path of both lines of a doubled link, `off` to each side of `d`; ''
 *  for a path with no length. */
export function doublePath(d: string, off: number): string {
  return piecesOf(d).map((run) => parallel(run, off) + parallel(run, -off)).join('');
}
