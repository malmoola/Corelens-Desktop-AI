/**
 * Where every link on a page meets its devices, and the lane it runs in.
 *
 * A link used to work its own geometry out, alone: each end aimed at the far
 * device and met whatever outline was in the way, and each orthogonal link
 * turned at the same halfway line as every other. Looked at one link at a
 * time that is defensible. Looked at as a page it is why links ended inside a
 * device's drawing, why six links left one device from one point, and why
 * their long runs lay on top of one another.
 *
 * So the page is laid out in one pass, and every link reads its own answer:
 *
 *   - **Ends are on the ring.** A device drawn as a glyph is met on the ring
 *     round it — the circle that marks it selected, and where its connection
 *     points sit — at any angle. A box (a card, a note, a drawn shape) is met
 *     on its edge. An end placed by hand is a bearing from the centre of its
 *     device, met on whatever outline the device has now — so an anchor saved
 *     on a ring, on a box or before the ring existed lands on the outline, on
 *     the same bearing, in every view and in every export.
 *   - **A port's name wins.** An end whose port label names a port the
 *     device has is drawn at that port, whatever coordinate was saved beside
 *     it; the coordinate only says which side of the drawing the port is on.
 *   - **Ends placed by hand on top of one another are spread.** Two
 *     hand-placed ends at one device that fall within a slot's width of each
 *     other are set a slot apart along the outline, in bearing order.
 *   - **Ends that share a side share it out.** The links leaving one side of
 *     a device are spread along it in the order of where they are going, so
 *     no two start at the same point and none cross on the way out.
 *   - **Runs that share a channel take a track each.** Orthogonal links whose
 *     middle runs would lie along the same line between two tiers are given
 *     parallel tracks, ordered so a link does not cross a neighbour it has no
 *     need to cross.
 *   - **A link along a row goes over what stands in it.** Two devices level
 *     with each other are met at their sides, and with a third between them
 *     (the other one of a pair, most often) the link ran behind it and read
 *     as two cables to it. It leaves by the top of both instead and runs
 *     clear over whatever is between, or under it and its name where
 *     something is in the way above, whatever style it is drawn in. What is
 *     in the way is what the line it would be drawn along runs through.
 *   - **Every corner is a right angle.** A routed link is a list of corner
 *     points, horizontal and vertical runs only; a route bent by hand keeps
 *     its end runs square when its devices move.
 *
 * Pure geometry: no React, no store. The canvas and the export both call it,
 * so a link is in the same place in both.
 */
import { type Rect, routeAround, simplify } from './avoidRoute';
import { bezierPoints, curveBetween } from './bezierPath';
import { type Anchor, type Box, anchorPoint, bearingAnchor } from './floatingAnchor';
import { segmentHits } from './layoutPieces';
import { anchorSide, portAnchor, portCountOf, portFromLabel, portedOf, sideToward } from './portPoints';
import { nameBlockHeight } from './portLabels';
import type { Side } from './routeLinks';
import { sameLinks } from './sameLinks';
import { type DeviceNodeData, type LinkData, SHAPE_DEVICE_TYPES } from '../types/domain';

export interface Pt {
  x: number;
  y: number;
}

/** The outline a drawn shape has, as the canvas draws it: a box, the ellipse
 *  a circle is, a box rotated a quarter of a right angle (the diamond), a box
 *  with rounded corners, and the cloud. */
export type Outline = 'box' | 'ellipse' | 'diamond' | 'rounded' | 'cloud';

/** A device's outline as links meet it: the ring round a glyph when `round`,
 *  otherwise its `outline` (a box when not given). */
export interface Shape extends Box {
  round: boolean;
  outline?: Outline;
}

/** One end of a link: the point on its device's outline, and the side of the
 *  device it is on — which is the way an orthogonal link leaves. */
export interface LinkEnd extends Pt {
  side: Side;
  /** The outline's outward normal at the end, where it is not the side's own
   *  direction — round a ring, on a circle's or a diamond's slope. A curve
   *  leaves along it. */
  n?: Pt;
}

/** The corner radius of a drawn rounded box, as the stylesheet and the
 *  export draw it. */
export const ROUNDED_RADIUS = 16;

/** The cloud, drawn in a 200 × 100 box and stretched to the node's — by the
 *  node and by the export, from this one path. */
export const CLOUD_PATH =
  'M46,88 C22,88 8,74 10,58 C12,44 26,36 38,39 C43,17 63,6 84,11 ' +
  'C99,15 109,26 112,39 C126,29 148,32 157,47 C176,46 192,58 189,73 ' +
  'C187,84 174,88 160,88 Z';

/** The outline a device type is drawn with. */
export function outlineOf(deviceType: string | undefined): Outline {
  if (deviceType === 'circle') return 'ellipse';
  if (deviceType === 'diamond') return 'diamond';
  if (deviceType === 'rounded') return 'rounded';
  if (deviceType === 'cloud') return 'cloud';
  return 'box';
}

export interface LinkLayout {
  s: LinkEnd;
  t: LinkEnd;
  /** The corner points of an orthogonal link, ends included; null for a
   *  straight or curved link, which needs only its ends, unless it goes over
   *  or under what stands between them (`past`). */
  points: Pt[] | null;
  /** It leaves both of its devices by the same side, to run clear of what
   *  stands in the row between them. */
  past?: true;
  /** The bottom of each end's device, where its name hangs — so a link's
   *  labels can keep clear of it without the link watching the device. */
  sBottom: number;
  tBottom: number;
  /** The other links that are this same cable, written into the page again
   *  (`sameLinks`): they are drawn as this one line and have no place of
   *  their own. */
  same?: readonly string[];
  /** On a link drawn as another of the same cable: that link. Its ends and
   *  corners are that link's, turned round where it is written the other
   *  way. */
  under?: string;
}

/** How far outside a glyph's box its ring is drawn. The stylesheet's
 *  `.cv-glyph-art::after { inset: -6px }` is the same number. */
export const RING_GAP = 6;
/** The spacing between link ends sharing one side of a device. */
export const SLOT_GAP = 12;
/** The spacing between parallel runs sharing a channel. */
export const TRACK_GAP = 10;
/** How far a routed link runs straight out of a device before it may turn. */
export const STUB = 18;

/** How far over the ring of the highest thing between two devices of a row a
 *  link from the one to the other runs, and how far under the lowest name;
 *  and the least two such devices are apart for a third to stand between
 *  them. */
const PAST_OVER = 18;
const PAST_UNDER = 14;
const PAST_LEAST = 40;
/** How near its symbol a line comes to run into a device. */
const PAST_NEAR = 2;
/** How far along a straight or a curved one is up to that height, at most,
 *  and how many lines one over another such links are given. */
const PAST_RAMP = 60;
const PAST_LANES = 5;
/** How far from a row a device is that a link along it takes no notice of. */
const ROW_REACH = 200;

const DIR: Record<Side, Pt> = { l: { x: -1, y: 0 }, r: { x: 1, y: 0 }, t: { x: 0, y: -1 }, b: { x: 0, y: 1 } };
const OPPOSITE: Record<Side, Side> = { t: 'b', b: 't', l: 'r', r: 'l' };
/** The angle of each side's middle, in the screen's y-down coordinates. */
const SIDE_ANGLE: Record<Side, number> = { r: 0, b: Math.PI / 2, l: Math.PI, t: -Math.PI / 2 };

const round2 = (n: number) => Math.round(n * 100) / 100;
const centre = (s: Box): Pt => ({ x: s.x + s.w / 2, y: s.y + s.h / 2 });
const radii = (s: Shape) => ({ rx: s.w / 2 + RING_GAP, ry: s.h / 2 + RING_GAP });

/** The cloud's outline in its own 200 × 100 box, as a closed polygon: each
 *  curve of the path cut into straight pieces fine enough to meet within a
 *  hundredth of a pixel at any size a cloud is drawn. */
