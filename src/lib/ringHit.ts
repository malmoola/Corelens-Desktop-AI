/**
 * What a point near a device lands on, for drawing a new link and for moving
 * an end of one: a port, a point of the ring round a glyph, a connection
 * point of a drawn box, or, for a new link, any point of a box's outline.
 * Whether a new link's far end stays where it was let go. And, at a device
 * whose ring band is under the pointer, which of three gestures a press
 * there starts.
 *
 * Pure: the canvas hands in the devices, the zoom and each device's shape.
 */
import type { Anchor } from './floatingAnchor';
import { snapToConnection } from './floatingAnchor';
import { type LinkEnd, type Pt, type Shape, RING_GAP, anchorOnOutline, endAt, facingSide, outlineAnchor, projectToOutline, ringSnap, sideAt } from './linkLayout';
import { nearestPort, portedOf, sideToward } from './portPoints';
import type { Side } from './routeLinks';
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
  /** For a new link, whose far end may be put anywhere on an outline. A box
   *  then answers anywhere along its outline, from the band's depth inside it
   *  to the tolerance outside, not only at its connection points; and no port
   *  answers, since none is shown while a link is drawn. */
  drawing?: boolean;
  /** The one side of a device its ports answer on; every side when there is
   *  none. For an end taken to another device: on a flat drawing the ports
   *  along the far edge are within reach from the middle of it, and an end
   *  aimed at the device was put on one of them, round the back. */
  portSide?: (n: HitNode) => Side | null;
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

/** Whether a point is in the middle of a shape: nearer its centre than
 *  half way out to its outline. */
export function inMiddle(s: Shape, p: Pt): boolean {
  const c = centreOf(s);
  const q = projectToOutline(s, p);
  return Math.hypot(p.x - c.x, p.y - c.y) < Math.hypot(q.x - c.x, q.y - c.y) / 2;
}

/** The point of a shape's outline a press at `p` means: the bearing through
 *  `p`, eased onto the eighths of a turn. Never a port: none is shown where
 *  a link is drawn from, so a press cannot be read as choosing one. */
export function outlinePointAt(n: HitNode, shape: Shape, p: Pt): EndTarget {
  const at = ringSnap(shape, p);
  return { nodeId: n.id, anchor: outlineAnchor(shape, at), at, end: endAt(shape, at, sideAt(shape, at)) };
}

/** How far outside its own device, on screen, an end being moved is still
 *  on it, and slides round it. */
export const OWN_REACH = 60;

/** The ring band, on screen: how far it reaches inside the outline and
 *  outside it. More of it lies inside, so it keeps off the name under a
 *  glyph and off the next device. */
export const BAND_INNER = 8;
export const BAND_OUTER = 4;

/** The band at one shape, on the page: `BAND_INNER` and `BAND_OUTER` at this
 *  zoom, and never more than a share of the shape, so that a device drawn
 *  very small still has a middle to be moved by. */
export function bandReach(s: Shape, zoom: number): { inner: number; outer: number } {
  const k = Math.max(0.01, zoom);
  const half = Math.min(s.w, s.h) / 2 + (s.round ? RING_GAP : 0);
  return { inner: Math.min(BAND_INNER / k, half * 0.3), outer: Math.min(BAND_OUTER / k, half * 0.15) };
}

/** The side of a device its ports are offered on to a link's end: the one
 *  the pointer is on, on the device the end is already at; on any other,
 *  the one facing the link's other end, where a link that names one of its
 *  ports meets it. */
export function portSideFor(n: HitNode, shape: Shape, own: boolean, pointer: Pt, other: Shape | undefined): Side {
  return sideToward(boxOf(shape), portedOf(n.data as DeviceNodeData), own || !other ? pointer : centreOf(other));
}

/**
 * The end target under `p`. On a device drawn as a glyph: one of its ports,
 * for an end being moved, when the pointer is at the port; and its ring, on
 * the bearing through the pointer (eased onto the eighths), along the ring's
 * band and no deeper. On a drawn box: one of its connection points; and,
 * with `drawing`, any point of its outline.
 *
 * The middle of a device is no target: an end let go there goes to the
 * device and is left to the layout (`bodyAt`), which is what anyone aiming
 * at a device means. A bearing read from a pointer near the middle is
 * chance, and put the end on whichever side that happened to be. The end's
 * own device answers from further off, from well outside and from inside
 * down to its middle (`inMiddle`), so an end can be slid round without
 * staying on the line; its middle is no target either.
 *
 * A section's body is never a target, only its edge. The device the pointer
 * is in answers before a neighbour whose ring is merely within reach.
 * Nothing is found further off than the tolerance, which is on screen
 * (10 px by default), so it is divided by the zoom.
 */
