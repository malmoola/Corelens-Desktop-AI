/**
 * What a point near a device lands on, for drawing a new link and for moving
 * an end of one: a port, a point of the ring round a glyph, a connection
 * point of a drawn box, or, for a new link, any point of a box's outline.
 * And, at a device whose ring band is under the pointer, which of three
 * gestures a press there starts.
 *
 * Pure: the canvas hands in the devices, the zoom and each device's shape.
 */
import type { Anchor } from './floatingAnchor';
import { snapToConnection } from './floatingAnchor';
import { type LinkEnd, type Pt, type Shape, RING_GAP, anchorOnOutline, endAt, outlineAnchor, projectToOutline, ringSnap, sideAt } from './linkLayout';
import { nearestPort, portedOf } from './portPoints';
import type { DeviceNodeData } from '../types/domain';

/** A node as far as hitting it goes. */
export interface HitNode {
  id: string;
  type?: string;
  position: Pt;
  width?: number | null;
  height?: number | null;
  measured?: { width?: number; height?: number };
  selected?: boolean;
  data: unknown;
}

/** Where an end lands on a device. */
export interface EndTarget {
  nodeId: string;
  /** What is saved: a point of the box's edge, read as a bearing. */
  anchor: Anchor;
  /** The point of the outline the end is drawn at. */
  at: Pt;
  end: LinkEnd;
  /** The port landed on, when the device has ports and one was near. */
  port?: { k: number; name: string };
}

export interface EndTargetOptions {
  zoom: number;
  shapeOf: (n: HitNode) => Shape;
  /** The device the end already belongs to: it answers from further off,
   *  so an end can be slid round it without staying exactly on the line. */
  own?: string;
  /** How far, on screen, a ring is reached from: 10 px by default. */
  tolerance?: number;
  /** On screen: for a new link, whose ends may be put anywhere on an
   *  outline. A box then answers anywhere along its outline, from this far
   *  inside it to the tolerance outside, not only at its connection points;
   *  and a ring answers only along itself, so a drop on a device's middle is
   *  no target and leaves that end to the layout. */
  outlineBand?: number;
}

const kindOf = (n: HitNode) => (n.type === 'device' ? (n.data as { deviceType?: string } | undefined)?.deviceType : undefined);
/** A section is joined at its edge, never in its body. */
export const isSectionNode = (n: HitNode) => kindOf(n) === 'zone';
/** A line of text, a note and a section have no ring band. */
export function hasBand(n: HitNode): boolean {
  if (n.type !== 'device') return false;
  const kind = kindOf(n);
  return kind !== 'text' && kind !== 'zone';
}

const boxOf = (s: Shape) => ({ x: s.x, y: s.y, w: s.w, h: s.h });
const centreOf = (s: Shape): Pt => ({ x: s.x + s.w / 2, y: s.y + s.h / 2 });

/** How far a point is from a shape's outline: the ring round a glyph, the
 *  drawn outline of anything else. Positive outside, negative inside. */
export function outlineDistance(s: Shape, p: Pt): number {
  const c = centreOf(s);
  const q = projectToOutline(s, p);
  const dq = Math.hypot(q.x - c.x, q.y - c.y);
  const dp = Math.hypot(p.x - c.x, p.y - c.y);
  return dp - dq;
}

/** The point of a shape's outline a press at `p` means: its nearest port on
 *  a glyph with ports, otherwise the bearing through `p`, eased onto the
 *  eighths of a turn. */
export function outlinePointAt(n: HitNode, shape: Shape, p: Pt, zoom: number): EndTarget {
  const k = Math.max(0.1, zoom);
  if (shape.round) {
    const port = nearestPort(boxOf(shape), portedOf(n.data as DeviceNodeData), p, 14 / k);
    if (port) {
      const at = projectToOutline(shape, port.at);
      return { nodeId: n.id, anchor: port.anchor, at, end: endAt(shape, at, sideAt(shape, at)), port: { k: port.k, name: port.name } };
    }
  }
  const at = ringSnap(shape, p);
  return { nodeId: n.id, anchor: outlineAnchor(shape, at), at, end: endAt(shape, at, sideAt(shape, at)) };
}