const CLOUD_POLYGON: readonly Pt[] = (() => {
  const nums = (CLOUD_PATH.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
  const pts: Pt[] = [{ x: nums[0]!, y: nums[1]! }];
  for (let i = 2; i + 5 < nums.length; i += 6) {
    const a = pts[pts.length - 1]!;
    const [b, c, d] = [{ x: nums[i]!, y: nums[i + 1]! }, { x: nums[i + 2]!, y: nums[i + 3]! }, { x: nums[i + 4]!, y: nums[i + 5]! }];
    for (let k = 1; k <= 48; k++) {
      const t = k / 48;
      const u = 1 - t;
      pts.push({
        x: u * u * u * a.x + 3 * u * u * t * b.x + 3 * u * t * t * c.x + t * t * t * d.x,
        y: u * u * u * a.y + 3 * u * u * t * b.y + 3 * u * t * t * c.y + t * t * t * d.y,
      });
    }
  }
  return pts;
})();

/** The cloud's outline drawn in a box, `inset` inside it all the way round,
 *  on the page: a stroke on it is as wide as it says, where one on the path
 *  stretched to the box is stretched with it. */
export function cloudOutline(s: Box, inset = 0): Pt[] {
  const pts = CLOUD_POLYGON.map((p) => ({ x: s.x + (p.x * s.w) / 200, y: s.y + (p.y * s.h) / 100 }));
  if (inset === 0) return pts;
  return pts.map((p, i) => {
    const a = pts[(i + pts.length - 1) % pts.length]!;
    const b = pts[(i + 1) % pts.length]!;
    // The outline runs clockwise on the screen: inside is to the right.
    const l = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    return { x: p.x - ((b.y - a.y) / l) * inset, y: p.y + ((b.x - a.x) / l) * inset };
  });
}

const isCurved = (s: Shape) => s.round || (s.outline ?? 'box') !== 'box';

interface Hit extends Pt {
  /** The outward normal there, of unit length. */
  nx: number;
  ny: number;
}

/** Where a ray from the shape's centre in direction (dx, dy), not both zero,
 *  leaves its outline, and the outline's outward normal there. */
function hit(s: Shape, dx: number, dy: number): Hit {
  const c = centre(s);
  const unit = (x: number, y: number) => {
    const l = Math.hypot(x, y) || 1;
    return { nx: x / l, ny: y / l };
  };
  /** A box of half-sizes hw × hh about the origin. */
  const box = (hw: number, hh: number, x: number, y: number) => {
    const kx = x === 0 ? Infinity : hw / Math.abs(x);
    const ky = y === 0 ? Infinity : hh / Math.abs(y);
    const k = Math.min(kx, ky);
    return { x: x * k, y: y * k, ...(kx <= ky ? { nx: Math.sign(x), ny: 0 } : { nx: 0, ny: Math.sign(y) }) };
  };
  const ellipse = (rx: number, ry: number) => {
    const k = 1 / Math.hypot(dx / rx, dy / ry);
    const x = dx * k;
    const y = dy * k;
    return { x: c.x + x, y: c.y + y, ...unit(x / (rx * rx), y / (ry * ry)) };
  };
  const hw = s.w / 2;
  const hh = s.h / 2;
  if (s.round) return ellipse(hw + RING_GAP, hh + RING_GAP);
  const outline = s.outline ?? 'box';
  if (outline === 'ellipse') return ellipse(hw, hh);
  if (outline === 'diamond') {
    // The node's box turned a quarter of a right angle clockwise about its
    // centre: met in the box's own frame, then turned back.
    const r = Math.SQRT1_2;
    const q = box(hw, hh, (dx + dy) * r, (dy - dx) * r);
    return { x: c.x + (q.x - q.y) * r, y: c.y + (q.x + q.y) * r, nx: (q.nx - q.ny) * r, ny: (q.nx + q.ny) * r };
  }
  if (outline === 'cloud') {
    // The polygon's last crossing along the ray, so a link never ends inside
    // a fold of the cloud.
    const sx = s.w / 200;
    const sy = s.h / 100;
    let best: Hit | null = null;
    let bestT = -Infinity;
    for (let i = 0; i < CLOUD_POLYGON.length; i++) {
      const a = CLOUD_POLYGON[i]!;
      const b = CLOUD_POLYGON[(i + 1) % CLOUD_POLYGON.length]!;
      const ax = s.x + a.x * sx - c.x;
      const ay = s.y + a.y * sy - c.y;
      const ex = (b.x - a.x) * sx;
      const ey = (b.y - a.y) * sy;
      const den = dx * ey - dy * ex;
      if (den === 0) continue;
      const t = (ax * ey - ay * ex) / den;
      const u = (ax * dy - ay * dx) / den;
      if (t <= 0 || u < 0 || u > 1 || t <= bestT) continue;
      bestT = t;
      const n = unit(ey, -ex);
      const out = n.nx * dx + n.ny * dy >= 0 ? 1 : -1;
      best = { x: c.x + dx * t, y: c.y + dy * t, nx: n.nx * out, ny: n.ny * out };
    }
    if (best) return best;
    const q = box(hw, hh, dx, dy);
    return { x: c.x + q.x, y: c.y + q.y, nx: q.nx, ny: q.ny };
  }
  const q = box(hw, hh, dx, dy);
  if (outline === 'rounded') {
    const r = Math.min(ROUNDED_RADIUS, hw, hh);
    if (Math.abs(q.x) > hw - r && Math.abs(q.y) > hh - r) {
      // In a corner: the ray meets the corner's arc, of radius r about a
      // point r in from both edges.
      const ox = Math.sign(q.x) * (hw - r);
      const oy = Math.sign(q.y) * (hh - r);
      const a = dx * dx + dy * dy;
      const b = -2 * (dx * ox + dy * oy);
      const cc = ox * ox + oy * oy - r * r;
      const t = (-b + Math.sqrt(Math.max(0, b * b - 4 * a * cc))) / (2 * a);
      const x = dx * t;
      const y = dy * t;
      return { x: c.x + x, y: c.y + y, ...unit(x - ox, y - oy) };
    }
  }
  return { x: c.x + q.x, y: c.y + q.y, nx: q.nx, ny: q.ny };
}

/** The outline's outward normal at `p`, a point of it. */
function normalAt(s: Shape, p: Pt): Pt {
  const c = centre(s);
  const dx = p.x - c.x;
  const dy = p.y - c.y;
  if (dx === 0 && dy === 0) return { x: 1, y: 0 };
  const h = hit(s, dx, dy);
  return { x: h.nx, y: h.ny };
}

/** A link end at `q`, a point of the shape's outline, leaving by `side`: with
 *  the outline's normal where a curve should not leave square to the side. */
export function endAt(s: Shape, q: Pt, side: Side): LinkEnd {
  const end: LinkEnd = { x: round2(q.x), y: round2(q.y), side };
  if (!isCurved(s)) return end;
  const n = normalAt(s, q);
  const d = DIR[side];
  if (Math.abs(n.x - d.x) > 1e-6 || Math.abs(n.y - d.y) > 1e-6) end.n = { x: Math.round(n.x * 1e4) / 1e4, y: Math.round(n.y * 1e4) / 1e4 };
  return end;
}

/** Where a ray from the shape's centre through `p` leaves its outline. A
 *  point at the centre has no bearing and is sent out of the right-hand side. */
export function projectToOutline(s: Shape, p: Pt): Pt {
  const c = centre(s);
  const dx = p.x - c.x;
  const dy = p.y - c.y;
  if (isCurved(s) && !s.round) {
    if (dx === 0 && dy === 0) {
      const h = hit(s, 1, 0);
      return { x: h.x, y: h.y };
    }
    const h = hit(s, dx, dy);
    return { x: h.x, y: h.y };
  }
  if (s.round) {
    const { rx, ry } = radii(s);
    if (dx === 0 && dy === 0) return { x: c.x + rx, y: c.y };
    const k = 1 / Math.hypot(dx / rx, dy / ry);
    return { x: c.x + dx * k, y: c.y + dy * k };
  }
  const hw = s.w / 2;
  const hh = s.h / 2;
  if ((dx === 0 && dy === 0) || hw <= 0 || hh <= 0) return { x: c.x + hw, y: c.y };
  const k = Math.min(dx === 0 ? Infinity : hw / Math.abs(dx), dy === 0 ? Infinity : hh / Math.abs(dy));
  return { x: c.x + dx * k, y: c.y + dy * k };
}

/** The point of a box's own edge nearest `p` — how a hand-placed end stays
 *  exactly where it was put on a box, rather than sliding along a ray. */
function nearestOnBox(s: Box, p: Pt): Pt {
  const x = Math.min(s.x + s.w, Math.max(s.x, p.x));
  const y = Math.min(s.y + s.h, Math.max(s.y, p.y));
  const d = { l: x - s.x, r: s.x + s.w - x, t: y - s.y, b: s.y + s.h - y };
  const side = (Object.keys(d) as Side[]).reduce((best, k) => (d[k] < d[best] ? k : best));
  if (side === 'l') return { x: s.x, y };
  if (side === 'r') return { x: s.x + s.w, y };
  if (side === 't') return { x, y: s.y };
  return { x, y: s.y + s.h };
}

/**
 * A point of the outline, as an anchor normalised to the box — the form a
 * hand-placed end is saved in. The anchor is always a point of the box's own
 * edge (`x` and `y` within 0..1, one of them 0 or 1), which is what every copy
 * of the app reads: this one reads it as the bearing from the box's centre and
 * meets the outline there, an older one draws it where it lies or, round a
 * glyph, on its ring on the same bearing. A box keeps the edge point nearest
 * `p`, so an end let go beside a box stays where it was put.
 */
export function outlineAnchor(s: Shape, p: Pt): Anchor {
  if (!isCurved(s)) {
    const q = nearestOnBox(s, p);
    return { x: (q.x - s.x) / s.w, y: (q.y - s.y) / s.h };
  }
  return bearingAnchor(s, p, false);
}

/**
 * Where a hand-placed anchor meets a shape's outline: the bearing from the
 * centre of the box it was saved against, cast from the centre of the shape.
 * The two are the same box on the canvas; the export draws a glyph smaller
 * than its node's box, and reading the anchor as a bearing is what keeps its
 * ends where the canvas has them. The centre of a box (0.5, 0.5) has no
 * bearing and stays the centre — a hub wired from its middle.
 */
export function anchorOnOutline(shape: Shape, box: Box, a: Anchor): Pt {
  const bc = centre(box);
  const p = anchorPoint(box, a);
  const dx = p.x - bc.x;
  const dy = p.y - bc.y;
  const sc = centre(shape);
  if (!shape.round && Math.abs(dx) < 1e-9 && Math.abs(dy) < 1e-9) return sc;
  return projectToOutline(shape, { x: sc.x + dx, y: sc.y + dy });
}

/** Which side of its shape an outline point is on. */
export function sideAt(s: Shape, p: Pt): Side {
  const c = centre(s);
  // Scaled to the shape, so a wide box's top is still its top out at the ends.
  const dx = (p.x - c.x) / Math.max(1, s.w);
  const dy = (p.y - c.y) / Math.max(1, s.h);
  if (Math.abs(dx) > Math.abs(dy)) return dx > 0 ? 'r' : 'l';
  return dy > 0 ? 'b' : 't';
}

/** The outermost coordinate of a side, along the axis it faces. */
function extreme(s: Shape, side: Side): number {
  if (!s.round && s.outline === 'diamond') {
    // A turned box reaches past its own box by its corners.
    const reach = (s.w + s.h) / 2 / Math.SQRT2;
    const c = centre(s);
    if (side === 't') return c.y - reach;
    if (side === 'b') return c.y + reach;
    if (side === 'l') return c.x - reach;
    return c.x + reach;
  }
  const g = s.round ? RING_GAP : 0;
  if (side === 't') return s.y - g;
  if (side === 'b') return s.y + s.h + g;
  if (side === 'l') return s.x - g;
  return s.x + s.w + g;
}

/**
 * The side of `a` that faces `b`.
 *
 * Network diagrams are drawn in tiers, so a device on the tier below is met
 * from the bottom even when it is a long way across — a distribution switch's
 * links fan down to its access switches, they do not leave by its side and
 * double back, through its neighbours on the same tier. So: top or bottom
 * whenever there is room between the two, up and down, for a link to leave
 * one and arrive at the other; left or right for devices in a row. Two that
 * overlap go by whichever way they are further apart.
 */
export function facingSide(a: Box, b: Box): Side {
  const ca = centre(a);
  const cb = centre(b);
  const dx = cb.x - ca.x;
  const dy = cb.y - ca.y;
  const gapX = Math.abs(dx) - (a.w + b.w) / 2;
  const gapY = Math.abs(dy) - (a.h + b.h) / 2;
  const room = 2 * STUB + 12;
  const vertical = dy > 0 ? 'b' : 't';
  const horizontal = dx > 0 ? 'r' : 'l';
  if (gapY >= room) return vertical;
  if (gapX >= room) return horizontal;
  return Math.abs(dx) > Math.abs(dy) * 1.2 ? horizontal : vertical;
}

/**
 * Slot `index` of `count` on one side of a shape: the middle of the side for
 * a link on its own, spread evenly about the middle for several. On a ring the
 * slots follow the arc; the spread is held inside the side's own quarter so
 * the outermost slot never wanders onto the next side.
 */
export function slotPoint(s: Shape, side: Side, index: number, count: number): Pt {
  const c = centre(s);
  const horizontalSide = side === 't' || side === 'b';
  // Along +x on a top or bottom side, along +y on a left or right side.
  const k = index - (count - 1) / 2;
  if (s.round) {
    const { rx, ry } = radii(s);
    const r = horizontalSide ? rx : ry;
    const room = (Math.PI / 2) * 0.72 * r; // of the quarter arc this side owns
    const gap = count > 1 ? Math.min(SLOT_GAP, room / (count - 1)) : 0;
    // Increasing offset moves along +x (or +y); on the bottom and the left
    // that is against the direction the angle grows.
    const sign = side === 'b' || side === 'l' ? -1 : 1;
    const a = SIDE_ANGLE[side] + (sign * k * gap) / Math.max(1, r);
    return { x: c.x + Math.cos(a) * rx, y: c.y + Math.sin(a) * ry };
  }
  if (isCurved(s)) {
    // Along the drawn outline from where the side's middle meets it, by
    // distance measured along the outline; held inside the side's own
    // quarter, as on a ring.
    const a0 = SIDE_ANGLE[side];
    const room = 0.72 * (arcWalk(s, a0, -Math.PI / 4, Infinity).length + arcWalk(s, a0, Math.PI / 4, Infinity).length);
    const gap = count > 1 ? Math.min(SLOT_GAP, room / (count - 1)) : 0;
    const sign = side === 'b' || side === 'l' ? -1 : 1;
    const want = sign * k * gap;
    return arcWalk(s, a0, Math.sign(want) * (Math.PI / 2), Math.abs(want)).at;
  }
  const length = horizontalSide ? s.w : s.h;
  const gap = count > 1 ? Math.min(SLOT_GAP, (length * 0.8) / (count - 1)) : 0;
  if (side === 't') return { x: c.x + k * gap, y: s.y };
  if (side === 'b') return { x: c.x + k * gap, y: s.y + s.h };
  if (side === 'l') return { x: s.x, y: c.y + k * gap };
  return { x: s.x + s.w, y: c.y + k * gap };
}

/** The point of the outline at the bearing `a` (measured on the box scaled
 *  to a square, so the quarters are the sides), as a direction from its
 *  centre. */
function outlineAt(s: Shape, a: number): Pt {
  const h = hit(s, Math.cos(a) * Math.max(1, s.w), Math.sin(a) * Math.max(1, s.h));
  return { x: h.x, y: h.y };
}

/** Walks the outline from bearing `a0` towards `a0 + span`, until `dist` has
 *  been covered along it or the span runs out: the point reached and the
 *  length walked. */
function arcWalk(s: Shape, a0: number, span: number, dist: number): { at: Pt; length: number } {
  let prev = outlineAt(s, a0);
  if (dist <= 0 || span === 0) return { at: prev, length: 0 };
  const steps = 180;
  let length = 0;
  for (let i = 1; i <= steps; i++) {
    const next = outlineAt(s, a0 + (span * i) / steps);
    const step = Math.hypot(next.x - prev.x, next.y - prev.y);
    if (length + step >= dist) {
      const f = step > 0 ? (dist - length) / step : 0;
      return { at: { x: prev.x + (next.x - prev.x) * f, y: prev.y + (next.y - prev.y) * f }, length: dist };
    }
    length += step;
    prev = next;
  }
  return { at: prev, length };
}

/**
 * The corners of an orthogonal link between two ends, each leaving square to
 * its own side: straight out by `stub`, then the fewest turns that arrive
 * square at the other end. `mid` is where the middle run of two facing ends
 * lies — the channel track — and halfway when not given.
 */
export function orthoPoints(s: LinkEnd, t: LinkEnd, opts: { stub?: number; mid?: number | null } = {}): Pt[] {
  const offset = opts.stub ?? STUB;
  const sd = DIR[s.side];
  const td = DIR[t.side];
  const sg = { x: s.x + sd.x * offset, y: s.y + sd.y * offset };
  const tg = { x: t.x + td.x * offset, y: t.y + td.y * offset };
  const acc: 'x' | 'y' = s.side === 'l' || s.side === 'r' ? 'x' : 'y';
  const opp: 'x' | 'y' = acc === 'x' ? 'y' : 'x';
  const curr = sg[acc] < tg[acc] ? 1 : -1;
  const sOff = { x: 0, y: 0 };
  const tOff = { x: 0, y: 0 };
  let between: Pt[];

  if (sd[acc] * td[acc] === -1) {
    // Facing opposite ways along one axis.
    const ahead = sd[acc] === curr;
    const cx = acc === 'x' && ahead && opts.mid != null ? opts.mid : (sg.x + tg.x) / 2;
    const cy = acc === 'y' && ahead && opts.mid != null ? opts.mid : (sg.y + tg.y) / 2;
    const verticalSplit = [{ x: cx, y: sg.y }, { x: cx, y: tg.y }];
    const horizontalSplit = [{ x: sg.x, y: cy }, { x: tg.x, y: cy }];
    between = ahead === (acc === 'x') ? verticalSplit : horizontalSplit;
  } else {
    const sourceTarget = [{ x: sg.x, y: tg.y }];
    const targetSource = [{ x: tg.x, y: sg.y }];
    if (acc === 'x') between = sd.x === curr ? targetSource : sourceTarget;
    else between = sd.y === curr ? sourceTarget : targetSource;
    if (s.side === t.side) {
      // Two ends on the same side and close together: without this the stub
      // and the turn land on one another and the link doubles back.
      const diff = Math.abs(s[acc] - t[acc]);
      if (diff <= offset) {
        const gapOffset = Math.min(offset - 1, offset - diff);
        if (sd[acc] === curr) sOff[acc] = (sg[acc] > s[acc] ? -1 : 1) * gapOffset;
        else tOff[acc] = (tg[acc] > t[acc] ? -1 : 1) * gapOffset;
      }
    } else {
      const sameDir = sd[acc] === td[opp];
      const sGt = sg[opp] > tg[opp];
      const sLt = sg[opp] < tg[opp];
      const flip =
        (sd[acc] === 1 && ((!sameDir && sGt) || (sameDir && sLt))) ||
        (sd[acc] !== 1 && ((!sameDir && sLt) || (sameDir && sGt)));
      if (flip) between = acc === 'x' ? sourceTarget : targetSource;
    }
  }
  return simplify([
    { x: s.x, y: s.y },
    { x: sg.x + sOff.x, y: sg.y + sOff.y },
    ...between,
    { x: tg.x + tOff.x, y: tg.y + tOff.y },
    { x: t.x, y: t.y },
  ]);
}

/**
 * A hand-bent orthogonal route, kept square.
 *
 * The saved corners are where they were when the link was bent. Its devices
 * have since moved, or its ends have been spread along a side, so the run
 * from each end to its first saved corner is no longer straight — it used to
 * be drawn anyway, as a slant. The first and last corners are slid along the
 * runs they belong to until the end runs are square again; the rest of the
 * route is untouched.
 */
export function squareWaypoints(s: LinkEnd, waypoints: readonly Pt[], t: LinkEnd): Pt[] {
  if (waypoints.length === 0) return [];
  const pts = waypoints.map((p) => ({ ...p }));
  const vertical = (side: Side) => side === 't' || side === 'b';
  if (pts.length === 1) {
    // One corner cannot be square to both ends unless they leave on different
    // axes; then it is where the two runs meet.
    if (vertical(s.side) !== vertical(t.side)) return [vertical(s.side) ? { x: s.x, y: t.y } : { x: t.x, y: s.y }];
    const p = pts[0]!;
    return vertical(s.side) ? [{ x: s.x, y: p.y }, { x: t.x, y: p.y }] : [{ x: p.x, y: s.y }, { x: p.x, y: t.y }];
  }
  const first = pts[0]!;
  const last = pts[pts.length - 1]!;
  if (vertical(s.side)) first.x = s.x;
  else first.y = s.y;
  if (vertical(t.side)) last.x = t.x;
  else last.y = t.y;
  // Sliding an end corner along its run keeps the next run straight only if
  // the route alternates, as a route bent on the canvas does. One that does
  // not is squared up corner by corner from the source end.
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1]!;
    const b = pts[i]!;
    if (a.x === b.x || a.y === b.y) continue;
    const before = i >= 2 ? pts[i - 2]! : s;
    const cameVertical = before.x === a.x;
    if (i === pts.length - 1) pts.splice(i, 0, cameVertical ? { x: b.x, y: a.y } : { x: a.x, y: b.y });
    else if (cameVertical) b.y = a.y;
    else b.x = a.x;
  }
  return pts;
}

