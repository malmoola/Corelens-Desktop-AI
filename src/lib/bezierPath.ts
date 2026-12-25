/** A cubic bezier link whose bow the operator can actually change.
 *
 *  React Flow's `getBezierPath` accepts a `curvature` option and, in the
 *  version this app pins, ignores it — every value produces the identical
 *  path, which is why the curve handle appeared to do nothing. So the curve
 *  is computed here instead: each end leaves along the side its handle is on,
 *  and `curvature` is how far the control point travels along that direction
 *  as a fraction of the span. 0.5 reproduces what React Flow drew, so a
 *  diagram made before this looks the same until someone drags the handle.
 */
export type Side = 'left' | 'right' | 'top' | 'bottom';

export interface BezierInput {
  sourceX: number;
  sourceY: number;
  targetX: number;
  targetY: number;
  sourcePosition?: Side;
  targetPosition?: Side;
  /** The way each end leaves, as a unit vector, where it is not square to
   *  its side — the outward normal of a ring or a slope. Wins over the
   *  side's own direction. */
  sourceDir?: { x: number; y: number };
  targetDir?: { x: number; y: number };
  curvature?: number;
}

const SIDE_NAME = { t: 'top', r: 'right', b: 'bottom', l: 'left' } as const satisfies Record<string, Side>;

/** An end of a link as the page's link layout gives it. */
interface CurveEnd {
  x: number;
  y: number;
  side: keyof typeof SIDE_NAME;
  n?: { x: number; y: number };
}

/** The curve drawn between two laid-out ends. */
export function curveBetween(s: CurveEnd, t: CurveEnd, curvature?: number): BezierInput {
  return {
    sourceX: s.x,
    sourceY: s.y,
    targetX: t.x,
    targetY: t.y,
    sourcePosition: SIDE_NAME[s.side],
    targetPosition: SIDE_NAME[t.side],
    // Round a ring or on a slope a curve leaves along the outline's normal,
    // not square to the side the end is counted on.
    ...(s.n ? { sourceDir: s.n } : {}),
    ...(t.n ? { targetDir: t.n } : {}),
    curvature,
  };
}

/** The unit vector pointing out of a node from the given side. */
function outward(side: Side | undefined, fallbackX: number, fallbackY: number): { x: number; y: number } {
  switch (side) {
    case 'left': return { x: -1, y: 0 };
    case 'right': return { x: 1, y: 0 };
    case 'top': return { x: 0, y: -1 };
    case 'bottom': return { x: 0, y: 1 };
    default:
      // No side given: leave along the dominant axis of the span.
      return Math.abs(fallbackX) >= Math.abs(fallbackY)
        ? { x: Math.sign(fallbackX) || 1, y: 0 }
        : { x: 0, y: Math.sign(fallbackY) || 1 };
  }
}

/** The two control points of the curve between the ends: where each end's
 *  reach along its own direction stops. */
export function bezierControls(input: BezierInput): { c1: { x: number; y: number }; c2: { x: number; y: number } } {
  const { sourceX: sx, sourceY: sy, targetX: tx, targetY: ty } = input;
  const c = input.curvature ?? 0.5;
  const dx = tx - sx;
  const dy = ty - sy;
  const s = input.sourceDir ?? outward(input.sourcePosition, dx, dy);
  const t = input.targetDir ?? outward(input.targetPosition, -dx, -dy);
  // Each control point reaches along its own end's axis, scaled by the span
  // measured on that axis — not the diagonal. On the diagonal the two reaches
  // overshoot each other and the curve doubles back on itself; on the axis,
  // curvature 0.5 puts both controls on the midline, which is exactly the
  // curve React Flow drew before, so nothing already on a diagram moves.
  // An end leaving on a slant reaches by the span measured along its own
  // direction, which is the same thing for a side.
  const axis = (v: { x: number; y: number }) => Math.max(1, Math.abs(dx * v.x + dy * v.y));
  return {
    c1: { x: sx + s.x * axis(s) * c, y: sy + s.y * axis(s) * c },
    c2: { x: tx + t.x * axis(t) * c, y: ty + t.y * axis(t) * c },
  };
}

const round = (n: number) => Math.round(n * 100) / 100;

/** `[path, labelX, labelY]`, the shape React Flow's own helpers return. */
export function bezierPath(input: BezierInput): [string, number, number] {
  const { sourceX: sx, sourceY: sy, targetX: tx, targetY: ty } = input;
  const { c1, c2 } = bezierControls(input);
  const path =
    `M${round(sx)},${round(sy)} C${round(c1.x)},${round(c1.y)} ${round(c2.x)},${round(c2.y)} ${round(tx)},${round(ty)}`;
  // The point at t=0.5 on the cubic, which is where a centre label belongs.
  const mid = (a: number, b: number, d: number, e: number) => (a + 3 * b + 3 * d + e) / 8;
  return [path, round(mid(sx, c1.x, c2.x, tx)), round(mid(sy, c1.y, c2.y, ty))];
}

/** Points along the curve between the ends, both ends included: `steps`
 *  equal steps of the curve's own parameter. */
export function bezierPoints(input: BezierInput, steps = 16): { x: number; y: number }[] {
  const { sourceX: sx, sourceY: sy, targetX: tx, targetY: ty } = input;
  const { c1, c2 } = bezierControls(input);
  const at = (u: number, a: number, b: number, d: number, e: number) => {
    const v = 1 - u;
    return v * v * v * a + 3 * v * v * u * b + 3 * v * u * u * d + u * u * u * e;
  };
  const out: { x: number; y: number }[] = [];
  for (let i = 0; i <= steps; i += 1) {
    const u = i / steps;
    out.push({ x: round(at(u, sx, c1.x, c2.x, tx)), y: round(at(u, sy, c1.y, c2.y, ty)) });
  }
  return out;
}