/**
 * The end target under `p`, in this order: a port of a glyph near it; the
 * ring of a glyph, on the bearing through it (eased onto the eighths); a
 * connection point of a drawn box; and, with `outlineBand`, any point of a
 * box's outline. A section's body is never a target, only its edge. Nothing
 * is found further off than the tolerance, which is on screen (10 px by
 * default), so it is divided by the zoom.
 */
export function endTargetAt(nodes: readonly HitNode[], p: Pt, opts: EndTargetOptions): EndTarget | null {
  const k = Math.max(0.1, opts.zoom);
  const tolerance = (opts.tolerance ?? 10) / k;
  const reach = tolerance + RING_GAP;
  const near = (n: HitNode) => {
    const b = opts.shapeOf(n);
    return p.x >= b.x - reach && p.x <= b.x + b.w + reach && p.y >= b.y - reach && p.y <= b.y + b.h + reach;
  };
  // The topmost first: the page's later objects are drawn over its earlier ones.
  const candidates = [...nodes].reverse().filter((n) => n.id !== opts.own && near(n));
  const own = opts.own ? nodes.find((n) => n.id === opts.own) : undefined;
  const ordered = own ? [...candidates, own] : candidates;
  for (const n of ordered) {
    const shape = opts.shapeOf(n);
    if (!shape.round) continue;
    const port = nearestPort(boxOf(shape), portedOf(n.data as DeviceNodeData), p, tolerance * 1.4);
    if (port) {
      const at = projectToOutline(shape, port.at);
      return { nodeId: n.id, anchor: port.anchor, at, end: endAt(shape, at, sideAt(shape, at)), port: { k: port.k, name: port.name } };
    }
  }
  for (const n of ordered) {
    const shape = opts.shapeOf(n);
    if (shape.round) {
      const c = centreOf(shape);
      const r = Math.max(shape.w, shape.h) / 2 + RING_GAP;
      if (opts.outlineBand !== undefined) {
        // A new link: the ring only, not the middle of the device, where a
        // drop leaves the end to the layout.
        const d = outlineDistance(shape, p);
        if (d > tolerance || d < -opts.outlineBand / k) continue;
      } else {
        const far = n.id === opts.own ? r + 60 / k : r + tolerance;
        if (Math.hypot(p.x - c.x, p.y - c.y) > far) continue;
      }
      const at = ringSnap(shape, p);
      return { nodeId: n.id, anchor: outlineAnchor(shape, at), at, end: endAt(shape, at, sideAt(shape, at)) };
    }
    // A drawn shape's connection points sit on its outline. A section's
    // middle is its body, so not one of them; nor, for a new link, is any
    // box's middle, where a drop leaves the end to the layout.
    const placeOf = (a: Anchor) => anchorOnOutline(shape, shape, a);
    const a = snapToConnection(shape, p, tolerance, placeOf);
    if (a && !((isSectionNode(n) || opts.outlineBand !== undefined) && a.x === 0.5 && a.y === 0.5)) {
      const at = placeOf(a);
      return { nodeId: n.id, anchor: a, at, end: endAt(shape, at, sideAt(shape, at)) };
    }
    const d = outlineDistance(shape, p);
    if (opts.outlineBand !== undefined && d <= tolerance && d >= -opts.outlineBand / k) {
      const at = ringSnap(shape, p);
      return { nodeId: n.id, anchor: outlineAnchor(shape, at), at, end: endAt(shape, at, sideAt(shape, at)) };
    }
  }
  return null;
}

/** The topmost object whose body holds `p`, sections and objects not drawn
 *  aside: where a new link let go on a device's middle lands, its end left
 *  for the layout to place. */
export function bodyAt(nodes: readonly HitNode[], p: Pt, shapeOf: (n: HitNode) => Shape): HitNode | undefined {
  return [...nodes].reverse().find((n) => {
    if (isSectionNode(n)) return false;
    const b = shapeOf(n);
    return p.x >= b.x && p.x <= b.x + b.w && p.y >= b.y && p.y <= b.y + b.h;
  });
}

