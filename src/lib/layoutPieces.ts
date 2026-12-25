/**
 * What Arrange by layer and Hub and spoke share once a network's structure
 * is known: what a layout is given and gives back, keeping what is placed
 * clear of what must not move, and the figure a ring is drawn as.
 */
import { footprintBox, labelBox, type Footprint } from './layoutFootprint';
import type { Unit, UnitDevice, UnitLink } from './layoutUnits';

export interface Point {
  x: number;
  y: number;
}

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** One device a layout is given. */
export interface LayoutDevice extends UnitDevice {
  foot: Footprint;
  /** Where it stands now. A layout reads this only of a device that stays. */
  x: number;
  y: number;
  /** Locked, or put where it is by hand: it stays, and still takes part in
   *  deciding what is above what. */
  fixed: boolean;
}

/** Devices laid out together and apart from the rest: a section, a site,
 *  or what belongs to neither. */
export interface LayoutBlock {
  ids: string[];
  /** For a section: the room its frame keeps round its devices. */
  pad?: { left: number; right: number; top: number; bottom: number };
}

export interface LayoutScope {
  devices: LayoutDevice[];
  /** Links between the scope's devices; any other is ignored. */
  links: UnitLink[];
  /** In the order they stand side by side. Every device is in one. */
  blocks: LayoutBlock[];
  /** Where the top-left of what is placed goes; `inPlace` for where the
   *  top-left of the same devices is now. */
  origin: Point | 'inPlace';
  /** What nothing may be put on: devices outside the scope, and sections
   *  that keep their frame. */
  obstacles: Rect[];
  /** A discovery's seed. */
  root?: string;
  /** How the page draws its devices: symbols where nothing is said. */
  nodeStyle?: 'glyph' | 'card';
}

export interface LayoutResult {
  /** Every device the layout placed, in whole pixels. A device that stays
   *  is not in it. */
  positions: Map<string, Point>;
  /** The unit each device belongs to, by the unit's name. */
  unitOf: Map<string, string>;
  /** The unit each device hangs off and stands with: the head whose grid
   *  or pendants it is in, or the unit it is on the next ring out from.
   *  For a device that stays, where it would stand were it free. */
  owner: Map<string, string>;
  /** Which block each device was laid out in. */
  blockOf: Map<string, number>;
  /** How many tiers the scope has. */
  tiers: number;
}

/** The step between one tier and the next: a symbol and the drop under it. */
export const TIER_STEP = 236;

const overlap = (a: Rect, b: Rect) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

/** Whether the line from p to q passes through the box. */
export function segmentHits(px: number, py: number, qx: number, qy: number, r: Rect): boolean {
  const dx = qx - px;
  const dy = qy - py;
  let t0 = 0;
  let t1 = 1;
  const edges: [number, number][] = [[-dx, px - r.x], [dx, r.x + r.w - px], [-dy, py - r.y], [dy, r.y + r.h - py]];
  for (const [p, q] of edges) {
    if (Math.abs(p) < 1e-12) {
      if (q < 0) return false;
      continue;
    }
    const t = q / p;
    if (p < 0) {
      if (t > t1) return false;
      if (t > t0) t0 = t;
    } else {
      if (t < t0) return false;
      if (t < t1) t1 = t;
    }
  }
  return t1 - t0 > 1e-9;
}

/** Boxes kept where they can be asked "does anything stand here". */
export class Ground {
  private readonly cells = new Map<number, Rect[]>();
  private static readonly SIDE = 512;
  private static readonly SPAN = 1 << 20;
  right = -Infinity;
  left = Infinity;
  top = Infinity;
  bottom = -Infinity;
  count = 0;

  add(r: Rect): void {
    this.count += 1;
    if (r.x + r.w > this.right) this.right = r.x + r.w;
    if (r.x < this.left) this.left = r.x;
    if (r.y < this.top) this.top = r.y;
    if (r.y + r.h > this.bottom) this.bottom = r.y + r.h;
    const { SIDE, SPAN } = Ground;
    for (let cx = Math.floor(r.x / SIDE); cx <= Math.floor((r.x + r.w) / SIDE); cx += 1) {
      for (let cy = Math.floor(r.y / SIDE); cy <= Math.floor((r.y + r.h) / SIDE); cy += 1) {
        const k = cx * SPAN + cy;
        const list = this.cells.get(k);
        if (list) list.push(r);
        else this.cells.set(k, [r]);
      }
    }
  }

