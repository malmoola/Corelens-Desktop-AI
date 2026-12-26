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
 * its own, and its one handle is at the middle of its top, so both
 * are said here (`sizeHints`), and a large page opens without first
 * drawing all of itself.
 *
 * React Flow keeps a link while the box round its two devices is in the
 * window, and has no other say for links. A link bent by hand through a
 * point far from both, or a curve bowed well outside them, can have its
 * line in the window while that box is not, and would not be drawn. Those
 * links are found here (`linksLeavingTheirEnds`), and the canvas draws each
 * one itself while React Flow does not (`straysToDraw`, StrayLinks.tsx).
 *
 * The other way round costs more. A link between two devices far apart has
 * a box round them as large as the page, the window is inside it wherever
 * the view is, and React Flow keeps the link whether or not any of its line
 * is there. On a page nobody has arranged yet most links are like that: of
 * the links kept, one in six had any of its line in the window, and each of
 * the rest was a path the height of the page for the browser to carry
 * through every frame. So a link React Flow keeps draws itself only while
 * its line is in or near the window (`sightLineOf`, `lineInSight`).
 */
import { Position, type Node } from '@xyflow/react';

import type { LinkLayout } from './linkLayout';
import { isOrthogonal, linkReach } from './linkPath';
import type { LinkData } from '../types/domain';

/** From this many objects on, a page is drawn only where it is in sight.
 *  Never on paper, which is printed from the elements. */
export const CULL_MIN_NODES = 500;

/** How far a link's line may run outside the box round its two ends before
 *  it is one the canvas looks after itself. A link the page routes round a
 *  device passes that box by less than half of this. */
export const ROUTE_MARGIN = 40;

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

/** A link whose line runs far from its two devices, and the box its line
 *  stays in, in the diagram's own coordinates. */
export interface StrayLink {
  id: string;
  source: string;
  target: string;
  reach: { x1: number; y1: number; x2: number; y2: number };
}

/**
 * The links on the page drawn far from their two ends: `layout` is the
 * page's link layout, and each link's own bend and curve are read from its
 * data, as the link draws itself. A link with an end that is not drawn, or
 * one the page has not laid out, has no line to lose.
 */
export function linksLeavingTheirEnds(
  nodes: readonly PlacedNode[],
  edges: readonly { id: string; source: string; target: string; data?: unknown }[],
  layout: ReadonlyMap<string, Pick<LinkLayout, 's' | 't' | 'points'>>,
  margin = ROUTE_MARGIN,
): StrayLink[] {
  const strays: StrayLink[] = [];
  if (edges.length === 0) return strays;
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
    const line = linkReach(d.pathType, lay, d.waypoints ?? [], d.curvature);
    if (!leavesItsEnds(line, a, b, margin)) continue;
    const reach = { x1: Infinity, y1: Infinity, x2: -Infinity, y2: -Infinity };
    for (const p of line) {
      reach.x1 = Math.min(reach.x1, p.x);
      reach.y1 = Math.min(reach.y1, p.y);
      reach.x2 = Math.max(reach.x2, p.x);
      reach.y2 = Math.max(reach.y2, p.y);
    }
    strays.push({ id: e.id, source: e.source, target: e.target, reach });
  }
  return strays;
}

interface DrawnNode {
  measured?: { width?: number; height?: number };
  width?: number;
  height?: number;
  internals: { positionAbsolute: { x: number; y: number } };
}

/**
 * Which of those links to draw for a view: the ones whose line may be in the
 * window while the box round their two devices is not, which is the test
 * React Flow keeps a link by, so that none is drawn twice. A link whose
 * device React Flow does not hold (a page drawn far) is not drawn at all.
 */
