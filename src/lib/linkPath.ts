/**
 * A laid-out link as the path that is drawn.
 *
 * `layoutLinks` says where a link's ends are and, for an orthogonal link,
 * where its corners are; this turns that into the SVG path and the point its
 * centre label hangs at. One function for the canvas and the export, so the
 * two cannot draw the same link differently.
 */
import { CORNER_RADIUS, routePath } from './avoidRoute';
import { bezierPath, bezierPoints, curveBetween } from './bezierPath';
import { type LinkLayout, type Pt, orthoPoints, squareWaypoints } from './linkLayout';
import { waypointRoute } from './waypointRoute';
import type { LinkData } from '../types/domain';

const round2 = (n: number) => Math.round(n * 100) / 100;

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
  if (lay.points && lay.points.length === 4) {
    // Over or under what stands between its two devices.
    const [, up, down] = lay.points as [Pt, Pt, Pt, Pt];
    const label = { labelX: round2((up.x + down.x) / 2), labelY: up.y };
    if (kind === 'straight') return { path: `M${s.x},${s.y}L${up.x},${up.y}L${down.x},${down.y}L${t.x},${t.y}`, ...label, corners: [...lay.points] };
    return { path: `M${s.x},${s.y}Q${s.x},${up.y} ${up.x},${up.y}L${down.x},${down.y}Q${t.x},${down.y} ${t.x},${t.y}`, ...label, corners: null };
  }
  if (kind === 'straight') {
    return { path: `M${s.x},${s.y}L${t.x},${t.y}`, labelX: (s.x + t.x) / 2, labelY: (s.y + t.y) / 2, corners: [s, t] };
  }
  const [path, labelX, labelY] = bezierPath(curveBetween(s, t, curvature));
  return { path, labelX, labelY, corners: null };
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
  if (lay.points) return [...lay.points];
  if (kind === 'straight') return [s, t];
  return bezierPoints(curveBetween(s, t, curvature));
}