  hits(r: Rect): boolean {
    if (this.count === 0) return false;
    const { SIDE, SPAN } = Ground;
    for (let cx = Math.floor(r.x / SIDE); cx <= Math.floor((r.x + r.w) / SIDE); cx += 1) {
      for (let cy = Math.floor(r.y / SIDE); cy <= Math.floor((r.y + r.h) / SIDE); cy += 1) {
        const list = this.cells.get(cx * SPAN + cy);
        if (!list) continue;
        for (const o of list) if (overlap(r, o)) return true;
      }
    }
    return false;
  }
}

/** The clear space kept between a placed piece and what it must not meet. */
export const PIECE_CLEAR = 48;
const STEP = 48;
const STEPS = 40;
const BAND = 137;
const BANDS = 20;

/** How much further a place a row lower counts than one as far along:
 *  a piece keeps its level while there is room for it near by. */
const DOWN = 4;
/** Every place a piece is tried in, nearest first. */
const NEAR: readonly Point[] = (() => {
  const out: Point[] = [];
  for (let band = 0; band <= BANDS; band += 1) {
    for (let s = -STEPS; s <= STEPS; s += 1) if (band || s) out.push({ x: s * STEP, y: band * BAND });
  }
  return out.sort((a, b) => Math.abs(a.x) + DOWN * a.y - (Math.abs(b.x) + DOWN * b.y) || a.y - b.y || b.x - a.x);
})();

/**
 * Where a piece goes so that it meets nothing on the ground: where it was
 * asked for if that is clear; else the nearest clear place of forty steps
 * either way along and twenty bands down; and failing all of that, to the
 * right of everything.
 *
 * `boxes` are the piece's footprints where it was asked for. The answer is
 * how far to move them. `larger` is how much making the drawing larger
 * counts against a place: as much as the distance to it, unless the
 * layout would sooner have a wider page than a piece off its level.
 */
export function clearOf(boxes: readonly Rect[], ground: Ground, larger = 1): Point {
  if (ground.count === 0 || boxes.length === 0) return { x: 0, y: 0 };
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
  const around = { x: x1 - PIECE_CLEAR, y: y1 - PIECE_CLEAR, w: x2 - x1 + 2 * PIECE_CLEAR, h: y2 - y1 + 2 * PIECE_CLEAR };
  const meets = (dx: number, dy: number) => {
    if (!ground.hits({ x: around.x + dx, y: around.y + dy, w: around.w, h: around.h })) return false;
    for (const b of boxes) {
      if (ground.hits({ x: b.x + dx - PIECE_CLEAR, y: b.y + dy - PIECE_CLEAR, w: b.w + 2 * PIECE_CLEAR, h: b.h + 2 * PIECE_CLEAR })) return true;
    }
    return false;
  };
  if (!meets(0, 0)) return { x: 0, y: 0 };
  // The nearest clear place, where down counts for more than along, and
  // what it would add to the size of the drawing counts as distance too;
  // of two as near, the one on the right.
  const grows = (at: Point) => Math.max(0, ground.left - (x1 + at.x)) + Math.max(0, x2 + at.x - ground.right)
    + Math.max(0, ground.top - (y1 + at.y)) + Math.max(0, y2 + at.y - ground.bottom);
  let best: Point | null = null;
  let least = Infinity;
  for (const at of NEAR) {
    const far = Math.abs(at.x) + DOWN * at.y;
    if (far >= least) break;
    if (meets(at.x, at.y)) continue;
    const cost = far + larger * grows(at);
    if (cost < least) {
      least = cost;
      best = at;
    }
  }
  return best ?? { x: Math.ceil(ground.right + 160 - x1), y: 0 };
}

/**
 * A pair, or a cluster, with a member that stays: where its other members
 * go, beside the ones that stay and level with them, on the right where
 * there is room and otherwise on the left; and where neither side is clear,
 * the nearest clear place. What is placed is added to the ground.
 */