export function endTargetAt(nodes: readonly HitNode[], p: Pt, opts: EndTargetOptions): EndTarget | null {
  const k = Math.max(0.1, opts.zoom);
  const tolerance = (opts.tolerance ?? 10) / k;
  const reach = tolerance + RING_GAP;
  const drawing = opts.drawing ?? false;
  const near = (n: HitNode) => {
    const b = opts.shapeOf(n);
    return p.x >= b.x - reach && p.x <= b.x + b.w + reach && p.y >= b.y - reach && p.y <= b.y + b.h + reach;
  };
  // The topmost first: the page's later objects are drawn over its earlier ones.
  const candidates = [...nodes].reverse().filter((n) => n.id !== opts.own && near(n));
  const own = opts.own ? nodes.find((n) => n.id === opts.own) : undefined;
  const ordered = own ? [...candidates, own] : candidates;
  const on = (n: HitNode): EndTarget | null => {
    const shape = opts.shapeOf(n);
    const band = bandReach(shape, k).inner;
    if (shape.round) {
      const c = centreOf(shape);
      if (!drawing) {
        // A port is taken by pointing at it: where its tick is nearer than
        // the middle of the device. On a flat drawing, or zoomed out, the
        // middle is within reach of a tick too, and is not a port.
        const port = nearestPort(boxOf(shape), portedOf(n.data as DeviceNodeData), p, tolerance * 1.4);
        const side = port && opts.portSide?.(n);
        if (port && (!side || port.side === side) && Math.hypot(port.at.x - p.x, port.at.y - p.y) < Math.hypot(c.x - p.x, c.y - p.y)) {
          const at = projectToOutline(shape, port.at);
          return { nodeId: n.id, anchor: port.anchor, at, end: endAt(shape, at, sideAt(shape, at)), port: { k: port.k, name: port.name } };
        }
      }
      const d = outlineDistance(shape, p);
      if (n.id === opts.own ? d > OWN_REACH / k || inMiddle(shape, p) : d > tolerance || d < -band) return null;
      const at = ringSnap(shape, p);
      return { nodeId: n.id, anchor: outlineAnchor(shape, at), at, end: endAt(shape, at, sideAt(shape, at)) };
    }
    // A drawn shape's connection points sit on its outline. A section's
    // middle is its body, so not one of them; nor, for a new link, is any
    // box's middle, where a drop leaves the end to the layout.
    const placeOf = (a: Anchor) => anchorOnOutline(shape, shape, a);
    const a = snapToConnection(shape, p, tolerance, placeOf);
    if (a && !((isSectionNode(n) || drawing) && a.x === 0.5 && a.y === 0.5)) {
      const at = placeOf(a);
      return { nodeId: n.id, anchor: a, at, end: endAt(shape, at, sideAt(shape, at)) };
    }
    const d = outlineDistance(shape, p);
    if (drawing && d <= tolerance && d >= -band) {
      const at = ringSnap(shape, p);
      return { nodeId: n.id, anchor: outlineAnchor(shape, at), at, end: endAt(shape, at, sideAt(shape, at)) };
    }
    return null;
  };
  const holder = ordered.find((n) => !isSectionNode(n) && outlineDistance(opts.shapeOf(n), p) <= 0);
  for (const n of holder ? [holder] : ordered) {
    const hit = on(n);
    if (hit) return hit;
  }
  return null;
}

/** The topmost object whose body holds `p`, sections aside: where an end
 *  let go on a device's middle lands, left for the layout to place. A
 *  glyph's body is its box and all that its ring goes round, so no point
 *  between the two is on the device and yet on nothing. */
export function bodyAt(nodes: readonly HitNode[], p: Pt, shapeOf: (n: HitNode) => Shape): HitNode | undefined {
  return [...nodes].reverse().find((n) => {
    if (isSectionNode(n)) return false;
    const b = shapeOf(n);
    if (p.x >= b.x && p.x <= b.x + b.w && p.y >= b.y && p.y <= b.y + b.h) return true;
    return b.round && outlineDistance(b, p) <= 0;
  });
}

const OPPOSITE: Record<Side, Side> = { t: 'b', b: 't', l: 'r', r: 'l' };
const TOWARD: Record<Side, Pt> = { t: { x: 0, y: -1 }, b: { x: 0, y: 1 }, l: { x: -1, y: 0 }, r: { x: 1, y: 0 } };

/** The side each end of a link takes when it is left to the layout: the
 *  source's side facing the target, and the target's opposite it. */
export function facingSides(source: Shape, target: Shape): { source: Side; target: Side } {
  const side = facingSide(source, target);
  return { source: side, target: OPPOSITE[side] };
}

/** The middle of one side of a shape's outline, as a link end: where an end
 *  left to the layout is drawn when it has that side to itself. */
export function sideMiddle(s: Shape, side: Side): LinkEnd {
  const c = centreOf(s);
  const d = TOWARD[side];
  return endAt(s, projectToOutline(s, { x: c.x + d.x * s.w, y: c.y + d.y * s.h }), side);
}

/** One end of a link being drawn: the point saved for it, when it stays
 *  where it was put, and where it will be drawn. */
export interface DrawnEnd {
  anchor?: Anchor;
  at: Pt;
}

/**
 * The two ends of a new link pressed out of `from` at `press` and let go on
 * `to`, at `drop` when that was on its outline.
 *
 * The end it was pressed out of is left to the layout, which gives it the
 * middle of the side facing the other device, and goes on doing so when
 * either is moved: a link has to be pressed out of some point of the ring,
 * and nobody chose that point for the end to stay at. Kept there, it stayed
 * at the bottom of a server an arrangement had put below its switch, and the
 * line went out by the bottom and round. The far end was dragged to where it
 * is, so it stays at the point it was let go at when that is on the side
 * facing the other device; anywhere else it is left to the layout too. A
 * link held to the far side of a device has to cross the device, and its
 * name, to reach the other end.
 *
 * Two shapes that overlap, a device and the section it stands in, have no
 * far side: there both ends stay where they were put.
 */
export function drawnLinkEnds(from: Shape, press: EndTarget, to: Shape, drop: EndTarget | null): { source: DrawnEnd; target: DrawnEnd } {
  const apart = from.x + from.w <= to.x || to.x + to.w <= from.x || from.y + from.h <= to.y || to.y + to.h <= from.y;
  const facing = facingSides(from, to);
  const placed = (hit: EndTarget): DrawnEnd => ({ anchor: hit.anchor, at: hit.at });
  return {
    source: !apart ? placed(press) : { at: sideMiddle(from, facing.source) },
    target: drop && (!apart || drop.end.side === facing.target) ? placed(drop) : { at: sideMiddle(to, facing.target) },
  };
}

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
