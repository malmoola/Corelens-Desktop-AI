/**
 * The view a page opens at: all of it in sight and nothing of it under the
 * furniture.
 *
 * React Flow's own fit goes by the devices' boxes, which are their symbols.
 * The name, the links' count and the address stand under a symbol and are
 * no part of its box, so the lowest row's lines were cut off by the page
 * tabs; and the overview in the corner lay over whichever device was there,
 * and took every press meant for it. Here a device is its symbol with what
 * is written under it, and where one would be under the overview the page
 * is fitted beside the overview, or above it, whichever shows it larger.
 */
import type { TopoEdge, TopoNode } from '../state/store';
import { fitFor, type View } from './farView';
import type { Padding } from './fitRoom';
import { footprintBox, footprintOfNode } from './layoutFootprint';

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Each object of a page with what is written under it. */
export function drawnBoxes(nodes: readonly TopoNode[], edges: readonly TopoEdge[], nodeStyle: 'glyph' | 'card' = 'glyph'): Box[] {
  const links = new Map<string, number>();
  for (const e of edges) for (const id of [e.source, e.target]) links.set(id, (links.get(id) ?? 0) + 1);
  return nodes.map((n) => footprintBox(
    n.position,
    footprintOfNode({ width: n.width ?? n.measured?.width, height: n.height ?? n.measured?.height, data: n.data }, links.get(n.id) ?? 0, nodeStyle),
  ));
}

function around(boxes: readonly Box[]): { x: number; y: number; width: number; height: number } {
  let x1 = Infinity;
  let y1 = Infinity;
  let x2 = -Infinity;
  let y2 = -Infinity;
  for (const b of boxes) {
    x1 = Math.min(x1, b.x);
    y1 = Math.min(y1, b.y);
    x2 = Math.max(x2, b.x + b.w);
    y2 = Math.max(y2, b.y + b.h);
  }
  return { x: x1, y: y1, width: x2 - x1, height: y2 - y1 };
}

const PADDING = 0.1;
const MAX_ZOOM = 2;

/**
 * The view, or null for a page with nothing on it. `pane` is the canvas
 * down to the page tabs; `overview` its box in the bottom right corner with
 * the gap round it, null while it is off. `padding`: what is left round the
 * drawing, more at the foot where the title block stands.
 */
export function openingView(
  boxes: readonly Box[],
  pane: { width: number; height: number },
  overview: { width: number; height: number } | null,
  minZoom = 0.01,
  padding: Padding = PADDING,
): View | null {
  if (boxes.length === 0 || pane.width <= 0 || pane.height <= 0) return null;
  const all = around(boxes);
  const fit = (width: number, height: number) => fitFor(all, width, height, padding, MAX_ZOOM, minZoom);
  const whole = fit(pane.width, pane.height);
  if (!overview) return whole;
  const left = pane.width - overview.width;
  const top = pane.height - overview.height;
  const under = boxes.some((b) => (b.x + b.w) * whole.zoom + whole.x > left && (b.y + b.h) * whole.zoom + whole.y > top);
  if (!under) return whole;
  // An overview that is most of the pane leaves no room worth fitting to.
  const room = [left >= pane.width / 2 ? fit(left, pane.height) : null, top >= pane.height / 2 ? fit(pane.width, top) : null]
    .filter((v): v is View => v !== null)
    .sort((a, b) => b.zoom - a.zoom);
  return room[0] ?? whole;
}