export function straysToDraw(
  strays: readonly StrayLink[],
  held: { get(id: string): DrawnNode | undefined },
  [tx, ty, zoom]: readonly [number, number, number],
  width: number,
  height: number,
): string[] {
  const ids: string[] = [];
  if (!width || !height) return ids;
  const x1 = -tx / zoom;
  const y1 = -ty / zoom;
  const x2 = x1 + width / zoom;
  const y2 = y1 + height / zoom;
  for (const { id, source, target, reach } of strays) {
    if (reach.x2 < x1 || reach.x1 > x2 || reach.y2 < y1 || reach.y1 > y2) continue;
    const a = held.get(source);
    const b = held.get(target);
    if (!a || !b) continue;
    const p = a.internals.positionAbsolute;
    const q = b.internals.positionAbsolute;
    const left = Math.min(p.x, q.x);
    const top = Math.min(p.y, q.y);
    const right = Math.max(p.x + (a.measured?.width ?? a.width ?? 0), q.x + (b.measured?.width ?? b.width ?? 0), left + 1);
    const bottom = Math.max(p.y + (a.measured?.height ?? a.height ?? 0), q.y + (b.measured?.height ?? b.height ?? 0), top + 1);
    if (left < x2 && right > x1 && top < y2 && bottom > y1) continue;
    ids.push(id);
  }
  return ids;
}

/** How far outside the window a link's line may run and still be drawn, in
 *  screen pixels and never less than as many of the page's: room for the
 *  band it is pressed on, the text along it and the chips by its ends. */
export const SIGHT_MARGIN = 200;
/** How far outside the window the line of a link that is drawn may run
 *  before the link is let go: further than it is taken up at, so a view
 *  moved a little there and back draws nothing again. */
export const SIGHT_KEEP = 500;

/** A link's line as points, and whether the line runs straight from each
 *  to the next (`runs`) or only stays within the box round them. */
export interface SightLine {
  points: readonly { x: number; y: number }[];
  runs: boolean;
}

/**
 * The line a link is drawn along, for asking whether any of it is in the
 * window. A link drawn in straight runs is its corners, and a curve between
 * its two ends the points along its bow, each a short run from the last. A
 * route bent by hand that is not kept square, and a curve taken over or
 * under a device, bow between their points: for those the box round the
 * points is what the line stays in.
 */
export function sightLineOf(
  kind: LinkData['pathType'] | undefined,
  lay: Pick<LinkLayout, 's' | 't' | 'points'>,
  waypoints: readonly { x: number; y: number }[] = [],
  curvature?: number,
): SightLine {
  const points = linkReach(kind, lay, waypoints, curvature);
  const runs = isOrthogonal(kind) || kind === 'straight' || (waypoints.length === 0 && !lay.points);
  return { points, runs };
}

/** Whether the run from `a` to `b` has a point in the box. */
function runMeetsBox(a: { x: number; y: number }, b: { x: number; y: number }, x1: number, y1: number, x2: number, y2: number): boolean {
  let from = 0;
  let to = 1;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  // Clipped against each side in turn; what is left of the run is in the box.
  for (const [p, q] of [[-dx, a.x - x1], [dx, x2 - a.x], [-dy, a.y - y1], [dy, y2 - a.y]] as const) {
    if (p === 0) {
      if (q < 0) return false;
      continue;
    }
    const r = q / p;
    if (p < 0) {
      if (r > to) return false;
      if (r > from) from = r;
    } else {
      if (r < from) return false;
      if (r < to) to = r;
    }
  }
  return true;
}

/**
 * Whether any of a link's line is in the window of this view, or within
 * `margin` of it. The view is React Flow's transform and the pane's size.
 * A window with no size yet shows everything.
 */