/**
 * Parallel routed links kept in lanes: the interior runs move sideways by `d`
 * and the corners are where the moved runs meet. The first and last runs stay
 * on their own ends, so the link still leaves and arrives square.
 */
export function laneOffsetSquare(points: readonly Pt[], d: number): Pt[] {
  if (d === 0 || points.length < 4) return points.map((p) => ({ ...p }));
  const n = points.length - 1; // number of runs
  const lines = points.slice(1).map((p, i) => {
    const a = points[i]!;
    const horizontal = a.y === p.y;
    const dir = horizontal ? Math.sign(p.x - a.x) : Math.sign(p.y - a.y);
    const shift = i === 0 || i === n - 1 ? 0 : d;
    return horizontal ? { horizontal, at: a.y - dir * shift } : { horizontal, at: a.x + dir * shift };
  });
  const out: Pt[] = [{ ...points[0]! }];
  for (let i = 1; i < points.length - 1; i++) {
    const before = lines[i - 1]!;
    const after = lines[i]!;
    if (before.horizontal === after.horizontal) out.push({ ...points[i]! });
    else out.push(before.horizontal ? { x: after.at, y: before.at } : { x: before.at, y: after.at });
  }
  out.push({ ...points[points.length - 1]! });
  return simplify(out);
}

// ---------------------------------------------------------------------------

export type LayoutNode = {
  id: string;
  type?: string;
  position: Pt;
  width?: number;
  height?: number;
  measured?: { width?: number; height?: number };
  data?: unknown;
};
export type LayoutEdge = {
  id: string;
  source: string;
  target: string;
  sourceHandle?: string | null;
  targetHandle?: string | null;
  data?: unknown;
};

export interface LayoutOptions {
  /** A node's outline as links meet it. */
  shapeOf: (n: LayoutNode) => Shape;
  /** The box a hand-placed anchor is normalised to; the shape's own box when
   *  not given. (The export draws a glyph smaller than the node's box.) */
  anchorBoxOf?: (n: LayoutNode) => Box;
  /** The nodes that are drawn, where not all are: what a filter hides or a
   *  fold holds is in no link's way. */
  drawn?: ReadonlySet<string>;
  /** The boxes a routed (`auto`) link goes round. Read only when a page has
   *  such links. */
  obstacles?: () => Rect[];
  /** Routes found on an earlier pass over the same page, kept by the caller.
   *  A drag lays the page out every frame, and finding a way round the
   *  devices is the one costly step; a link whose ends have not moved, with
   *  no device moved near it, takes the route it had. */
  routes?: RouteCache;
  /** Asked before each way round that has to be looked for, where `routes`
   *  is given: whether this pass still has time for it. A link refused is
   *  drawn with the way it had, or as a plain run, and listed in
   *  `routes.waiting` for `nextRoutes` to find. Not given: every way is
   *  looked for in the pass, as an export needs. */
  search?: () => boolean;
}

export interface RouteCache {
  /** Each obstacle's place last time, by `x,y,w,h`. */
  placed: Set<string>;
  /** A link's way as last found. `stale`: a device has moved near it since,
   *  and it is drawn only until the way is looked for again. */
  routes: Map<string, { key: string; points: Pt[]; x1: number; y1: number; x2: number; y2: number; stale?: true }>;
  /** The links the last pass had no time to find a way for, those drawn
   *  plain first, and the obstacles of that pass. */
  waiting: WaitingRoute[];
  rects: Rect[];
}

/** A link whose way round is still to be looked for. */
export interface WaitingRoute {
  id: string;
  s: LinkEnd;
  t: LinkEnd;
  /** Its lane among the links between the same two devices. */
  lane: number;
  key: string;
  /** The run from end to end, which it keeps where there is no way round. */
  plain: Pt[];
}

export function newRouteCache(): RouteCache {
  return { placed: new Set(), routes: new Map(), waiting: [], rects: [] };
}

/** How far from a link a moved device can change its route: the router's own
 *  reach, and its clearance. */
const ROUTE_REACH = 420;