export function besideWhatStays(
  members: readonly string[],
  stays: (id: string) => boolean,
  where: (id: string) => Point,
  foot: (id: string) => Footprint,
  ground: Ground,
): Map<string, Point> {
  const out = new Map<string, Point>();
  const fixed = members.filter(stays);
  if (fixed.length === 0 || fixed.length === members.length) return out;
  let left = Infinity;
  let right = -Infinity;
  let mid = 0;
  for (const m of fixed) {
    const p = where(m);
    const f = foot(m);
    const cx = p.x + f.width / 2;
    left = Math.min(left, cx - f.slotW / 2);
    right = Math.max(right, cx + f.slotW / 2);
    mid += (p.y + f.height / 2) / fixed.length;
  }
  for (const m of members) {
    if (stays(m)) continue;
    const f = foot(m);
    const onRight = { x: right + (f.slotW - f.width) / 2, y: mid - f.height / 2 };
    const onLeft = { x: left - f.slotW + (f.slotW - f.width) / 2, y: mid - f.height / 2 };
    const side = !ground.hits(footprintBox(onRight, f)) ? onRight : !ground.hits(footprintBox(onLeft, f)) ? onLeft : null;
    let at: Point;
    if (side) {
      at = { x: Math.round(side.x), y: Math.round(side.y) };
      if (side === onRight) right += f.slotW;
      else left -= f.slotW;
    } else {
      const move = clearOf([footprintBox(onRight, f)], ground);
      at = { x: Math.round(onRight.x + move.x), y: Math.round(onRight.y + move.y) };
    }
    out.set(m, at);
    ground.add(footprintBox(at, f));
  }
  return out;
}

/**
 * Whether any device stands on another: symbol on symbol, name on name, or
 * a name on a symbol that is not its own.
 */
export function anyOverlap(items: readonly { at: Point; foot: Footprint }[]): boolean {
  const on = (a: Rect, b: Rect) => a.x + 1 < b.x + b.w && b.x + 1 < a.x + a.w && a.y + 1 < b.y + b.h && b.y + 1 < a.y + a.h;
  const all = items.map((it) => ({
    whole: footprintBox(it.at, it.foot),
    symbol: { x: it.at.x, y: it.at.y, w: it.foot.width, h: it.foot.height },
    name: labelBox(it.at, it.foot),
  }));
  all.sort((a, b) => a.whole.x - b.whole.x);
  let widest = 0;
  for (const b of all) widest = Math.max(widest, b.whole.w);
  for (let i = 0; i < all.length; i += 1) {
    const a = all[i]!;
    for (let j = i + 1; j < all.length; j += 1) {
      const b = all[j]!;
      if (b.whole.x - a.whole.x > widest) break;
      if (!on(a.whole, b.whole)) continue;
      if (on(a.symbol, b.symbol)) return true;
      if (a.name && (on(a.name, b.symbol) || (b.name && on(a.name, b.name)))) return true;
      if (b.name && on(b.name, a.symbol)) return true;
    }
  }
  return false;
}

/** The footprints of placed devices, as boxes on the page. */
export function footprintsAt(positions: ReadonlyMap<string, Point>, foot: (id: string) => Footprint): Rect[] {
  const out: Rect[] = [];
  for (const [id, at] of positions) out.push(footprintBox(at, foot(id)));
  return out;
}

/** The room a unit takes along a ring or an arc: each member its name's
 *  width or its height, whichever is more, and never less than a hundred. */
export function alongOf(u: Unit, foot: (id: string) => Footprint): number {
  let w = 0;
  for (const m of u.members) {
    const f = foot(m);
    const one = Math.max(f.slotH, f.labelW + 16, 100);
    w += u.members.length > 1 ? Math.max(one, f.slotW) : one;
  }
  return w;
}

/** A unit's members side by side, centred on a point. */
export function membersAt(u: Unit, cx: number, cy: number, foot: (id: string) => Footprint, put: (id: string, at: Point) => void): void {
  let w = 0;
  for (const m of u.members) w += foot(m).slotW;
  let x = cx - w / 2;
  for (const m of u.members) {
    const f = foot(m);
    put(m, { x: x + (f.slotW - f.width) / 2, y: cy - f.height / 2 });
    x += f.slotW;
  }
}