export function lineInSight(
  line: SightLine,
  [tx, ty, zoom]: readonly [number, number, number],
  width: number,
  height: number,
  margin = SIGHT_MARGIN,
): boolean {
  const { points } = line;
  if (!width || !height || !(zoom > 0) || points.length === 0) return true;
  const m = Math.max(margin, margin / zoom);
  const x1 = -tx / zoom - m;
  const y1 = -ty / zoom - m;
  const x2 = (width - tx) / zoom + m;
  const y2 = (height - ty) / zoom + m;
  if (!line.runs) {
    let left = Infinity;
    let top = Infinity;
    let right = -Infinity;
    let bottom = -Infinity;
    for (const p of points) {
      if (p.x < left) left = p.x;
      if (p.x > right) right = p.x;
      if (p.y < top) top = p.y;
      if (p.y > bottom) bottom = p.y;
    }
    return left <= x2 && right >= x1 && top <= y2 && bottom >= y1;
  }
  if (points.length === 1) return runMeetsBox(points[0]!, points[0]!, x1, y1, x2, y2);
  for (let i = 1; i < points.length; i++) {
    if (runMeetsBox(points[i - 1]!, points[i]!, x1, y1, x2, y2)) return true;
  }
  return false;
}

/** How far apart a link's ends are, across or down, before it is a long
 *  one: about a window's worth of page. Only a long link is drawn with the
 *  hops by the window alone, and with them in a path beside its line
 *  (lib/lineJumps.ts). On an arranged page, where a link runs from one row
 *  to the next, none is, and every link is drawn there as on a small page. */
export const LONG_LINK = 1200;

export function isLongLink(sx: number, sy: number, tx: number, ty: number): boolean {
  return Math.abs(sx - tx) > LONG_LINK || Math.abs(sy - ty) > LONG_LINK;
}

/**
 * The part of the page a link's hops are drawn in, for a view: the window
 * and `SIGHT_MARGIN` round it, taken out to the lines of a coarse grid, as
 * `left,top,right,bottom`. A link that crosses the window can run the
 * length of the page and hop a hundred other links on the way, all but a
 * few of them far out of sight, and each one drawn is more for the browser
 * to paint on every frame of a pan: on a page of long links, 3,600 hops
 * where six were near the window, that was most of the frame. Taken out to
 * a grid, so the same answer comes back while the view moves within a
 * square of it, and the hops are cut again only when it has moved by about
 * half a window.
 */
export function hopWindow([tx, ty, zoom]: readonly [number, number, number], width: number, height: number, margin = SIGHT_MARGIN): string {
  if (!width || !height || !(zoom > 0)) return '';
  const m = Math.max(margin, margin / zoom);
  // A square of the grid is between a quarter and a half of the window.
  const cell = 2 ** Math.floor(Math.log2(Math.max(width, height) / zoom / 2));
  const x1 = Math.floor((-tx / zoom - m) / cell) * cell;
  const y1 = Math.floor((-ty / zoom - m) / cell) * cell;
  const x2 = Math.ceil(((width - tx) / zoom + m) / cell) * cell;
  const y2 = Math.ceil(((height - ty) / zoom + m) / cell) * cell;
  return `${x1},${y1},${x2},${y2}`;
}

/** The hops among `points` that are in a hop window; all of them for no
 *  window. The list itself where none is left out. */
export function hopsInWindow<P extends { x: number; y: number }>(points: readonly P[], window: string): readonly P[] {
  if (!window || points.length === 0) return points;
  const [x1, y1, x2, y2] = window.split(',').map(Number) as [number, number, number, number];
  let all = true;
  for (const p of points) {
    if (p.x < x1 || p.x > x2 || p.y < y1 || p.y > y2) {
      all = false;
      break;
    }
  }
  return all ? points : points.filter((p) => p.x >= x1 && p.x <= x2 && p.y >= y1 && p.y <= y2);
}

type Handles = NonNullable<Node['handles']>;

const NO_HANDLES: Handles = [];
const sets = new Map<string, Handles>();

/** The handle of an object of this size, at the middle of its top, as the
 *  object's own element has it: the one React Flow ends every link on. Where
 *  a link's end is drawn is the layout's. One list per size, shared. */
export function sideHandles(width: number, height: number): Handles {
  const key = `${width}x${height}`;
  let set = sets.get(key);
  if (!set) {
    set = [
      { id: 't', type: 'source', position: Position.Top, x: width / 2, y: 0, width: 1, height: 1 },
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