/** An anchor strictly inside its box, as a port's own point is, rather
 *  than on (or, round a ring, just outside) the box's edge, where an end
 *  let go by hand is saved. */
const insideBox = (a: Anchor) => a.x > 1e-6 && a.x < 1 - 1e-6 && a.y > 1e-6 && a.y < 1 - 1e-6;
const isSide = (h: unknown): h is Side => h === 't' || h === 'r' || h === 'b' || h === 'l';
const ORTHO = new Set(['step', 'smoothstep', 'auto', 'avoid']);

/** A coarse grid over the obstacles, so a link is tested against the devices
 *  near it and not against every device on the page. */
class ObstacleGrid {
  private readonly cells = new Map<string, Rect[]>();
  private static readonly CELL = 240;
  constructor(rects: readonly Rect[]) {
    const C = ObstacleGrid.CELL;
    for (const r of rects) {
      for (let i = Math.floor(r.x / C); i <= Math.floor((r.x + r.w) / C); i++) {
        for (let j = Math.floor(r.y / C); j <= Math.floor((r.y + r.h) / C); j++) {
          const key = `${i}:${j}`;
          const list = this.cells.get(key);
          if (list) list.push(r);
          else this.cells.set(key, [r]);
        }
      }
    }
  }
  /** Whether the run from `a` to `b` passes through any obstacle but `skip`. */
  blocked(a: Pt, b: Pt, skip: ReadonlySet<Rect>): boolean {
    const C = ObstacleGrid.CELL;
    const x1 = Math.min(a.x, b.x);
    const x2 = Math.max(a.x, b.x);
    const y1 = Math.min(a.y, b.y);
    const y2 = Math.max(a.y, b.y);
    for (let i = Math.floor(x1 / C); i <= Math.floor(x2 / C); i++) {
      for (let j = Math.floor(y1 / C); j <= Math.floor(y2 / C); j++) {
        for (const r of this.cells.get(`${i}:${j}`) ?? []) {
          if (skip.has(r)) continue;
          if (x2 > r.x && x1 < r.x + r.w && y2 > r.y && y1 < r.y + r.h) return true;
        }
      }
    }
    return false;
  }
}

/** How a link gets past what stands between its two devices in a row. */
interface Past {
  /** The side it leaves both by. */
  side: 't' | 'b';
  /** The height it runs at. */
  at: number;
  /** From where to where across things stand in its way. */
  from: number;
  to: number;
}

/** The devices of a page by where they stand, to be asked what is in a row
 *  between two of them. Sections, titles and shapes drawn on the page are
 *  not in the way of a cable: they are drawn round things or behind them. */
class RowGrid {
  private readonly cells = new Map<number, { n: LayoutNode; s: Shape; foot: number }[]>();
  private static readonly CELL = 256;
  private static readonly SPAN = 1 << 20;
  constructor(nodes: readonly LayoutNode[], shapeOf: (n: LayoutNode) => Shape, drawn?: ReadonlySet<string>) {
    const { CELL, SPAN } = RowGrid;
    for (const n of nodes) {
      if (n.type !== 'device' || (drawn && !drawn.has(n.id))) continue;
      const d = n.data as DeviceNodeData | undefined;
      if (SHAPE_DEVICE_TYPES.has(d?.deviceType as string)) continue;
      const s = shapeOf(n);
      const at = { n, s, foot: footOf(n, s) };
      for (let i = Math.floor(s.x / CELL); i <= Math.floor((s.x + s.w) / CELL); i++) {
        for (let j = Math.floor(s.y / CELL); j <= Math.floor(at.foot / CELL); j++) {
          const list = this.cells.get(i * SPAN + j);
          if (list) list.push(at);
          else this.cells.set(i * SPAN + j, [at]);
        }
      }
    }
  }

  private in(x1: number, y1: number, x2: number, y2: number, not: readonly LayoutNode[]) {
    const { CELL, SPAN } = RowGrid;
    const out = new Set<{ n: LayoutNode; s: Shape; foot: number }>();
    for (let i = Math.floor(x1 / CELL); i <= Math.floor(x2 / CELL); i++) {
      for (let j = Math.floor(y1 / CELL); j <= Math.floor(y2 / CELL); j++) {
        for (const o of this.cells.get(i * SPAN + j) ?? []) {
          if (o.s.x < x2 && o.s.x + o.s.w > x1 && o.s.y < y2 && o.foot > y1 && !not.includes(o.n)) out.add(o);
        }
      }
    }
    return out;
  }

  /** The way past what is between two level devices, on the line a link from
   *  one to the other would be drawn along; null where nothing is on it.
   *  The line is asked for only where something stands between them. */
  past(an: LayoutNode, a: Shape, bn: LayoutNode, b: Shape, drawnAlong: () => readonly Pt[]): Past | null {
    const [l, r] = a.x <= b.x ? [a, b] : [b, a];
    const ends = [an, bn];
    const lc = centre(l);
    const rc = centre(r);
    let top = Math.min(l.y, r.y);
    let foot = Math.max(footOf(an, a), footOf(bn, b));
    let from = Infinity;
    let to = -Infinity;
    // No line from side to side leaves the height of the two.
    const between = this.in(l.x + l.w, top - RING_GAP, r.x, Math.max(l.y + l.h, r.y + r.h) + RING_GAP, ends);
    if (between.size === 0) return null;
    const line = drawnAlong();
    for (const o of between) {
      const box = { x: o.s.x - PAST_NEAR, y: o.s.y - PAST_NEAR, w: o.s.w + 2 * PAST_NEAR, h: o.s.h + 2 * PAST_NEAR };
      if (!line.some((p, i) => i > 0 && segmentHits(line[i - 1]!.x, line[i - 1]!.y, p.x, p.y, box))) continue;
      // One laid over an end cannot be gone round.
      if (o.s.x < l.x + l.w || o.s.x + o.s.w > r.x) continue;
      from = Math.min(from, o.s.x);
      to = Math.max(to, o.s.x + o.s.w);
      top = Math.min(top, o.s.y);
      foot = Math.max(foot, o.foot);
    }
    if (to < from) return null;
    // Whatever else stands in the row there as well, a little higher or lower.
    for (const o of this.in(l.x + l.w, top, r.x, foot, ends)) {
      if (o.s.y >= foot || o.s.y + o.s.h <= top) continue;
      top = Math.min(top, o.s.y);
      foot = Math.max(foot, o.foot);
    }
    const over = top - RING_GAP - PAST_OVER;
    const under = foot + PAST_UNDER;
    // The run itself, and the way up to it (or down) from each of the two,
    // which is longer from the lower one (or the higher).
    const any = (x1: number, y1: number, x2: number, y2: number) => this.in(x1, y1, x2, y2, ends).size > 0;
    const taken = any(lc.x, over - 4, rc.x, top - RING_GAP) || any(lc.x - 1, over, lc.x + 1, l.y) || any(rc.x - 1, over, rc.x + 1, r.y);
    const free = !any(lc.x, foot, rc.x, under + 4) && !any(lc.x - 1, l.y + l.h, lc.x + 1, under) && !any(rc.x - 1, r.y + r.h, rc.x + 1, under);
    const side = taken && free ? 'b' : 't';
    return { side, at: side === 't' ? over : under, from: from - RING_GAP, to: to + RING_GAP };
  }
}

/** How far down a device reaches with its name under it. */
function footOf(n: LayoutNode, s: Shape): number {
  return s.y + s.h + (s.round && n.type === 'device' && n.data ? nameBlockHeight(n.data as DeviceNodeData) : 0);
}

/**
 * The side of both its devices a link bent by hand leaves by, where its bends
 * take it over the two or under them; null for any other. The end runs of
 * such a link stand upright: its bends begin and end with a level run, or
 * right over (under) the device, clear of it.
 */
function bentOver(bends: readonly Pt[], a: Shape, b: Shape): 't' | 'b' | null {
  if (bends.length < 2) return null;
  const side = (p: Pt, next: Pt, s: Shape) => {
    if (p.y !== next.y && !(p.x >= s.x && p.x <= s.x + s.w)) return null;
    return p.y < s.y ? 't' : p.y > s.y + s.h ? 'b' : null;
  };
  const from = side(bends[0]!, bends[1]!, a);
  return from !== null && from === side(bends[bends.length - 1]!, bends[bends.length - 2]!, b) ? from : null;
}

const ROUTE_SIDE = { t: 'top', r: 'right', b: 'bottom', l: 'left' } as const;

/**
 * Whether two lists of the page's objects differ in what is selected and in
 * nothing else: the same objects in the same order, each either the same
 * object or a copy with only `selected` changed. Selecting does not move a
 * link, so the layout of the one list is the layout of the other.
 */
export function sameButSelection(a: readonly object[], b: readonly object[], sameData?: (x: unknown, y: unknown) => boolean): boolean {
  if (a === b) return true;
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i] as Record<string, unknown>;
    const y = b[i] as Record<string, unknown>;
    if (x === y) continue;
    const keys = Object.keys(x);
    let count = 0;
    for (const k of keys) {
      if (k === 'selected') continue;
      if (!(k in y)) return false;
      if (x[k] !== y[k] && !(k === 'data' && sameData?.(x[k], y[k]))) return false;
      count++;
    }
    for (const k of Object.keys(y)) if (k !== 'selected') count--;
    if (count !== 0) return false;
  }
  return true;
}

/**
 * Whether two versions of a device's own details are the same to the layout:
 * all it reads of them is what the device is, its ports (`portedOf`), whether
 * it is drawn with a picture, and how far down the lines under it reach. A
 * name typed, a note or a tag changes none of those and moves no link, and
 * neither does an address that is not shown. Anything new that the layout
 * comes to read of a device's details belongs here as well.
 */
export function sameDetailsForLayout(x: unknown, y: unknown): boolean {
  if (!x || !y || typeof x !== 'object' || typeof y !== 'object') return false;
  const a = x as Partial<DeviceNodeData>;
  const b = y as Partial<DeviceNodeData>;
  return (
    a.deviceType === b.deviceType &&
    a.portCount === b.portCount &&
    a.portNaming === b.portNaming &&
    a.inventory === b.inventory &&
    Boolean(a.imageDataUrl) === Boolean(b.imageDataUrl) &&
    nameBlockHeight(a) === nameBlockHeight(b)
  );
}

/**
 * Lays out every link on a page. `nodes` and `edges` are the page as it is
 * being drawn — a device mid-drag where the drag has it.
 */