/** Where the top-left of a set of devices goes: where the scope says, or
 *  where the top-left of those same devices is now. */
export function originOf(scope: LayoutScope, ids: Iterable<string>, at: (id: string) => Point): Point {
  if (scope.origin !== 'inPlace') return scope.origin;
  let x = Infinity;
  let y = Infinity;
  for (const id of ids) {
    const p = at(id);
    x = Math.min(x, p.x);
    y = Math.min(y, p.y);
  }
  return Number.isFinite(x) ? { x, y } : { x: 0, y: 0 };
}

/** The least a ring is across, to either side of its middle: two devices
 *  next to each other on a small one are far enough apart for the ports of
 *  the link between them to be read. */
const RING_LEAST = 270;

export interface RingFigure {
  /** Each device's top-left, from the figure's own top-left. */
  pos: Map<string, Point>;
  w: number;
  h: number;
}

/**
 * A ring drawn as a circle: its members a pitch apart, the first at twelve
 * o'clock, clockwise in the order round the ring; the two of a pair that has
 * one place on it side by side there, each on the side the ring comes to it
 * from. What hangs off a member
 * stands outside it, along its radius, a tier's step further out for each
 * level down; a level too wide for the member's share of the circle goes
 * onto further arcs.
 */
export function ringFigure(
  cycle: readonly (readonly string[])[],
  foot: (id: string) => Footprint,
  hangers: (id: string) => readonly Unit[],
  childrenOf: (u: Unit) => readonly Unit[],
): RingFigure {
  const n = cycle.length;
  let pitch = 0;
  for (const ids of cycle) pitch = Math.max(pitch, ids.reduce((w, id) => w + foot(id).slotW, 0), ...ids.map((id) => foot(id).slotH + 8));
  const r = Math.max(RING_LEAST, (n * pitch) / (2 * Math.PI));
  const wedge = (2 * Math.PI) / n;
  const centres = new Map<string, Point>();
  const at = new Map<string, Point>();
  let far = r;
  cycle.forEach((clockwise, i) => {
    const a = -Math.PI / 2 + i * wedge;
    // Clockwise is from left to right over the middle, and back under it.
    const ids = Math.sin(a) > 1e-9 ? [...clockwise].reverse() : clockwise;
    let x = r * Math.cos(a) - ids.reduce((w, id) => w + foot(id).slotW, 0) / 2;
    for (const id of ids) {
      centres.set(id, { x: x + foot(id).slotW / 2, y: r * Math.sin(a) });
      x += foot(id).slotW;
    }
    // Outward, level by level.
    let level = [...new Set(ids.flatMap((id) => hangers(id)))];
    let radius = r;
    while (level.length) {
      radius += TIER_STEP;
      let widest = 0;
      let tallest = 0;
      for (const u of level) {
        widest = Math.max(widest, alongOf(u, foot));
        for (const m of u.members) tallest = Math.max(tallest, foot(m).slotH);
      }
      let k = 0;
      while (k < level.length) {
        const fits = Math.max(1, Math.floor((wedge * radius) / widest));
        const arc = level.slice(k, k + fits);
        arc.forEach((u, j) => {
          const t = a + ((j - (arc.length - 1) / 2) * widest) / radius;
          membersAt(u, radius * Math.cos(t), radius * Math.sin(t), foot, (m, p) => at.set(m, p));
        });
        k += fits;
        if (k < level.length) radius += tallest + 12;
      }
      far = Math.max(far, radius);
      level = level.flatMap((u) => [...childrenOf(u)]);
    }
  });
  const half = far + pitch / 2;
  const pos = new Map<string, Point>();
  for (const [id, c] of centres) {
    const f = foot(id);
    pos.set(id, { x: Math.round(half + c.x - f.width / 2), y: Math.round(half + c.y - f.height / 2) });
  }
  for (const [id, p] of at) pos.set(id, { x: Math.round(half + p.x), y: Math.round(half + p.y) });
  return { pos, w: 2 * half, h: 2 * half };
}
