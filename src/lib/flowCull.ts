/**
 * Drawing only what is in sight, on a large page.
 *
 * A page of a thousand devices zoomed in to read shows fifteen of them.
 * Every device and link drawn costs the browser on each frame whether it is
 * in sight or not: the page's elements are walked to paint and to layer
 * what moved, and each one's place is worked out again. Past
 * `CULL_MIN_NODES` objects the canvas hands that to React Flow, which then
 * keeps elements only for what the window shows. Below it nothing changes:
 * a small page is drawn whole, as it always was.
 *
 * React Flow draws every object once whatever the window shows, to measure
 * it and its handles, unless it is told both up front. A device's size is
 * its own, and its four handles are at the middles of its sides, so both
 * are said here (`sizeHints`), and a large page opens without first
 * drawing all of itself.
 *
 * React Flow keeps a link while the box round its two devices is in the
 * window, and has no other say for links. A link bent by hand through a
 * point far from both, or a curve bowed well outside them, can have its
 * line in the window while that box is not, and would not be drawn. A page
 * holding such a link is drawn whole (`someLinkLeavesItsEnds`).
 */
import { Position, type Node } from '@xyflow/react';

import type { LinkLayout } from './linkLayout';
import { linkReach } from './linkPath';
import type { LinkData } from '../types/domain';

/** From this many objects on, a page is drawn only where it is in sight.
 *  Never on paper, which is printed from the elements. */
export const CULL_MIN_NODES = 500;

/** How far a link's line may run outside the box round its two ends and
 *  the page still be drawn only where it is in sight. A link the page
 *  routes round a device passes that box by less than half of this. */
export const ROUTE_MARGIN = 40;

/** Whether the page is drawn only where it is in sight: a large one, not
 *  for paper, with no link running far from its two ends. */
export function drawnInSight(page: { printing: boolean; objects: number; strays: boolean }): boolean {
  return !page.printing && page.objects >= CULL_MIN_NODES && !page.strays;
}

interface Bounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Whether a line through `route` leaves the box round its two ends' boxes
 *  by more than `margin`. */
export function leavesItsEnds(route: readonly { x: number; y: number }[], a: Bounds, b: Bounds, margin = ROUTE_MARGIN): boolean {
  const x1 = Math.min(a.x, b.x) - margin;
  const y1 = Math.min(a.y, b.y) - margin;
  const x2 = Math.max(a.x + a.width, b.x + b.width) + margin;
  const y2 = Math.max(a.y + a.height, b.y + b.height) + margin;
  return route.some((p) => p.x < x1 || p.x > x2 || p.y < y1 || p.y > y2);
}

interface PlacedNode {
  id: string;
  position: { x: number; y: number };
  width?: number;
  height?: number;
  measured?: { width?: number; height?: number };
}

/**
 * Whether any link on the page is drawn far from its two ends: `layout` is
 * the page's link layout, and each link's own bend and curve are read from
 * its data, as the link draws itself. A link with an end that is not drawn,
 * or one the page has not laid out, has no line to lose.
 */
export function someLinkLeavesItsEnds(
  nodes: readonly PlacedNode[],
  edges: readonly { id: string; source: string; target: string; data?: unknown }[],
  layout: ReadonlyMap<string, Pick<LinkLayout, 's' | 't' | 'points'>>,
  margin = ROUTE_MARGIN,
): boolean {
  if (edges.length === 0) return false;
  const boxes = new Map<string, Bounds>();
  for (const n of nodes) {
    boxes.set(n.id, { x: n.position.x, y: n.position.y, width: n.measured?.width ?? n.width ?? 0, height: n.measured?.height ?? n.height ?? 0 });
  }
  for (const e of edges) {
    const lay = layout.get(e.id);
    const a = boxes.get(e.source);
    const b = boxes.get(e.target);
    if (!lay || !a || !b) continue;
    const d = (e.data ?? {}) as Partial<Pick<LinkData, 'pathType' | 'waypoints' | 'curvature'>>;
    if (leavesItsEnds(linkReach(d.pathType, lay, d.waypoints ?? [], d.curvature), a, b, margin)) return true;
  }
  return false;
}

type Handles = NonNullable<Node['handles']>;

const NO_HANDLES: Handles = [];
const sets = new Map<string, Handles>();

/** The four handles of an object of this size, one at the middle of each
 *  side, as the object's own element has them. One list per size, shared. */
export function sideHandles(width: number, height: number): Handles {
  const key = `${width}x${height}`;
  let set = sets.get(key);
  if (!set) {
    set = [
      { id: 't', type: 'source', position: Position.Top, x: width / 2, y: 0, width: 1, height: 1 },
      { id: 'r', type: 'source', position: Position.Right, x: width, y: height / 2, width: 1, height: 1 },
      { id: 'b', type: 'source', position: Position.Bottom, x: width / 2, y: height, width: 1, height: 1 },
      { id: 'l', type: 'source', position: Position.Left, x: 0, y: height / 2, width: 1, height: 1 },
    ];
    sets.set(key, set);
  }
  return set;
}

/**
 * What React Flow is told about an object it has not drawn yet: its size
 * and where its handles are. Null for an object whose size is not its own
 * (one that takes the size of what it holds): that one is drawn once and
 * measured, as before. `linked` is whether links can end on it; text and
 * notes have no handles.
 */
export function sizeHints(
  node: { width?: number; height?: number; measured?: { width?: number; height?: number } },
  linked: boolean,
): { handles: Handles; measured: { width?: number; height?: number } } | null {
  const { width, height } = node;
  if (typeof width !== 'number' || typeof height !== 'number' || !(width > 0) || !(height > 0)) return null;
  const measured = node.measured?.width && node.measured?.height ? node.measured : { width, height };
  return { handles: linked ? sideHandles(width, height) : NO_HANDLES, measured };
}