export function layoutLinks(
  nodes: readonly LayoutNode[],
  edges: readonly LayoutEdge[],
  opts: LayoutOptions,
): Map<string, LinkLayout> {
  const byId = new Map<string, LayoutNode>();
  for (const n of nodes) if (!byId.has(n.id)) byId.set(n.id, n);
  const shapes = new Map<string, Shape>();
  const shapeOf = (n: LayoutNode) => {
    let s = shapes.get(n.id);
    if (!s) {
      s = opts.shapeOf(n);
      shapes.set(n.id, s);
    }
    return s;
  };

  interface Pending {
    edge: LayoutEdge;
    data: LinkData;
    sNode: LayoutNode;
    tNode: LayoutNode;
    s: LinkEnd | null;
    t: LinkEnd | null;
    /** Which ends were placed by hand somewhere other than a port. */
    sHand: boolean;
    tHand: boolean;
    /** Set on a link along a row with something in it between the two. */
    past: Past | null;
    /** The side it leaves both of its devices by: such a link, or one that
     *  bends made by hand take over the two or under them. */
    leaves: 't' | 'b' | null;
  }
  const pending: Pending[] = [];
  /** The automatic ends waiting for a slot, by device and side. */
  const groups = new Map<string, { p: Pending; end: 's' | 't'; key: number }[]>();

  /** The end at the port a link's label names, where its device has that
   *  port, and it was not put elsewhere by hand; null for any other.
   *  Ports are laid along the drawing, which is the shape's own box
   *  (the glyph's extent inside it, or all of it for an imported icon),
   *  and the link leaves by the edge of the drawing that port is on: the last
   *  port of a row along the top is round at the ring's shoulder, and still
   *  a port on the top. An end dropped on a port saves the port's own point,
   *  which is inside the node's box; that coordinate says only which edge,
   *  and where the port is comes from the label, so one gone stale (the port
   *  count changed, the drawing changed) is not followed. An end let go
   *  anywhere else on the ring saves a point of the box's edge, and stays
   *  where it was put, label or not. */
  const portEnd = (p: Pending, which: 's' | 't', leaves: Side | null): LinkEnd | null => {
    const self = which === 's' ? p.sNode : p.tNode;
    const shape = shapeOf(self);
    const anchor = which === 's' ? p.data.sourceAnchor : p.data.targetAnchor;
    const d = self.data as DeviceNodeData | undefined;
    const pinnedOnly = p.data.pinnedSides && !p.data.sourceAnchor && !p.data.targetAnchor;
    // An imported icon's ports lie on the edge of its square, but the point
    // a drop on one saves is a hair inside it, so the same test holds there.
    const atPortPoint = anchor ? insideBox(anchor) : !pinnedOnly;
    if (!shape.round || !d || self.type !== 'device' || !atPortPoint) return null;
    const ported = portedOf(d);
    const k = portFromLabel(ported, which === 's' ? p.data.sourcePortLabel : p.data.targetPortLabel);
    if (k === null) return null;
    const edge = anchor ? anchorSide(opts.anchorBoxOf?.(self) ?? shape, ported, anchor) : (leaves ?? sideToward(shape, ported, centre(shapeOf(which === 's' ? p.tNode : p.sNode))));
    const atPort = portAnchor(shape, ported, edge, k, portCountOf(ported));
    return endAt(shape, projectToOutline(shape, anchorPoint(shape, atPort)), leaves ?? anchorSide(shape, ported, atPort));
  };

  let row: RowGrid | null = null;
  /** How a link gets by what is on its way between two level devices. */
  const pastOf = (p: Pending): void => {
    const kind = p.data.pathType ?? 'smoothstep';
    // One that is routed finds its own way.
    if (p.sNode === p.tNode || kind === 'auto' || kind === 'avoid') return;
    // An end put by hand, or held to a side, stays.
    if (p.data.pinnedSides || p.data.sourceAnchor || p.data.targetAnchor) return;
    const a = shapeOf(p.sNode);
    const b = shapeOf(p.tNode);
    const bends = p.data.waypoints ?? [];
    if (bends.length > 0) {
      // One bent by hand goes where its bends take it, whatever has come or
      // gone between the two since.
      if (ORTHO.has(kind)) p.leaves = bentOver(bends, a, b);
      return;
    }
    if (Math.abs(a.x + a.w / 2 - b.x - b.w / 2) - (a.w + b.w) / 2 < PAST_LEAST) return;
    const side = facingSide(a, b);
    if (side !== 'l' && side !== 'r') return;
    row ??= new RowGrid(nodes, shapeOf, opts.drawn);
    p.past = row.past(p.sNode, a, p.tNode, b, () => {
      // Where it would run alone at both of its devices.
      const s = portEnd(p, 's', null) ?? endAt(a, slotPoint(a, side, 0, 1), side);
      const t = portEnd(p, 't', null) ?? endAt(b, slotPoint(b, OPPOSITE[side], 0, 1), OPPOSITE[side]);
      return kind === 'straight' ? [s, t] : kind === 'bezier' ? bezierPoints(curveBetween(s, t, p.data.curvature)) : orthoPoints(s, t);
    });
    p.leaves = p.past?.side ?? null;
  };

  const resolve = (p: Pending, which: 's' | 't'): LinkEnd | null => {
    const self = which === 's' ? p.sNode : p.tNode;
    const other = which === 's' ? p.tNode : p.sNode;
    const shape = shapeOf(self);
    const anchor = which === 's' ? p.data.sourceAnchor : p.data.targetAnchor;
    const fixed = (at: Pt, side?: Side): LinkEnd => {
      const q = shape.round ? projectToOutline(shape, at) : at;
      return endAt(shape, q, side ?? sideAt(shape, q));
    };
    const otherShape = shapeOf(other);
    const anchorBox = opts.anchorBoxOf?.(self) ?? shape;

    // A link whose port label names a port the device has lands on that port.
    const atPort = portEnd(p, which, p.leaves);
    if (atPort) return atPort;
    const pinnedOnly = p.data.pinnedSides && !p.data.sourceAnchor && !p.data.targetAnchor;
    if (anchor) {
      const at = anchorOnOutline(shape, anchorBox, anchor);
      // An end wired from the middle of a shape is meant to share it: it is
      // not one to spread along the outline.
      const middle = centre(shape);
      if (shape.round || at.x !== middle.x || at.y !== middle.y) {
        if (which === 's') p.sHand = true;
        else p.tHand = true;
      }
      return fixed(at);
    }

    let side: Side;
    if (pinnedOnly) {
      // Pinned to the side it was drawn from: that is what pinning means. A
      // link with one end placed by hand is marked pinned too, but its other
      // end was never given a side by anyone — it goes on facing its device.
      const handle = which === 's' ? p.edge.sourceHandle : p.edge.targetHandle;
      side = isSide(handle) ? handle : which === 's' ? 'r' : 'l';
    } else {
      side = p.leaves ? p.leaves : which === 's' ? facingSide(shape, otherShape) : OPPOSITE[facingSide(otherShape, shape)];
    }
    const oc = centre(otherShape);
    const key = side === 't' || side === 'b' ? oc.x : oc.y;
    const groupKey = `${self.id}\u0000${side}`;
    const list = groups.get(groupKey);
    const entry = { p, end: which, key };
    if (list) list.push(entry);
    else groups.set(groupKey, [entry]);
    return null;
  };

  // A cable written into the page more than once is laid out once: the
  // first of its links takes the slot, the track and the route, and the
  // others are given its place at the end. Each laid out for itself, twenty
  // copies of every link were twenty ends for every one, squeezed onto the
  // same side of each device.
  const drawnAs = sameLinks(edges);
  for (const edge of edges) {
    if (drawnAs.has(edge.id)) continue;
    const sNode = byId.get(edge.source);
    const tNode = byId.get(edge.target);
    if (!sNode || !tNode) continue;
    const p: Pending = { edge, data: (edge.data ?? {}) as LinkData, sNode, tNode, s: null, t: null, sHand: false, tHand: false, past: null, leaves: null };
    pastOf(p);
    p.s = resolve(p, 's');
    p.t = resolve(p, 't');
    pending.push(p);
  }

  // Each side's ends, in the order of where they go — and by id among links
  // to the same place, which is the same order at both ends of a parallel
  // pair, so the pair runs side by side instead of crossing. Those that turn
  // to run over the row, or under it, are the outermost on the side they
  // turn to, one within the other: the one that goes farthest has the
  // outermost slot, and of two to the same place the same one at both ends.
  const turns = (p: Pending, end: 's' | 't') => {
    if (!p.leaves) return 0;
    return centre(shapeOf(end === 's' ? p.tNode : p.sNode)).x < centre(shapeOf(end === 's' ? p.sNode : p.tNode)).x ? -1 : 1;
  };
  for (const [groupKey, list] of groups) {
    const side = groupKey.slice(groupKey.lastIndexOf('\u0000') + 1) as Side;
    list.sort((a, b) => {
      const [x, y] = [turns(a.p, a.end), turns(b.p, b.end)];
      if (x !== y) return x - y;
      const byId = a.p.edge.id < b.p.edge.id ? -1 : a.p.edge.id > b.p.edge.id ? 1 : 0;
      return x === 0 ? a.key - b.key || byId : b.key - a.key || x * byId;
    });
    list.forEach(({ p, end }, i) => {
      const shape = shapeOf(end === 's' ? p.sNode : p.tNode);
      const value = endAt(shape, slotPoint(shape, side, i, list.length), side);
      if (end === 's') p.s = value;
      else p.t = value;
    });
  }

  // --- links between the same two devices never share an end ---
  // The automatic ends above already have a slot each. An end placed by hand
  // stays where it was put — unless another link between the same two
  // devices ends on that very point, which would draw the two as one line.
  // Those are set side by side along the device's edge, in the order of
  // their ids at both devices so the pair runs parallel instead of crossing.
  const sameTwo = new Map<string, Pending[]>();
  for (const p of pending) {
    if (p.sNode.id === p.tNode.id || !p.s || !p.t) continue;
    const key = p.sNode.id < p.tNode.id ? `${p.sNode.id}\u0000${p.tNode.id}` : `${p.tNode.id}\u0000${p.sNode.id}`;
    const list = sameTwo.get(key);
    if (list) list.push(p);
    else sameTwo.set(key, [p]);
  }
  for (const list of sameTwo.values()) {
    if (list.length < 2) continue;
    list.sort((a, b) => (a.edge.id < b.edge.id ? -1 : a.edge.id > b.edge.id ? 1 : 0));
    for (const device of [list[0]!.sNode, list[0]!.tNode]) {
      const shape = shapeOf(device);
      const ends = list.map((p) => ({ p, which: (p.sNode.id === device.id ? 's' : 't') as 's' | 't' }));
      const done = new Set<number>();
      for (let i = 0; i < ends.length; i++) {
        if (done.has(i)) continue;
        const first = ends[i]!.p[ends[i]!.which]!;
        const cluster = [i];
        for (let j = i + 1; j < ends.length; j++) {
          const other = ends[j]!.p[ends[j]!.which]!;
          if (!done.has(j) && Math.hypot(other.x - first.x, other.y - first.y) < SLOT_GAP / 2) cluster.push(j);
        }
        if (cluster.length < 2) continue;
        const along = first.side === 't' || first.side === 'b' ? { x: 1, y: 0 } : { x: 0, y: 1 };
        // Over a row they run one within the other, not side by side.
        if (cluster.every((k) => turns(ends[k]!.p, ends[k]!.which) < 0)) cluster.reverse();
        cluster.forEach((index, n) => {
          done.add(index);
          const d = (n - (cluster.length - 1) / 2) * SLOT_GAP;
          const at = { x: first.x + along.x * d, y: first.y + along.y * d };
          const q = isCurved(shape) ? projectToOutline(shape, at) : at;
          const { p, which } = ends[index]!;
          p[which] = endAt(shape, q, first.side);
        });
      }
    }
  }

  // --- ends placed by hand on top of one another are spread ---
  // Twins between the same two devices have been set apart above. Each
  // device's hand-placed ends, in bearing order round it; a run of them
  // closer than a slot's width — links to different devices, placed on one
  // point — is set a slot apart along the outline about where the run was,
  // in the order they were in, and by link id where two are on the very same
  // point.
  const hands = new Map<string, { p: Pending; which: 's' | 't' }[]>();
  for (const p of pending) {
    for (const which of ['s', 't'] as const) {
      if (!(which === 's' ? p.sHand : p.tHand)) continue;
      const id = (which === 's' ? p.sNode : p.tNode).id;
      const list = hands.get(id);
      if (list) list.push({ p, which });
      else hands.set(id, [{ p, which }]);
    }
  }
  for (const list of hands.values()) {
    if (list.length < 2) continue;
    const first = list[0]!;
    const shape = shapeOf(first.which === 's' ? first.p.sNode : first.p.tNode);
    const c = centre(shape);
    const ends = list.map(({ p, which }) => {
      const at = p[which]!;
      return { p, which, at, bearing: Math.atan2(at.y - c.y, at.x - c.x) };
    });
    ends.sort((a, b) => a.bearing - b.bearing || (a.p.edge.id < b.p.edge.id ? -1 : a.p.edge.id > b.p.edge.id ? 1 : 0));
    // Runs of ends each within a slot of the next, the way round included.
    const close = (a: Pt, b: Pt) => Math.hypot(a.x - b.x, a.y - b.y) < SLOT_GAP - 1;
    let start = 0;
    while (start < ends.length - 1 && close(ends[start]!.at, ends[(start + ends.length - 1) % ends.length]!.at)) start++;
    const ordered = [...ends.slice(start), ...ends.slice(0, start)];
    let i = 0;
    while (i < ordered.length) {
      let j = i + 1;
      while (j < ordered.length && close(ordered[j - 1]!.at, ordered[j]!.at)) j++;
      const run = ordered.slice(i, j);
      i = j;
      if (run.length < 2) continue;
      // Along the side the run is on, in screen order: +x along a top or
      // bottom, +y along a left or right — as the slots are.
      const mid = { x: run.reduce((n, e) => n + e.at.x, 0) / run.length, y: run.reduce((n, e) => n + e.at.y, 0) / run.length };
      const side = sideAt(shape, projectToOutline(shape, mid));
      const along = side === 't' || side === 'b' ? { x: 1, y: 0 } : { x: 0, y: 1 };
      const key = (e: (typeof run)[number]) => e.at.x * along.x + e.at.y * along.y;
      run.sort((a, b) => key(a) - key(b) || (a.p.edge.id < b.p.edge.id ? -1 : a.p.edge.id > b.p.edge.id ? 1 : 0));
      const from = projectToOutline(shape, mid);
      run.forEach(({ p, which }, n) => {
        const d = (n - (run.length - 1) / 2) * SLOT_GAP;
        const q = projectToOutline(shape, { x: from.x + along.x * d, y: from.y + along.y * d });
        p[which] = endAt(shape, q, sideAt(shape, q));
      });
    }
  }

  // --- tracks for the orthogonal links whose middle runs share a channel ---
  interface Run {
    p: Pending;
    /** True when the middle run is horizontal (the link flows down or up). */
    horizontal: boolean;
    /** The channel's own centre line, and the room either side of it. */
    centre: number;
    lo: number;
    hi: number;
    /** The transverse coordinate of the end nearer the top (or left), and of
     *  the other. */
    near: number;
    far: number;
    min: number;
    max: number;
    mid: number;
  }
  const runs: Run[] = [];
  const ortho = pending.filter((p) => ORTHO.has(p.data.pathType ?? 'smoothstep') && !(p.data.waypoints?.length));
  for (const p of ortho) {
    const s = p.s!;
    const t = p.t!;
    if (s.side !== OPPOSITE[t.side]) continue;
    const horizontal = s.side === 't' || s.side === 'b';
    const main = horizontal ? 'y' : 'x';
    const cross = horizontal ? 'x' : 'y';
    const sd = DIR[s.side][main];
    // Facing each other with room for both stubs; anything else loops round
    // and has no shared channel to take a track in.
    if ((t[main] - s[main]) * sd < 2 * STUB + 4) continue;
    if (Math.abs(s[cross] - t[cross]) < 0.5) continue; // a straight drop has no middle run
    const a = extreme(shapeOf(p.sNode), s.side);
    const b = extreme(shapeOf(p.tNode), t.side);
    const sFirst = s[main] < t[main];
    runs.push({
      p,
      horizontal,
      centre: (a + b) / 2,
      min: Math.min(s[main], t[main]) + STUB,
      max: Math.max(s[main], t[main]) - STUB,
      lo: Math.min(s[cross], t[cross]),
      hi: Math.max(s[cross], t[cross]),
      near: sFirst ? s[cross] : t[cross],
      far: sFirst ? t[cross] : s[cross],
      mid: (a + b) / 2,
    });
  }
  for (const horizontal of [true, false]) {
    const set = runs.filter((r) => r.horizontal === horizontal).sort((a, b) => a.centre - b.centre);
    // A channel: runs whose centre lines are within a track's reach of the next.
    let i = 0;
    while (i < set.length) {
      let j = i + 1;
      while (j < set.length && set[j]!.centre - set[j - 1]!.centre <= TRACK_GAP * 1.6) j++;
      assignTracks(set.slice(i, j));
      i = j;
    }
  }

  // --- links over or under what stands between two devices of a row ---
  // Each over the highest of what is between, the longer ones over the
  // shorter where they would lie on one another.
  const pasts = pending.flatMap((p) => (p.past && !p.data.waypoints?.length ? [{ p, past: p.past, lo: Math.min(p.s!.x, p.t!.x), hi: Math.max(p.s!.x, p.t!.x), at: 0 }] : []));
  if (pasts.length > 0) {
    pasts.sort((a, b) => a.hi - a.lo - (b.hi - b.lo) || (a.p.edge.id < b.p.edge.id ? -1 : 1));
    // By how far along it reaches, each line of each height.
    const lines = new Map<number, [number, number][]>();
    for (const l of pasts) {
      const out = l.past.side === 't' ? -1 : 1;
      let lane = 0;
      let taken: [number, number][] = [];
      for (; lane < PAST_LANES; lane += 1) {
        const key = Math.round(l.past.at) + out * lane * TRACK_GAP;
        taken = lines.get(key) ?? [];
        lines.set(key, taken);
        if (taken.length < 64 && taken.every(([lo, hi]) => hi <= l.lo || lo >= l.hi)) break;
      }
      if (lane === PAST_LANES) lane = 0;
      else taken.push([l.lo, l.hi]);
      l.at = l.past.at + out * lane * TRACK_GAP;
    }
  }
  const pastPoints = new Map(pasts.map(({ p, past, at }) => {
    const s = p.s!;
    const t = p.t!;
    if (ORTHO.has(p.data.pathType ?? 'smoothstep')) return [p, [{ x: s.x, y: s.y }, { x: s.x, y: at }, { x: t.x, y: at }, { x: t.x, y: t.y }]] as const;
    // On a slant or a bend it is up to that height before it is at the first
    // thing it passes.
    const to = Math.sign(t.x - s.x);
    const [first, last] = to > 0 ? [past.from - s.x, t.x - past.to] : [s.x - past.to, past.from - t.x];
    const ramp = (room: number) => Math.min(PAST_RAMP, Math.max(4, room - 2), Math.abs(t.x - s.x) / 2);
    return [p, [{ x: s.x, y: s.y }, { x: s.x + to * ramp(first), y: at }, { x: t.x - to * ramp(last), y: at }, { x: t.x, y: t.y }]] as const;
  }));

  // --- the result ---
  const out = new Map<string, LinkLayout>();
  let grid: ObstacleGrid | null = null;
  let rects: Rect[] = [];
  const rectOf = new Map<string, Rect>();
  const pairs = new Map<string, string[]>();
  const moved: Rect[] = [];
  const midOf = new Map<Pending, number>();
  for (const r of runs) midOf.set(r.p, r.mid);
  // The ways this pass leaves to be found later: links drawn plain, then
  // links drawn with the way they had.
  const waitingPlain: WaitingRoute[] = [];
  const waitingKept: WaitingRoute[] = [];
  if (opts.routes) opts.routes.waiting = [];

  for (const p of pending) {
    const s = p.s!;
    const t = p.t!;
    const kind = p.data.pathType ?? 'smoothstep';
    let points: Pt[] | null = null;
    const over = pastPoints.get(p);
    if (over) {
      const sShape = shapeOf(p.sNode);
      const tShape = shapeOf(p.tNode);
      out.set(p.edge.id, { s, t, points: over.map((q) => ({ x: round2(q.x), y: round2(q.y) })), past: true, sBottom: sShape.y + sShape.h, tBottom: tShape.y + tShape.h });
      continue;
    }
    if (ORTHO.has(kind) && !(p.data.waypoints?.length)) {
      points = orthoPoints(s, t, { mid: midOf.get(p) ?? null });
      if ((kind === 'auto' || kind === 'avoid') && opts.obstacles) {
        if (!grid) {
          rects = opts.obstacles();
          grid = new ObstacleGrid(rects);
          // The page's own devices, to know which two a link belongs to.
          const byPlace = new Map<string, Rect>();
          for (const r of rects) byPlace.set(`${r.x},${r.y},${r.w},${r.h}`, r);
          for (const n of nodes) {
            const sh = shapeOf(n);
            const hit = byPlace.get(`${sh.x},${sh.y},${sh.w},${sh.h}`);
            if (hit) rectOf.set(n.id, hit);
          }
          for (const e of edges) {
            if (drawnAs.has(e.id)) continue;
            const key = e.source < e.target ? `${e.source}\u0000${e.target}` : `${e.target}\u0000${e.source}`;
            const list = pairs.get(key);
            if (list) list.push(e.id);
            else pairs.set(key, [e.id]);
          }
          for (const list of pairs.values()) list.sort();
          // The devices that are somewhere they were not last time, old place
          // and new: a route near either may no longer be the best one.
          if (opts.routes) {
            const now = new Set<string>();
            for (const r of rects) now.add(`${r.x},${r.y},${r.w},${r.h}`);
            const boxOf = (key: string): Rect => {
              const [x, y, w, h] = key.split(',').map(Number) as [number, number, number, number];
              return { x, y, w, h };
            };
            for (const key of now) if (!opts.routes.placed.has(key)) moved.push(boxOf(key));
            for (const key of opts.routes.placed) if (!now.has(key)) moved.push(boxOf(key));
            opts.routes.placed = now;
            opts.routes.rects = rects;
          }
        }
        const pairKey = p.edge.source < p.edge.target ? `${p.edge.source}\u0000${p.edge.target}` : `${p.edge.target}\u0000${p.edge.source}`;
        const siblings = pairs.get(pairKey) ?? [p.edge.id];
        const lane = (siblings.indexOf(p.edge.id) - (siblings.length - 1) / 2) * TRACK_GAP;
        const routeKey = `${s.x},${s.y},${s.side}|${t.x},${t.y},${t.side}|${lane}|${points.map((q) => `${q.x},${q.y}`).join(' ')}`;
        const had = opts.routes?.routes.get(p.edge.id);
        const kept = had && had.key === routeKey ? had : undefined;
        if (kept && !kept.stale && moved.some((m) => m.x < kept.x2 && m.x + m.w > kept.x1 && m.y < kept.y2 && m.y + m.h > kept.y1)) kept.stale = true;
        if (kept && !kept.stale) {
          out.set(p.edge.id, { s, t, points: kept.points, sBottom: shapeOf(p.sNode).y + shapeOf(p.sNode).h, tBottom: shapeOf(p.tNode).y + shapeOf(p.tNode).h });
          continue;
        }
        // A link is never in the way of its own two devices: its stubs lead
        // out of them, and the simple route is square to both.
        const own = new Set<Rect>();
        const a = rectOf.get(p.sNode.id);
        const b = rectOf.get(p.tNode.id);
        if (a) own.add(a);
        if (b) own.add(b);
        let blocked = false;
        for (let i = 1; i < points.length && !blocked; i++) blocked = grid.blocked(points[i - 1]!, points[i]!, own);
        if (blocked && opts.routes && opts.search && !opts.search()) {
          // No time to look for its way now: drawn with the one it had,
          // or from end to end, until its turn comes.
          const plain = points.map((q) => ({ x: round2(q.x), y: round2(q.y) }));
          (kept ? waitingKept : waitingPlain).push({ id: p.edge.id, s, t, lane, key: routeKey, plain });
          if (!kept) opts.routes.routes.delete(p.edge.id);
          out.set(p.edge.id, { s, t, points: kept ? kept.points : plain, sBottom: shapeOf(p.sNode).y + shapeOf(p.sNode).h, tBottom: shapeOf(p.tNode).y + shapeOf(p.tNode).h });
          continue;
        }
        if (blocked) {
          const route = routeAround(s, ROUTE_SIDE[s.side], t, ROUTE_SIDE[t.side], rects);
          if (route) points = laneOffsetSquare(route, lane);
        }
        points = points.map((q) => ({ x: round2(q.x), y: round2(q.y) }));
        if (opts.routes) keepRoute(opts.routes, p.edge.id, routeKey, points);
      } else {
        points = points.map((q) => ({ x: round2(q.x), y: round2(q.y) }));
      }
    }
    const sShape = shapeOf(p.sNode);
    const tShape = shapeOf(p.tNode);
    out.set(p.edge.id, { s, t, points, sBottom: sShape.y + sShape.h, tBottom: tShape.y + tShape.h });
  }
  if (drawnAs.size > 0) {
    const drawnWith = new Map<string, string[]>();
    for (const edge of edges) {
      const as = drawnAs.get(edge.id);
      const lead = as && out.get(as.lead);
      if (!as || !lead) continue;
      out.set(
        edge.id,
        as.flipped
          ? { s: lead.t, t: lead.s, points: lead.points ? [...lead.points].reverse() : null, ...(lead.past ? { past: true as const } : {}), sBottom: lead.tBottom, tBottom: lead.sBottom, under: as.lead }
          : { s: lead.s, t: lead.t, points: lead.points, ...(lead.past ? { past: true as const } : {}), sBottom: lead.sBottom, tBottom: lead.tBottom, under: as.lead },
      );
      const list = drawnWith.get(as.lead);
      if (list) list.push(edge.id);
      else drawnWith.set(as.lead, [edge.id]);
    }
    for (const [id, same] of drawnWith) out.set(id, { ...out.get(id)!, same });
  }
  if (opts.routes && (waitingPlain.length || waitingKept.length)) opts.routes.waiting = [...waitingPlain, ...waitingKept];
  return out;

  /** Gives each run in one channel its own track, in an order that keeps a
   *  link from crossing a neighbour it has no need to cross. */
  function assignTracks(channel: Run[]): void {
    if (channel.length === 0) return;
    // Runs that do not overlap along the channel can share a line; only a
    // cluster of overlapping ones has to be told apart.
    const sorted = [...channel].sort((a, b) => a.lo - b.lo);
    let start = 0;
    let reach = sorted[0]!.hi;
    for (let k = 1; k <= sorted.length; k++) {
      if (k < sorted.length && sorted[k]!.lo < reach) {
        reach = Math.max(reach, sorted[k]!.hi);
        continue;
      }
      spread(sorted.slice(start, k));
      start = k;
      if (k < sorted.length) reach = sorted[k]!.hi;
    }
  }

  function spread(cluster: Run[]): void {
    const n = cluster.length;
    if (n === 1) {
      const r = cluster[0]!;
      r.mid = Math.min(r.max, Math.max(r.min, r.centre));
      return;
    }
    // A run should be nearer the top than another whose line its upper end
    // would otherwise have to cross, and further than one its lower end
    // would. Counted pairwise; cheap at the sizes a channel reaches, and
    // skipped (plain order) where it would not be.
    const depth = new Map<Run, number>();
    for (const r of cluster) depth.set(r, 0);
    if (n <= 64) {
      for (const a of cluster) {
        for (const b of cluster) {
          if (a === b) continue;
          if (a.near > b.lo && a.near < b.hi) depth.set(a, depth.get(a)! - 1);
          if (a.far > b.lo && a.far < b.hi) depth.set(a, depth.get(a)! + 1);
        }
      }
    }
    const order = [...cluster].sort(
      (a, b) =>
        depth.get(a)! - depth.get(b)! ||
        a.near - b.near ||
        (a.p.edge.id < b.p.edge.id ? -1 : a.p.edge.id > b.p.edge.id ? 1 : 0),
    );
    // The middle of the channel is the median of its runs' own centre lines,
    // not their mean: one device being dragged up or down then moves its own
    // links and leaves every other run in the channel exactly where it was.
    const centres = cluster.map((r) => r.centre).sort((a, b) => a - b);
    const mid = n % 2 ? centres[(n - 1) / 2]! : (centres[n / 2 - 1]! + centres[n / 2]!) / 2;
    const lo = Math.max(...cluster.map((r) => r.min));
    const hi = Math.min(...cluster.map((r) => r.max));
    const room = Math.max(0, hi - lo);
    const gap = Math.min(TRACK_GAP, room / (n - 1));
    const first = Math.min(Math.max(mid - (gap * (n - 1)) / 2, lo), Math.max(lo, hi - gap * (n - 1)));
    order.forEach((r, k) => {
      r.mid = Math.min(r.max, Math.max(r.min, first + k * gap));
    });
  }
}

