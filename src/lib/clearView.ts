/**
 * A view of the page that leaves what lies over the canvas a place of its
 * own: every object in sight, none of them under the furniture.
 *
 * The guided tour's card stands in the corner of the canvas and names the
 * devices to press. Laid over a page fitted to the whole pane it covered
 * the very devices its first steps ask for.
 */
import type { TopoEdge, TopoNode } from '../state/store';
import { AUTO_FOLD_ZOOM } from './clusters';
import type { View } from './farView';
import { footprintBox, footprintOfNode } from './layoutFootprint';

/** A box, on the page or on the canvas. */
export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Each object with the name and address written under it, on the page. */
export function boxesWithNames(nodes: readonly TopoNode[], edges: readonly TopoEdge[], nodeStyle: 'glyph' | 'card' = 'glyph'): Box[] {
  const links = new Map<string, number>();
  for (const e of edges) for (const id of [e.source, e.target]) links.set(id, (links.get(id) ?? 0) + 1);
  return nodes.map((n) => footprintBox(
    n.position,
    footprintOfNode({ width: n.width ?? n.measured?.width, height: n.height ?? n.measured?.height, data: n.data }, links.get(n.id) ?? 0, nodeStyle),
  ));
}

/** Room kept between the objects and the edge of the pane or the furniture. */
const GAP = 12;
/** Each try is this much smaller than the one before. */
const STEP = 0.96;
/** Smaller than this share of the view it has now, the page is left as it is. */
const LEAST = 0.4;
/** How many places across, and down, a page smaller than the pane is tried at. */
const PLACES = 8;

/**
 * The largest such view, no larger than `now`: of those of one size, the
 * one that puts the page nearest the middle of the pane. Null where `now`
 * has nothing under the furniture already, and where there is none worth
 * the size it would leave: under it devices are folded into chips, which
 * hides more of them than the furniture did.
 */
export function clearView(boxes: readonly Box[], pane: { width: number; height: number }, furniture: readonly Box[], now: View): View | null {
  if (boxes.length === 0 || pane.width <= 0 || pane.height <= 0) return null;
  const clear = (v: View): boolean => boxes.every((b) => {
    const x = b.x * v.zoom + v.x;
    const y = b.y * v.zoom + v.y;
    const w = b.w * v.zoom;
    const h = b.h * v.zoom;
    return furniture.every((f) => x + w + GAP <= f.x || x - GAP >= f.x + f.w || y + h + GAP <= f.y || y - GAP >= f.y + f.h);
  });
  if (clear(now)) return null;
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
  const middleOut = Array.from({ length: PLACES + 1 }, (_, i) => i / PLACES).sort((a, b) => Math.abs(a - 0.5) - Math.abs(b - 0.5));
  const least = Math.max(now.zoom * LEAST, now.zoom >= AUTO_FOLD_ZOOM ? AUTO_FOLD_ZOOM : 0);
  for (let zoom = now.zoom; zoom >= least; zoom *= STEP) {
    const spareX = pane.width - 2 * GAP - (x2 - x1) * zoom;
    const spareY = pane.height - 2 * GAP - (y2 - y1) * zoom;
    if (spareX < 0 || spareY < 0) continue;
    const places = middleOut
      .flatMap((across) => middleOut.map((down) => ({ across, down, off: Math.hypot((across - 0.5) * spareX, (down - 0.5) * spareY) })))
      .sort((a, b) => a.off - b.off);
    for (const p of places) {
      const v = { x: GAP + p.across * spareX - x1 * zoom, y: GAP + p.down * spareY - y1 * zoom, zoom };
      if (clear(v)) return v;
    }
  }
  return null;
}