/** The ring band, on screen: how far it reaches inside the outline and
 *  outside it. More of it lies inside, so it keeps off the name under a
 *  glyph and off the next device. */
export const BAND_INNER = 8;
export const BAND_OUTER = 4;

/** How far past the band's outer edge, on screen, the pointer still counts
 *  as on the device: the band stays up while the pointer is at its edge. */
const HOVER_SLACK = 3;

/** The device whose ring band, or body, is under `p`: the topmost one. */
export function bandDeviceAt(nodes: readonly HitNode[], p: Pt, zoom: number, shapeOf: (n: HitNode) => Shape): HitNode | undefined {
  const outer = (BAND_OUTER + HOVER_SLACK) / Math.max(0.1, zoom);
  for (let i = nodes.length - 1; i >= 0; i--) {
    const n = nodes[i]!;
    if (!hasBand(n)) continue;
    const s = shapeOf(n);
    const pad = (s.round ? RING_GAP : 0) + outer;
    if (p.x < s.x - pad || p.x > s.x + s.w + pad || p.y < s.y - pad || p.y > s.y + s.h + pad) continue;
    if (outlineDistance(s, p) <= outer) return n;
  }
  return undefined;
}

/** Whether `p` is on the band itself, not inside it. */
export function onBand(s: Shape, p: Pt, zoom: number): boolean {
  const k = Math.max(0.1, zoom);
  const d = outlineDistance(s, p);
  return d >= -BAND_INNER / k && d <= BAND_OUTER / k;
}

/** One end of a link as drawn, at a device. */
export interface PublishedEnd {
  edgeId: string;
  which: 'source' | 'target';
  x: number;
  y: number;
}

/** The grip reach: an end within this many screen pixels is taken hold of. */
export const GRIP_REACH = 8;

/** The published end nearest `p`, within `GRIP_REACH` on screen. */
export function linkEndAt(ends: readonly PublishedEnd[], p: Pt, zoom: number): PublishedEnd | null {
  const reach = GRIP_REACH / Math.max(0.1, zoom);
  let best: PublishedEnd | null = null;
  let bestD = Infinity;
  for (const e of ends) {
    const d = Math.hypot(e.x - p.x, e.y - p.y);
    if (d <= reach && d < bestD) {
      best = e;
      bestD = d;
    }
  }
  return best;
}

/** Whether `p` is on a selected device's resize corner or edge, as the
 *  resizer draws them: corners a few pixels across, edges a hair wide. */
export function onResizer(box: { x: number; y: number; w: number; h: number }, p: Pt, zoom: number): boolean {
  const k = Math.max(0.1, zoom);
  const corner = 6 / k;
  const edge = 2 / k;
  for (const cx of [box.x, box.x + box.w]) {
    for (const cy of [box.y, box.y + box.h]) {
      if (Math.abs(p.x - cx) <= corner && Math.abs(p.y - cy) <= corner) return true;
    }
  }
  const inX = p.x >= box.x && p.x <= box.x + box.w;
  const inY = p.y >= box.y && p.y <= box.y + box.h;
  if (inY && (Math.abs(p.x - box.x) <= edge || Math.abs(p.x - box.x - box.w) <= edge)) return true;
  if (inX && (Math.abs(p.y - box.y) <= edge || Math.abs(p.y - box.y - box.h) <= edge)) return true;
  return false;
}

/** What a press on a device's band does, highest first: a selected
 *  device's resize corner or edge resizes it; an end within reach is taken
 *  hold of; anywhere else on the band starts a new link. Alt starts a new
 *  link over the ends as well, so a crowded device still has room. */
export type BandGesture = 'resize' | 'end' | 'link';
export function bandGesture(opts: { resizer: boolean; end: boolean; alt: boolean }): BandGesture {
  if (opts.resizer) return 'resize';
  if (opts.alt) return 'link';
  return opts.end ? 'end' : 'link';
}