/** A link's way, kept with the area in which a device moving may change it. */
function keepRoute(routes: RouteCache, id: string, key: string, points: Pt[]): void {
  let x1 = Infinity;
  let y1 = Infinity;
  let x2 = -Infinity;
  let y2 = -Infinity;
  for (const q of points) {
    x1 = Math.min(x1, q.x);
    y1 = Math.min(y1, q.y);
    x2 = Math.max(x2, q.x);
    y2 = Math.max(y2, q.y);
  }
  routes.routes.set(id, { key, points, x1: x1 - ROUTE_REACH, y1: y1 - ROUTE_REACH, x2: x2 + ROUTE_REACH, y2: y2 + ROUTE_REACH });
}

/**
 * The layout of a pass with some of the ways it left waiting found: one,
 * and then another for as long as `more` says there is time. Each is the
 * way the pass itself would have found, kept in `routes` as if it had; a
 * cable's copies are drawn as it. `null` when nothing was waiting. Every
 * entry that did not change is the object it was.
 */
export function routeWaiting(routes: RouteCache, layout: ReadonlyMap<string, LinkLayout>, more: () => boolean): Map<string, LinkLayout> | null {
  if (routes.waiting.length === 0) return null;
  const out = new Map(layout);
  let taken = 0;
  while (taken < routes.waiting.length && (taken === 0 || more())) {
    const job = routes.waiting[taken++]!;
    const was = out.get(job.id);
    // Not the pass this link was left waiting by: the next pass asks again.
    if (!was || was.s !== job.s || was.t !== job.t) continue;
    const found = routeAround(job.s, ROUTE_SIDE[job.s.side], job.t, ROUTE_SIDE[job.t.side], routes.rects);
    const points = found ? laneOffsetSquare(found, job.lane).map((q) => ({ x: round2(q.x), y: round2(q.y) })) : job.plain;
    keepRoute(routes, job.id, job.key, points);
    out.set(job.id, { ...was, points });
    for (const id of was.same ?? []) {
      const copy = out.get(id);
      if (copy) out.set(id, { ...copy, points: copy.s === was.s ? points : [...points].reverse() });
    }
  }
  routes.waiting = routes.waiting.slice(taken);
  return out;
}

