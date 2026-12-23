/**
 * A laid-out link as the path that is drawn.
 *
 * `layoutLinks` says where a link's ends are and, for an orthogonal link,
 * where its corners are; this turns that into the SVG path and the point its
 * centre label hangs at. One function for the canvas and the export, so the
 * two cannot draw the same link differently.
 */
import { CORNER_RADIUS, routePath } from './avoidRoute';
import { type BezierInput, bezierPath, bezierPoints } from './bezierPath';
import { type LinkLayout, type Pt, orthoPoints, squareWaypoints } from './linkLayout';
import type { Side } from './routeLinks';
import { waypointRoute } from './waypointRoute';
import type { LinkData } from '../types/domain';

const BEZIER_SIDE = { t: 'top', r: 'right', b: 'bottom', l: 'left' } as const satisfies Record<Side, string>;

/** Path types drawn as horizontal and vertical runs. */
export function isOrthogonal(kind: LinkData['pathType'] | undefined): boolean {
  const k = kind ?? 'smoothstep';
  return k === 'step' || k === 'smoothstep' || k === 'auto' || k === 'avoid';
}

export interface DrawnLink {
  path: string;
  labelX: number;
  labelY: number;
  /** The run the path is drawn along, ends included, before any corner is
   *  rounded; null for a curve, which only its path describes. */
  corners: Pt[] | null;
}

/**
 * The path for a link of `kind` laid out as `lay`. `waypoints` is the route
 * bent in by hand, if any; an orthogonal link keeps it square to its ends.
 */
export function linkPath(
  kind: LinkData['pathType'] | undefined,
  lay: Pick<LinkLayout, 's' | 't' | 'points'>,
  waypoints: readonly Pt[] = [],
  curvature?: number,
): DrawnLink {
  const { s, t } = lay;
  const ortho = isOrthogonal(kind);
  const radius = kind === 'step' ? 0 : CORNER_RADIUS;
  if (waypoints.length > 0) {
    if (ortho) {
      const corners = [s, ...squareWaypoints(s, waypoints, t), t];
      const { path, labelAt } = routePath(corners, radius);
      return { path, labelX: labelAt.x, labelY: labelAt.y, corners };
    }
    const { path, labelAt } = waypointRoute(s, [...waypoints], t);
    return { path, labelX: labelAt.x, labelY: labelAt.y, corners: [s, ...waypoints, t] };
  }
  if (ortho) {
    const corners = lay.points ?? orthoPoints(s, t);
    const { path, labelAt } = routePath(corners, radius);
    return { path, labelX: labelAt.x, labelY: labelAt.y, corners: [...corners] };
  }
  if (kind === 'straight') {
    return { path: `M${s.x},${s.y}L${t.x},${t.y}`, labelX: (s.x + t.x) / 2, labelY: (s.y + t.y) / 2, corners: [s, t] };
  }
  const [path, labelX, labelY] = bezierPath(curveOf(lay, curvature));
  return { path, labelX, labelY, corners: null };
}

/** A laid-out link as the curve drawn between its ends. */
function curveOf(lay: Pick<LinkLayout, 's' | 't'>, curvature: number | undefined): BezierInput {
  const { s, t } = lay;
  return {
    sourceX: s.x,
    sourceY: s.y,
    targetX: t.x,
    targetY: t.y,
    sourcePosition: BEZIER_SIDE[s.side],
    targetPosition: BEZIER_SIDE[t.side],
    // Round a ring or on a slope a curve leaves along the outline's normal,
    // not square to the side the end is counted on.
    ...(s.n ? { sourceDir: s.n } : {}),
    ...(t.n ? { targetDir: t.n } : {}),
    curvature,
  };
}

/**
 * Points the drawn line stays among: the box round them holds all of it.
 * The corners of a link drawn in straight runs (a rounded corner cuts
 * inside its own); for a curve, points along its bow. By the same choices
 * as `linkPath`, without writing the path.
 */
export function linkReach(
  kind: LinkData['pathType'] | undefined,
  lay: Pick<LinkLayout, 's' | 't' | 'points'>,
  waypoints: readonly Pt[] = [],
  curvature?: number,
): Pt[] {
  const { s, t } = lay;
  const ortho = isOrthogonal(kind);
  if (waypoints.length > 0) return ortho ? [s, ...squareWaypoints(s, waypoints, t), t] : [s, ...waypoints, t];
  if (ortho) return [...(lay.points ?? orthoPoints(s, t))];
  if (kind === 'straight') return [s, t];
  return bezierPoints(curveOf(lay, curvature));
}
