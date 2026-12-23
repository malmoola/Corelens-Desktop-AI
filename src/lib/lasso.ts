/**
 * Lasso selection: a freehand outline selects what it encloses.
 *
 * "Encloses" goes by an object's middle, the rule a section already uses for
 * what stands inside it: drawn round most of a box, the box is in.
 */
import type { TopoNode } from '../state/store';
import { measurePath } from './pathMeasure';

export interface Point {
  x: number;
  y: number;
}

/** Even-odd ray casting; a point on an edge may land either side. */
export function insidePolygon(p: Point, polygon: readonly Point[]): boolean {
  let inside = false;
  for (let i = 0, j = polygon.length - 1; i < polygon.length; j = i++) {
    const a = polygon[i]!;
    const b = polygon[j]!;
    if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) inside = !inside;
  }
  return inside;
}

/** The ids of the objects whose middles the outline encloses. An outline of
 *  fewer than three points encloses nothing. */
export function lassoed(nodes: readonly TopoNode[], outline: readonly Point[]): string[] {
  if (outline.length < 3) return [];
  return nodes
    .filter((n) => {
      const w = n.width ?? n.measured?.width ?? 76;
      const h = n.height ?? n.measured?.height ?? 76;
      return insidePolygon({ x: n.position.x + w / 2, y: n.position.y + h / 2 }, outline);
    })
    .map((n) => n.id);
}

/** Drops points closer than `step` to the last kept one, so a slow drag does
 *  not build an outline of thousands of points. */
export function addPoint(outline: Point[], p: Point, step = 4): Point[] {
  const last = outline[outline.length - 1];
  if (last && Math.hypot(p.x - last.x, p.y - last.y) < step) return outline;
  return [...outline, p];
}

/** A link as a box or a lasso sees it: the points along its line, in the
 *  page's own coordinates. */
export interface LinkLine {
  id: string;
  points: readonly Point[];
  /** The box the points lie in, when it is known: a line whose box an area
   *  does not touch is not looked at point by point. */
  bounds?: { minX: number; minY: number; maxX: number; maxY: number };
}

/**
 * Each link's line from the path it is drawn along, by id: the corners of
 * its straight runs and a curve cut into short pieces, worked out with
 * arithmetic (lib/pathMeasure.ts). Asking the engine for a point every few
 * units along every link held the window for seconds at the first move of
 * a selection box.
 */
export function linkLinesOf(paths: Iterable<readonly [string, string]>): LinkLine[] {
  const lines: LinkLine[] = [];
  for (const [id, d] of paths) {
    const m = measurePath(d);
    const count = m.pts.length / 2;
    if (count < 2) continue;
    const points: Point[] = new Array(count);
    for (let i = 0; i < count; i++) points[i] = { x: m.pts[i * 2]!, y: m.pts[i * 2 + 1]! };
    lines.push({ id, points, bounds: { minX: m.minX, minY: m.minY, maxX: m.maxX, maxY: m.maxY } });
  }
  return lines;
}

/** Whether the straight run from a to b touches the box, its edge included. */
function runTouchesBox(a: Point, b: Point, l: number, t: number, r: number, bottom: number): boolean {
  // Liang-Barsky: the part of the run inside each pair of sides in turn.
  let from = 0;
  let to = 1;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const clip = (p: number, q: number): boolean => {
    if (p === 0) return q >= 0;
    const at = q / p;
    if (p < 0) {
      if (at > to) return false;
      if (at > from) from = at;
    } else {
      if (at < from) return false;
      if (at < to) to = at;
    }
    return true;
  };
  return clip(-dx, a.x - l) && clip(dx, r - a.x) && clip(-dy, a.y - t) && clip(dy, bottom - a.y);
}

/**
 * The links whose line passes through a box, in the order given: exactly,
 * run by run, so a box of any size between two points of a line catches
 * it. What a selection box is tested with on every move of the pointer.
 */
export function linksAcrossBox(lines: readonly LinkLine[], box: { x: number; y: number; width: number; height: number }): string[] {
  const l = box.x;
  const t = box.y;
  const r = box.x + box.width;
  const bottom = box.y + box.height;
  const caught: string[] = [];
  for (const line of lines) {
    const bb = line.bounds;
    if (bb && (bb.maxX < l || bb.minX > r || bb.maxY < t || bb.minY > bottom)) continue;
    const pts = line.points;
    let hit = pts.length === 1 && insideBox(box)(pts[0]!);
    for (let i = 1; !hit && i < pts.length; i++) hit = runTouchesBox(pts[i - 1]!, pts[i]!, l, t, r, bottom);
    if (hit) caught.push(line.id);
  }
  return caught;
}

/** Whether a point is in a box. */
export const insideBox = (box: { x: number; y: number; width: number; height: number }) => (p: Point) =>
  p.x >= box.x && p.x <= box.x + box.width && p.y >= box.y && p.y <= box.y + box.height;

/**
 * The links whose line passes through an area, in the order given.
 *
 * A link has no middle to go by the way a device has: it is caught where
 * any part of its line is inside, which is what drawing a box across a
 * bundle of links means. The line is walked between its points as well, a
 * few units at a time, so a small box between two of them still catches it.
 */
export function linksThrough(lines: readonly LinkLine[], inside: (p: Point) => boolean, step = 4): string[] {
  const caught: string[] = [];
  for (const line of lines) {
    let hit = line.points.some(inside);
    for (let i = 1; !hit && i < line.points.length; i++) {
      const a = line.points[i - 1]!;
      const b = line.points[i]!;
      const pieces = Math.min(400, Math.ceil(Math.hypot(b.x - a.x, b.y - a.y) / step));
      for (let k = 1; !hit && k < pieces; k++) hit = inside({ x: a.x + ((b.x - a.x) * k) / pieces, y: a.y + ((b.y - a.y) * k) / pieces });
    }
    if (hit) caught.push(line.id);
  }
  return caught;
}