/** Whether two layouts are the same link drawn in the same place — so a link
 *  that did not move keeps the object it had and does not re-render. */
export function sameLayout(a: LinkLayout | undefined, b: LinkLayout | undefined): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  if (a.s.x !== b.s.x || a.s.y !== b.s.y || a.s.side !== b.s.side) return false;
  if (a.t.x !== b.t.x || a.t.y !== b.t.y || a.t.side !== b.t.side) return false;
  if (a.s.n?.x !== b.s.n?.x || a.s.n?.y !== b.s.n?.y || a.t.n?.x !== b.t.n?.x || a.t.n?.y !== b.t.n?.y) return false;
  if (a.sBottom !== b.sBottom || a.tBottom !== b.tBottom) return false;
  if (a.under !== b.under || a.past !== b.past) return false;
  if (a.same !== b.same && (a.same?.length !== b.same?.length || a.same!.some((id, i) => id !== b.same![i]))) return false;
  if (a.points === null || b.points === null) return a.points === b.points;
  if (a.points.length !== b.points.length) return false;
  for (let i = 0; i < a.points.length; i++) {
    if (a.points[i]!.x !== b.points[i]!.x || a.points[i]!.y !== b.points[i]!.y) return false;
  }
  return true;
}

/**
 * A node's outline on the canvas: the ring for a device drawn as a glyph; the
 * drawn outline of a circle, a diamond, a rounded box or a cloud; the box for
 * everything else — a card, a note, a section, a rectangle.
 */
/**
 * The page laid out again after some of its devices moved, for a frame of a
 * drag: the links with an end on a moved device are worked out afresh, among
 * every link at the devices they meet, so each takes its slot at both ends as
 * a full pass would place it; every other link keeps its entry from `base`,
 * the same object, with its slot and its channel track as they were. A link's
 * track in a channel it shares waits for the full pass on release, and so
 * does every way round a device: a routed link that moves is drawn from end
 * to end, and one a device was moved into keeps the way it had.
 *
 * `base` is a full pass (`layoutLinks`) over the page before the move; the
 * links are the same. Where the devices are not the same ones, it is a full
 * pass.
 */
export function layoutLinksAfterMove(
  base: { nodes: readonly LayoutNode[]; layout: ReadonlyMap<string, LinkLayout> },
  nodes: readonly LayoutNode[],
  edges: readonly LayoutEdge[],
  opts: LayoutOptions,
): Map<string, LinkLayout> {
  const full = () => layoutLinks(nodes, edges, opts);
  if (base.nodes.length !== nodes.length) return full();
  const before = new Map<string, LayoutNode>();
  for (const n of base.nodes) before.set(n.id, n);
  const moved = new Set<string>();
  for (const n of nodes) {
    const was = before.get(n.id);
    if (!was) return full();
    if (was === n) continue;
    const a = opts.shapeOf(was);
    const b = opts.shapeOf(n);
    if (a.x !== b.x || a.y !== b.y || a.w !== b.w || a.h !== b.h || a.round !== b.round || a.outline !== b.outline) moved.add(n.id);
  }
  const out = new Map(base.layout);
  if (moved.size === 0) return out;
  // The devices the moved links meet: every link at one of them is laid out
  // with them, so the slots along each of their sides are the whole side's.
  const touched = new Set<string>();
  for (const e of edges) {
    if (moved.has(e.source) || moved.has(e.target)) {
      touched.add(e.source);
      touched.add(e.target);
    }
  }
  const around = edges.filter((e) => touched.has(e.source) || touched.has(e.target));
  // Without the caller's route cache: it remembers where every device was,
  // and the full pass on release has to find all that moved since it. And
  // without the obstacles: a routed link is drawn from end to end while it
  // moves, and its way round is looked for once it has been let go. The
  // search was most of a frame where many links are routed.
  const fresh = layoutLinks(nodes, around, { ...opts, routes: undefined, obstacles: undefined, search: undefined });
  for (const e of around) {
    if (!moved.has(e.source) && !moved.has(e.target)) continue;
    const lay = fresh.get(e.id);
    if (lay) out.set(e.id, lay);
    else out.delete(e.id);
  }
  return out;
}

/**
 * The page laid out in full after a drop, from the links near what moved
 * alone; `null` where that cannot be the full pass's answer, and the full
 * pass has to be made.
 *
 * A device that moved changes its own links, and through the sides and
 * slots they take, the other links of the devices they reach. Nothing
 * further: a link's end at a device is placed among that device's links by
 * where their other ends' devices stand. So the links at the moved devices
 * and at their neighbours are laid out again, among every link of every
 * device those reach, and every other link keeps its entry from `base`. On
 * a page of thousands a full pass after every drop was most of what the
 * drop cost.
 *
 * One thing reaches further and is taken in: a link along a row that a moved
 * device came into or left, which goes past what stands there. Two more send
 * the page to the full pass: a square link near the move, whose track is its
 * whole channel's, and a routed link anywhere, which a moved device may now
 * stand in the way of. So does a device that changed in more than its place.
 *
 * `base` is a full pass over the page before the move, with the same links.
 */
export function layoutLinksAfterDrop(
  base: { nodes: readonly LayoutNode[]; layout: ReadonlyMap<string, LinkLayout> },
  nodes: readonly LayoutNode[],
  edges: readonly LayoutEdge[],
  opts: LayoutOptions,
): Map<string, LinkLayout> | null {
  if (base.nodes.length !== nodes.length) return null;
  const before = new Map<string, LayoutNode>();
  for (const n of base.nodes) before.set(n.id, n);
  const moved = new Set<string>();
  for (const n of nodes) {
    const was = before.get(n.id);
    if (!was) return null;
    if (was === n) continue;
    if (was.type !== n.type || (was.data !== n.data && !sameDetailsForLayout(was.data, n.data))) return null;
    const a = opts.shapeOf(was);
    const b = opts.shapeOf(n);
    if (a.round !== b.round || a.outline !== b.outline) return null;
    if (a.x !== b.x || a.y !== b.y || a.w !== b.w || a.h !== b.h) moved.add(n.id);
  }
  const out = new Map(base.layout);
  if (moved.size === 0) return out;
  const kindOf = (e: LayoutEdge) => {
    const data = (e.data ?? {}) as LinkData;
    return data.waypoints?.length ? null : (data.pathType ?? 'smoothstep');
  };
  // The devices the moved links meet, and the links at any of them.
  const touched = new Set<string>();
  for (const e of edges) {
    if (opts.obstacles) {
      const kind = kindOf(e);
      if (kind === 'auto' || kind === 'avoid') return null;
    }
    if (moved.has(e.source) || moved.has(e.target)) {
      touched.add(e.source);
      touched.add(e.target);
    }
  }
  // And a link along a row that one of the moved devices stood in or stands
  // in now, whoever's the link is, with every other that goes past something:
  // those that would lie on one another are set one over the other.
  const stood = nodes.flatMap((n) => (moved.has(n.id) ? [opts.shapeOf(before.get(n.id)!), opts.shapeOf(n)] : []));
  const inRow = edges.filter((e) => {
    const lay = base.layout.get(e.id);
    return lay && !lay.past && isLevel(lay) && stood.some((m) => overRow(lay, m));
  });
  const passing = edges.filter((e) => base.layout.get(e.id)?.past);
  for (const e of [...inRow, ...passing]) {
    touched.add(e.source);
    touched.add(e.target);
  }
  const around: LayoutEdge[] = [];
  // Every device those links reach: a link's end is placed among all the
  // links of its device, so all of them are in the pass.
  const reached = new Set<string>(touched);
  for (const e of edges) {
    if (!touched.has(e.source) && !touched.has(e.target)) continue;
    const kind = kindOf(e);
    if (kind !== null && ORTHO.has(kind)) return null;
    around.push(e);
    reached.add(e.source);
    reached.add(e.target);
  }
  const among = edges.filter((e) => reached.has(e.source) || reached.has(e.target));
  const fresh = layoutLinks(nodes, among, { ...opts, routes: undefined, obstacles: undefined, search: undefined });
  for (const e of around) {
    const lay = fresh.get(e.id);
    if (!lay) out.delete(e.id);
    else if (!sameLayout(out.get(e.id), lay)) out.set(e.id, lay);
  }
  return out;
}

const isLevel = (lay: LinkLayout) => (lay.s.side === 'l' && lay.t.side === 'r') || (lay.s.side === 'r' && lay.t.side === 'l');

/** Whether a device stands, or stood, near enough the row a link runs along
 *  to say how it goes past what is in it. */
function overRow(lay: LinkLayout, m: Shape): boolean {
  const ys = [lay.s.y, lay.t.y, ...(lay.points ?? []).map((p) => p.y)];
  return m.x < Math.max(lay.s.x, lay.t.x) && m.x + m.w > Math.min(lay.s.x, lay.t.x)
    && m.y < Math.max(...ys) + ROW_REACH && m.y + m.h > Math.min(...ys) - ROW_REACH;
}

/** One pass of the canvas's link layout, and what the next pass needs of it. */
export interface LayoutPass<N extends LayoutNode = LayoutNode, E extends LayoutEdge = LayoutEdge> {
  nodes: readonly N[];
  edges: readonly E[];
  nodeStyle: string;
  /** The nodes that were drawn (`LayoutOptions.drawn`). */
  drawn?: ReadonlySet<string>;
  layout: Map<string, LinkLayout>;
  /** The last full pass, which a drag's frames are laid out against. */
  full: { nodes: readonly N[]; layout: Map<string, LinkLayout> };
  /** Laid out against `full` rather than in full: during a drag, or for its
   *  drop, which `dropped` says; the pass after a drop is a full one. */
  frozen: boolean;
  dropped: boolean;
}

/**
 * The canvas's next link layout from its last one.
 *
 * - A change of selection alone keeps the layout as it is, and so does a
 *   change to a device's details that the layout does not read: its name
 *   being typed laid every link out again at every key.
 * - A frame of a drag lays out only the links with an end on what it moves
 *   (`layoutLinksAfterMove`), against the last full pass.
 * - The drop is drawn the same way, so the frame that lets go is not also the
 *   one that lays out every link; the pass after it, asked for once the drop
 *   is on screen, is a full one, made from the links near the drop where
 *   that gives the same answer (`layoutLinksAfterDrop`).
 * - Anything else is a full pass: a filter set or a branch folded as well,
 *   since a link goes past only what is drawn.
 */
export function nextLayoutPass<N extends LayoutNode, E extends LayoutEdge>(
  was: LayoutPass<N, E> | null,
  nodes: readonly N[],
  edges: readonly E[],
  nodeStyle: string,
  dragging: boolean,
  opts: LayoutOptions,
): LayoutPass<N, E> {
  const alike = was !== null && was.nodeStyle === nodeStyle && was.drawn === opts.drawn;
  if (alike && !(was.frozen && !dragging) && sameButSelection(was.nodes, nodes, sameDetailsForLayout) && sameButSelection(was.edges, edges)) {
    return { ...was, nodes, edges };
  }
  const against = alike && was.edges === edges ? was : null;
  if (against && (dragging || (against.frozen && !against.dropped))) {
    return { ...against, nodes, layout: layoutLinksAfterMove(against.full, nodes, edges, opts), frozen: true, dropped: !dragging };
  }
  // The pass after a drop: from the links near what moved where that is
  // the whole answer, and in full where it is not.
  const layout = (against?.dropped ? layoutLinksAfterDrop(against.full, nodes, edges, opts) : null) ?? layoutLinks(nodes, edges, opts);
  return { nodes, edges, nodeStyle, drawn: opts.drawn, layout, full: { nodes, layout }, frozen: false, dropped: false };
}

/**
 * A pass with some of the ways it left waiting found (`routeWaiting`), for
 * the canvas to draw between frames until none waits. A pass drawn against
 * an earlier one, a drag's frame or its drop, is left as it is: the full
 * pass after the drop says anew what waits.
 */
export function nextRoutes<N extends LayoutNode, E extends LayoutEdge>(pass: LayoutPass<N, E>, routes: RouteCache, more: () => boolean): LayoutPass<N, E> {
  if (pass.frozen) return pass;
  const layout = routeWaiting(routes, pass.layout, more);
  return layout ? { ...pass, layout, full: { nodes: pass.full.nodes, layout } } : pass;
}

export function canvasShapeOf(nodeStyle: 'glyph' | 'card'): (n: LayoutNode) => Shape {
  return (n) => {
    const type = n.type === 'device' ? (n.data as DeviceNodeData | undefined)?.deviceType : undefined;
    const round = nodeStyle === 'glyph' && n.type === 'device' && !SHAPE_DEVICE_TYPES.has(type as string);
    const outline = round ? 'box' : outlineOf(type);
    return {
      x: n.position.x,
      y: n.position.y,
      w: n.width ?? n.measured?.width ?? 176,
      h: n.height ?? n.measured?.height ?? 96,
      round,
      ...(outline === 'box' ? {} : { outline }),
    };
  };
}

/**
 * Where a link end dragged to `p` lands on a ring — or on any outline: the
 * point of it on the bearing from the device's centre, eased onto the nearest
 * eighth of a turn when it is within a few degrees of one — so the top, the
 * sides and the diagonals are easy to hit exactly and every other angle is
 * still there.
 */
export function ringSnap(s: Shape, p: Pt): Pt {
  const c = centre(s);
  const { rx, ry } = s.round ? radii(s) : { rx: s.w / 2, ry: s.h / 2 };
  if (p.x === c.x && p.y === c.y) return s.round ? { x: c.x + rx, y: c.y } : projectToOutline(s, p);
  let a = Math.atan2((p.y - c.y) / ry, (p.x - c.x) / rx);
  const eighth = Math.PI / 4;
  const nearest = Math.round(a / eighth) * eighth;
  if (Math.abs(a - nearest) < (5 * Math.PI) / 180) a = nearest;
  if (!s.round) return projectToOutline(s, { x: c.x + Math.cos(a) * rx, y: c.y + Math.sin(a) * ry });
  return { x: c.x + Math.cos(a) * rx, y: c.y + Math.sin(a) * ry };
}
