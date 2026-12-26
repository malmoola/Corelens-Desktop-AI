/**
 * How Arrange by layer places one block of a network under what is known of
 * it: groups in rows, branches side by side, and branches in bands where
 * one row of them would be too wide.
 *
 * - What hangs off one head and is of one kind is a **group**. It stands on
 *   one row where the plan gives it the room, on two rows up to about two
 *   dozen, and on more only past that. Every row after the first is set
 *   half a place along, so that a link to it passes between two devices of
 *   the row in front.
 * - More switches on one head than two rows hold stand in **blocks**, a
 *   building's or a floor's together where their names say so, which go into
 *   bands like branches; or in **lanes**, one after another along and a row
 *   down each time, where a link to any row comes down between the rest.
 *   The smallest figure there is of dozens is in **close lanes**: a link to a
 *   row further back passes between two symbols of every row before it, just
 *   where the page draws it, and may pass behind a name; and what has
 *   branches of its own stands under all of them.
 * - A device with something of its own hanging under it keeps its place in
 *   its row, and what it carries hangs straight below it.
 * - Where the branches under one head are too wide for the plan, whole
 *   branches go on to a further **band**. The bands above are parted under
 *   the head, as far as the links to the lower ones need to pass between.
 * - A head stands as far over its row as a link from it to the far end
 *   needs to clear the symbol beside that end; heads of one height keep
 *   one drop, so that their rows are level with each other.
 *
 * A plan is worked out for a given longest row and widest band; which plan
 * is drawn is chosen in `tierLayout.ts`, by measuring them.
 */
import { RANK_GAP, SIBLING_GAP, TIER_OF_TYPE } from './hierarchyLayout';
import { drawnSize, footprintBox, type Footprint } from './layoutFootprint';
import { TIER_STEP, ringFigure, type Point } from './layoutPieces';
import { placesOnRing, type Structure, type Unit, type UnitLink } from './layoutUnits';
import { bezierControls, curveBetween } from './bezierPath';
import { ringEnd } from './linesDrawn';
import type { LinkEnd } from './linkLayout';
import { curveDown } from './linksThrough';

/** A group of up to this many stands on two rows at the most. */
export const TWO_ROWS_MOST = 24;
/** The shortest rows a larger group is broken into. */
export const ROW_LEAST = 10;
/** A group this small is never broken into rows. */
const WHOLE = 3;
/** Between one branch and the next, and between a group and another. */
const PART_GAP = 48;
/** Between the group of one kind and that of the next under it. */
const KIND_GAP = 40;
/** Between one band of branches and the next. */
const BAND_DROP = 120;
/** The widest a band of things cabled to each other with nothing over them
 *  is, whatever room the plan has; and between two bands of them. */
const CABLED_MOST = 8200;
const CABLED_DROP = 240;
/** From a device's foot to the few leaves hung close under it, and what a
 *  row with such leaves keeps clear under them: more than that, so a leaf
 *  reads as hanging off the device above it and not the one below. */
const PEND_DROP = 36;
const PEND_CLEAR = 52;
/** How many leaves hang close under their device. */
const PEND_MOST = 3;
/** The fewest devices in a group whose pairs of leaves are drawn close. */
const CLOSE_LEAST = 4;
/** The layer of an access switch, by what it is: what is further down is
 *  plugged into the network and is not part of it. */
const ACCESS = TIER_OF_TYPE['access-switch']!;
/** Beside a symbol in a group on one row, and in one on several, where
 *  links pass between two devices. The wider a device is drawn, the more it
 *  keeps, up to what two devices of a layer keep for a card. */
const ROW_BESIDE = 30;
const GRID_BESIDE = 62;
const SYMBOL = drawnSize('glyph').width;
const CARD = drawnSize('card').width;
/** From a head's foot to its shelf, at the least; and to the first row of
 *  a group on several rows, from middle to middle: from any nearer, the
 *  links to the rows behind cross the first one on a slant. */
const HEAD_DROP = RANK_GAP;
export const GRID_DROP = 420;
/** What the drop to a row under a pair is more by, where the links have
 *  corners. */
const PAIR_RUNS = 48;
/** What a link keeps clear of a device it passes; and what is kept clear
 *  either side of a link that passes between two branches, more of a curve,
 *  which bows out on its way. */
const CLEAR = 6;
const CORRIDOR: Record<NonNullable<UnitLink['drawn']>, number> = { cornered: 60, curved: 115, straight: 60 };
const CORRIDOR_LEAST = 36;
/** What a figure in lanes keeps between the widest of what stands in it, a
 *  symbol or a name, and the next lane: two links with corners come down
 *  side by side, and two curves spread. From lane to lane is half of both. */
const LANE: Record<NonNullable<UnitLink['drawn']>, number> = { cornered: 34, curved: 62, straight: 62 };
/** What a link keeps from the symbols it passes in close lanes; how often
 *  a device is moved on where one is in the way, how far back it may stand beside the one before it, and how many of a row are
 *  looked at. */
const LANE_CLOSE = 5;
const LANE_TRIES = 24;
const LANE_SAME = 12;
const LANE_BACK = 60;
const LANE_NEAR = 4;
/** How often the places in it are worked out again. */
const LANE_ROUNDS = 6;
/** The fewest devices to a row of a figure in close lanes. */
const CLOSE_ROW = 4;
/** What is kept over a branch that stands under such a figure. */
const BRANCH_CLEAR = 60;
/** How many times its own room a pair that is passed stands apart. */
const PASSED_APART = 1.9;
/** How many devices one under another a cable is followed past. */
const PASSED_MOST = 16;
/** What one device by itself keeps clear of the cables that run past it,
 *  more of a curve, which leaves a crowded device on a slant. */
const PASSED_CLEAR: Record<NonNullable<UnitLink['drawn']>, number> = { cornered: 24, curved: 40, straight: 24 };
/** How much further it goes to stand on the side of the device it hangs off
 *  than on the other, where its own link would cross the cables. */
const PASSED_SIDE = 80;
/** How many times a plan is worked out for them: where they run is known
 *  from the time before. */
const ROUNDS_PASSED = 6;
/** How far over a device a cable that passes it turns its corner. */
const CORNER_CLEAR = 16;
/** The least a head stands over its row for how far across the row goes:
 *  a curve flatter than this dips into the devices it passes over. */
const SLOPE = 0.24;
const SLOPE_MOST = 440;
const DEEPEST = 400;

export interface Policy {
  /** The longest row a group is set on. */
  across: number;
  /** The widest a band of branches is. */
  limit: number;
  /** The furthest under a head its row stands, from middle to middle, for
   *  the sake of links that would clip the end of it. */
  drop: number;
  /** The furthest a branch is moved aside for links that pass it. */
  aside: number;
  /** Branches are kept clear of the links that pass them where the page
   *  draws them, and not of where they would run drawn another way. */
  own?: boolean;
  /** More switches than two rows hold, or anything on a pair, stand in
   *  blocks of so many side by side and in bands; without it, in one figure
   *  of as many rows as it takes. */
  block?: number;
  /** Or in one figure of so many rows, one after another in lanes: each a
   *  row down and a lane along from the one before, so that a link to any
   *  row comes down between the devices of all the rows over it. */
  lanes?: number;
  /** And such a figure stands at least so many times its own depth under its
   *  head: a link with corners turns over all of it, and a curve that has
   *  further to fall comes down straighter at its end. */
  deep?: number;
  /** Lanes from symbol to symbol: a link to a row further back passes clear
   *  of the symbols before it, and may pass behind a name. What has branches
   *  of its own stands under the figure, where each has a lane kept for it. */
  close?: boolean;
  /** Then a group of up to two dozen goes on more than two rows as well: on
   *  a page of many, where every row is a third of what it was wide. */
  packed?: boolean;
}

/** A symbol in the top row of something, and its size about its middle. */
export interface Top {
  id: string;
  x: number;
  half: number;
  halfH: number;
  /** From its middle down to the foot of its name. */
  foot: number;
}

/** What stands between two heights, and how far across. */
interface Row {
  y1: number;
  y2: number;
  x1: number;
  x2: number;
}

interface Box {
  w: number;
  h: number;
  /** Where the middle of its head is, from its left edge. */
  head: number;
  tops: Top[];
  rows: Row[];
  /** It holds a group on more than one row. */
  several?: boolean;
  /** How far under its top its head stands, for what is drawn over it. */
  up?: number;
  /** The least the head over it must stand over it: more than its own drop,
   *  where a cable passes it on its way from that head to what is under it.
   *  Such a cable turns its corner half way down, which is then above it
   *  and not on it. */
  over?: number;
  put: (x: number, y: number) => void;
}

/** Where in the drawing a thing is, for what is kept level with it. */
interface Level {
  band: string;
  depth: number;
}

type Item =
  | { kind: 'unit'; unit: Unit }
  | { kind: 'group'; cells: Unit[]; owner: Unit | null; rows: number;
    /** Of another kind than the branches it stands among. */
    aside?: boolean;
    /** Among branches whose own leaves stand on a level. */
    among?: boolean;
    /** Each row a lane further along; and what stands under them all. */
    lanes?: boolean;
    under?: Unit[];
    /** Devices linked to nothing, standing this many rows down. */
    down?: number }
  | { kind: 'stack'; groups: Item[]; aside?: boolean }
  | { kind: 'ring'; ring: number };

export interface Planned {
  pos: Map<string, Point>;
  owner: Map<string, string>;
  w: number;
  h: number;
  /** Where the head over it stands, from its left edge; and how far that
   *  is off the middle, as a part of the width. */
  mid: number;
  lean: number;
  tops: Top[];
  /** Whether it holds, in its top row, a group on several rows. */
  several: boolean;
  /** How many bands the branches came to beyond the first. */
  wrapped: number;
  /** The furthest any head stands over its row: a plan that is let have no
   *  less than this is the same plan. */
  deepest: number;
  /** The fullest band there is anything to move out of: a plan for any
   *  limit down to this is the same plan. */
  fullest: number;
}

export interface Piece {
  devices: number;
  plan: (policy: Policy) => Planned;
}

export interface BlockPlan {
  structure: Structure;
  /** What nothing that stays holds in place. */
  forest: Piece | null;
  /** The free unit of the forest that is the parent of a unit that stays,
   *  and that unit: the forest is put over it. */
  over: { parent: Unit; child: Unit } | null;
  /** What hangs off each unit that stays. */
  under: { head: Unit; piece: Piece }[];
  /** Units that stay, with a member still to place beside the others. */
  mixed: Unit[];
}

/** On how many rows a group of so many stands. */
export function rowsFor(n: number, across: number): number {
  if (n <= Math.max(WHOLE, across)) return 1;
  if (n <= TWO_ROWS_MOST) return 2;
  return Math.max(2, Math.ceil(n / Math.max(ROW_LEAST, across)));
}

/**
 * How many stand on each row of a group, and how far each row's middle is
 * from the group's, in places. Every row is half a place along from the
 * one before it, and the last is never one stray device.
 */
export function rowsOf(n: number, rows: number): { count: number; shift: number }[] {
  if (rows <= 1) return [{ count: n, shift: 0 }];
  if (rows === 2) {
    // Of two rows alike each is a quarter off the middle; of two that
    // differ by one, both stand in it.
    const k = Math.ceil(n / 2);
    return n % 2 === 0 ? [{ count: k, shift: -0.25 }, { count: k, shift: 0.25 }] : [{ count: k, shift: 0 }, { count: k - 1, shift: 0 }];
  }
  const across = Math.ceil((n + Math.floor(rows / 2)) / rows);
  const counts = Array.from({ length: rows }, (_, r) => across - (r % 2));
  let over = counts.reduce((sum, c) => sum + c, 0) - n;
  // Two at a time, from the last row up, so that a row stays in the middle.
  for (let r = rows - 1; over >= 2; ) {
    counts[r]! -= 2;
    over -= 2;
    if (counts[r]! <= across * 0.6) r = r > 1 ? r - 1 : rows - 1;
  }
  return counts.map((count, r) => (over === 1 && r === rows - 1 ? { count: count - 1, shift: 0.5 } : { count, shift: 0 }));
}

/**
 * How many of a list of names, in their order, go into each block of up to
 * `most`: where the first words of the names part the list into several
 * groups (a building, a floor), whole groups together, and a group of more
 * than that in even parts; otherwise the whole list in even parts.
 */
export function prefixParts(names: readonly string[], most: number): number[] {
  const even = (n: number): number[] => {
    const parts = Math.ceil(n / most);
    return Array.from({ length: parts }, (_, i) => Math.floor(((i + 1) * n) / parts) - Math.floor((i * n) / parts));
  };
  const words = names.map((n) => n.toLowerCase().split(/[-_.\s/]+/));
  const deepest = Math.min(...words.map((w) => w.length)) - 1;
  for (let k = 1; k <= deepest; k += 1) {
    const runs: number[] = [];
    let last: string | null = null;
    for (const w of words) {
      const key = w.slice(0, k).join('-');
      if (key === last) runs[runs.length - 1]! += 1;
      else runs.push(1);
      last = key;
    }
    if (runs.length < 2) continue;
    // Every one by itself says nothing.
    if (runs.length * 3 > names.length) break;
    const out: number[] = [];
    let held = 0;
    for (const n of runs) {
      if (held > 0 && held + n > most) {
        out.push(held);
        held = 0;
      }
      if (n > most) out.push(...even(n));
      else held += n;
    }
    if (held > 0) out.push(held);
    return out;
  }
  return even(names.length);
}

/**
 * How far under the middle of a head the middle of a row must be for a
 * link from each member of the head to each symbol of the row to pass
 * clear of the symbol beside it, and clear of the head's other members.
 */
export function clearance(heads: readonly Top[], tops: readonly Top[], linked: (a: string, b: string) => boolean): number {
  let need = 0;
  for (const head of heads) {
    const hx = head.x;
    for (let j = 0; j < tops.length; j += 1) {
      const t = tops[j]!;
      if (Math.abs(t.x - hx) < 1 || !linked(head.id, t.id)) continue;
      for (const other of heads) {
        if (other === head || (other.x - hx) * (t.x - hx) <= 0 || Math.abs(other.x - hx) >= Math.abs(t.x - hx)) continue;
        const room = Math.abs(other.x - hx) - other.half;
        if (room > 0) need = Math.max(need, (other.foot * Math.abs(t.x - hx)) / room);
      }
      const beside = tops[t.x > hx ? j - 1 : j + 1];
      if (!beside) continue;
      // Only a symbol between the head and this one is in the way.
      if ((beside.x - hx) * (t.x - hx) < 0 && Math.abs(beside.x - hx) > beside.half) continue;
      const gap = Math.abs(t.x - beside.x) - beside.half - CLEAR;
      if (gap <= 0) continue;
      need = Math.max(need, (Math.abs(t.x - hx) * t.halfH) / gap);
    }
  }
  return need;
}

/** A link from a head down to a device, as it may be drawn: straight, as
 *  the curve that leaves the one and meets the other upright, and as the
 *  run with a corner half way down. */
function waysTo(hx: number, hy: number, half: number, tx: number, ty: number, tHalf: number): Point[][] {
  const turn = (hy + half + ty - tHalf) / 2;
  return [[{ x: hx, y: hy }, { x: tx, y: ty }], curveDown({ x: hx, y: hy + half }, { x: tx, y: ty - tHalf }), [{ x: hx, y: hy + half }, { x: hx, y: turn }, { x: tx, y: turn }, { x: tx, y: ty - tHalf }]];
}

/** How much of its way across a link has gone, by the way the page draws it,
 *  where it has so much of its way down behind it. */
function alongAt(drawn: NonNullable<UnitLink['drawn']>, down: number): number {
  if (drawn === 'cornered') return 1;
  if (drawn === 'straight') return down;
  // The curve of `curveDown`: the height is 1.5t - 1.5t^2 + t^3.
  let low = 0;
  let high = 1;
  for (let i = 0; i < 24; i += 1) {
    const t = (low + high) / 2;
    if (1.5 * t - 1.5 * t * t + t * t * t < down) low = t;
    else high = t;
  }
  return 3 * low * low - 2 * low * low * low;
}

/** Where across a link down from one end to another is at a height, by the
 *  very line the page draws it along. */
function crossingAt(drawn: NonNullable<UnitLink['drawn']>, a: LinkEnd, b: LinkEnd): (y: number) => number {
  if (drawn === 'cornered') return (y) => (y > (a.y + b.y) / 2 ? b.x : a.x);
  if (drawn === 'straight') return (y) => (y >= b.y ? b.x : a.x + ((b.x - a.x) * (y - a.y)) / (b.y - a.y));
  const { c1, c2 } = bezierControls(curveBetween(a, b));
  // Each as a cubic of the way along it.
  const [y3, y2, y1] = [b.y - 3 * c2.y + 3 * c1.y - a.y, 3 * (c2.y - 2 * c1.y + a.y), 3 * (c1.y - a.y)];
  const [x3, x2, x1] = [b.x - 3 * c2.x + 3 * c1.x - a.x, 3 * (c2.x - 2 * c1.x + a.x), 3 * (c1.x - a.x)];
  let u = 0.8;
  return (y) => {
    if (y >= b.y) return b.x;
    for (let i = 0; i < 5; i += 1) {
      const slope = (3 * y3 * u + 2 * y2) * u + y1;
      if (Math.abs(slope) < 1e-6) break;
      u = Math.min(1, Math.max(0, u - ((((y3 * u + y2) * u + y1) * u + a.y - y) / slope)));
    }
    return ((x3 * u + x2) * u + x1) * u + a.x;
  };
}

/** The least and the most a line is across between two heights. */
function across(line: readonly Point[], y1: number, y2: number): [number, number] | null {
  let low = Infinity;
  let high = -Infinity;
  for (let i = 1; i < line.length; i += 1) {
    const p = line[i - 1]!;
    const q = line[i]!;
    if (q.y < y1 || p.y > y2) continue;
    const at = (y: number) => (q.y - p.y < 1e-6 ? q.x : p.x + ((q.x - p.x) * (y - p.y)) / (q.y - p.y));
    const a = at(Math.max(p.y, y1));
    const b = at(Math.min(q.y, y2));
    low = Math.min(low, a, b);
    high = Math.max(high, a, b);
  }
  return high >= low ? [low, high] : null;
}

/**
 * `layerOf` is the layer of a device by its kind alone, whatever layers the
 * page has; `drawn` the way the page draws most of its links.
 */
export function planner(s: Structure, layerOf: (id: string) => number, foot: (id: string) => Footprint, stays: (id: string) => boolean, standing: (id: string) => Point, drawn: NonNullable<UnitLink['drawn']> = 'cornered'): BlockPlan {
  const held = (u: Unit) => u.members.some(stays);
  /** A chain deeper than this is cut, and goes on beside itself: what is
   *  worked out level by level stays within what the engine can nest. */
  const cut = (u: Unit) => u.rank > 0 && u.rank % DEEPEST === 0;
  const linked = (a: string, b: string) => {
    const na = s.adj.get(a);
    const nb = s.adj.get(b);
    if (!na || !nb) return true;
    return na.length <= nb.length ? na.includes(b) : nb.includes(a);
  };

  type Slot = (m: string) => number;
  const wide: Slot = (m) => foot(m).slotW;
  /** The room a device has in a group: its name, or its symbol and the
   *  clear space a symbol of its width keeps beside it. */
  const beside = (gap: number): Slot => (m) => {
    const f = foot(m);
    const wider = Math.min(1, Math.max(0, (f.width - SYMBOL) / (CARD - SYMBOL)));
    return Math.min(f.slotW, Math.max(f.width + Math.round(gap + (SIBLING_GAP - gap) * wider), f.labelW + 16));
  };
  const inRow = beside(ROW_BESIDE);
  const inGrid = beside(GRID_BESIDE);
  /** Whether cables run past a unit, from what is over it to what is under. */
  const isPassed = (u: Unit): boolean => {
    const above = new Set(u.parent?.members ?? []);
    return above.size > 0 && u.children.some((k) => k.members.some((m) => s.adj.get(m)!.some((o) => above.has(o))));
  };
  /** The cables that run past one device by itself, from something it hangs
   *  off, however far up, to something that hangs off it: each by the two
   *  devices it joins. */
  const passing = new Map<Unit, { from: string; to: string }[]>();
  for (const to of s.ids) {
    const u = s.unitOf.get(to)!;
    if (!u.parent?.parent) continue;
    for (const from of s.adj.get(to)!) {
      const over = s.unitOf.get(from)!;
      if (over === u || over.rank > u.rank - 2) continue;
      const way: Unit[] = [];
      let at: Unit | null = u.parent;
      while (at && at !== over && at.rank > over.rank && way.length < PASSED_MOST) {
        way.push(at);
        at = at.parent;
      }
      if (at !== over) continue;
      for (const w of way) {
        if (w.members.length > 1) continue;
        const cables = passing.get(w);
        if (cables) cables.push({ from, to });
        else passing.set(w, [{ from, to }]);
      }
    }
  }
  /** The two of a pair that is passed stand further apart where links are
   *  curves: such a one goes straight down from what is over the pair before
   *  it turns in, and would go through the one it starts over. */
  const apart = new Map<Unit, number>();
  const spaced = (u: Unit, slot: Slot): Slot => {
    if (u.members.length !== 2 || drawn !== 'curved') return slot;
    let by = apart.get(u);
    if (by === undefined) apart.set(u, (by = isPassed(u) ? PASSED_APART : 1));
    return by === 1 ? slot : (m) => slot(m) * by!;
  };
  const unitW = (u: Unit, slot: Slot = wide) => {
    const own = spaced(u, slot);
    let w = 0;
    for (const m of u.members) w += own(m);
    return w;
  };
  const headH = (u: Unit) => {
    let h = 0;
    for (const m of u.members) h = Math.max(h, foot(m).height);
    return h;
  };
  /** The chain over a unit that stands beside another, nearest first. */
  const crownOf = (b: Unit): Unit[] => {
    const out: Unit[] = [];
    for (let p = b.parent; p; p = p.parent) out.push(p);
    return out;
  };
  /** Whether a unit is drawn beside the one it shares a child with: both
   *  free, and a chain over it only where that head has nothing above. */
  const standsBeside = (b: Unit) => b.besideOf !== null && !held(b) && !held(b.besideOf)
    && (b.parent === null || (b.besideOf.parent === null && crownOf(b).every((c) => !held(c))));
  /** A unit drawn beside another with its chain over it, and that chain. */
  const crowned = new Set<Unit>();
  for (const u of s.units) {
    if (u.parent === null || !standsBeside(u)) continue;
    crowned.add(u);
    for (const c of crownOf(u)) crowned.add(c);
  }
  const kidsCache = new Map<Unit, Unit[]>();
  /** What hangs off a unit and is free to be placed. */
  const kids = (u: Unit) => {
    let k = kidsCache.get(u);
    if (!k) {
      k = u.children.filter((c) => !held(c) && !cut(c) && !crowned.has(c));
      kidsCache.set(u, k);
    }
    return k;
  };
  /** The units that stand beside a unit and are free to be placed. */
  const besides = (u: Unit) => (u.beside.length ? u.beside.filter(standsBeside) : u.beside);
  const isLeaf = (u: Unit) => kids(u).length === 0 && besides(u).length === 0;
  /** A device of a group: nothing under it but a few leaves. */
  const isCell = (u: Unit) => {
    const k = kids(u);
    return !passing.has(u) && besides(u).length === 0 && k.length <= PEND_MOST && k.every(isLeaf);
  };
  /** Which member of a pair a unit is plugged into: the first only, the
   *  last only, or more than that. */
  const sideCache = new Map<Unit, number>();
  const side = (u: Unit, owner: Unit | null): number => {
    if (!owner || owner.members.length < 2) return 1;
    let at = sideCache.get(u);
    if (at === undefined) {
      const on = (m: string) => u.members.some((x) => linked(x, m));
      const first = on(owner.members[0]!);
      const last = on(owner.members[owner.members.length - 1]!);
      at = first && !last ? 0 : last && !first ? 2 : 1;
      sideCache.set(u, at);
    }
    return at;
  };
  const tierOf = (u: Unit) => s.tier.get(u.members[0]!)!;
  /** Each unit's place in the tree, left to right. */
  const place = new Map<Unit, number>();
  {
    const walk = [...s.roots].reverse();
    while (walk.length) {
      const u = walk.pop()!;
      if (place.has(u)) continue;
      place.set(u, place.size);
      for (let i = u.children.length - 1; i >= 0; i -= 1) walk.push(u.children[i]!);
    }
  }
  /** Which way a unit's cables to another branch pull it: to the left,
   *  to the right, or neither. */
  const pullCache = new Map<Unit, number>();
  const pull = (u: Unit): number => {
    let sum = pullCache.get(u);
    if (sum === undefined) {
      sum = 0;
      for (const m of u.members) {
        for (const o of s.adj.get(m)!) {
          const v = s.unitOf.get(o)!;
          if (v === u || v.parent === u.parent || v === u.parent || v.besideOf || (v.rank !== u.rank && v.rank !== u.rank - 1)) continue;
          sum += Math.sign((place.get(v) ?? 0) - (place.get(u) ?? 0));
        }
      }
      sum = Math.sign(sum);
      pullCache.set(u, sum);
    }
    return sum;
  };
  const rings = s.rings.map((cycle) => ringFigure(placesOnRing(s, cycle), foot, (id) => kids(s.unitOf.get(id)!), kids));

  // What one plan writes into, and what it is made for.
  let policy: Policy = { across: Infinity, limit: Infinity, drop: Infinity, aside: Infinity };
  /** What is kept clear either side of a link that passes: less where not
   *  every one can be let pass. */
  const corridor = () => (policy.aside === Infinity ? CORRIDOR[drawn] : CORRIDOR_LEAST);
  let pos = new Map<string, Point>();
  let owner = new Map<string, string>();
  let wrapped = 0;
  let fullest = 0;
  /** The drop, and the step between rows, kept at each level. */
  let levels = new Map<string, number>();
  let asked = new Map<string, number>();
  const kept = (key: string, need: number): number => {
    if (need > (asked.get(key) ?? 0)) asked.set(key, need);
    return Math.max(need, levels.get(key) ?? 0);
  };
  const dropAt = (level: Level) => `${level.band}:${level.depth}:d`;
  /** How the branches under a unit go into bands, once it is known. */
  let bandsOf = new Map<Unit | null, number[] | null>();

  /** How far off the column of what hangs under it a device stands that
   *  cables run past: beside them, and not on them. */
  let shift = new Map<Unit, number>();

  /** What a unit with so much of a drop asks of the drop over it. */
  const overOf = (u: Unit, drop: number): number => {
    return isPassed(u) && !(passing.has(u) && besides(u).length === 0) ? drop + headH(u.parent!) + 2 * CORNER_CLEAR : 0;
  };

  /** How much hangs under a unit, itself and what stands beside it too. */
  const weigh = (u: Unit): number => {
    let n = 0;
    const walk = [u];
    for (let i = 0; i < walk.length; i += 1) {
      n += walk[i]!.members.length;
      walk.push(...kids(walk[i]!), ...besides(walk[i]!));
    }
    return n;
  };

  /** Whether two or more units stand beside this one and all of them feed
   *  one and the same unit under it. */
  const overOne = (u: Unit): boolean => {
    const co = besides(u);
    if (co.length < 2) return false;
    const fed = new Set<Unit>();
    for (const b of co) for (const m of b.members) for (const o of s.adj.get(m)!) if (s.unitOf.get(o)!.parent === u) fed.add(s.unitOf.get(o)!);
    return fed.size === 1;
  };
  /** One kind's units left to right: by name, but what is plugged into one
   *  of a pair on that one's side, and what is cabled to another branch on
   *  the side that branch is on. */
  const inOrder = (cells: readonly Unit[], of: Unit | null): Unit[] => {
    const order = (u: Unit) => (of && !of.beside.length ? side(u, of) : 1) * 3 + pull(u);
    const list = cells.map((u, i) => ({ u, i, at: order(u) })).sort((a, b) => a.at - b.at || a.i - b.i).map((e) => e.u);
    // What a unit that stands beside the head is plugged into stands in the
    // middle, under both, or at the end where several of them are over it; and so does what is cabled past a pair to what is
    // above it, where that cable passes between the two.
    const near = new Set(of ? [...besides(of).flatMap((b) => b.members), ...(of.members.length === 2 && of.parent ? of.parent.members : [])] : []);
    if (near.size) {
      const mid = list.filter((u) => u.members.some((m) => s.adj.get(m)!.some((o) => near.has(o))));
      if (mid.length && mid.length < list.length) {
        const rest = list.filter((u) => !mid.includes(u));
        if (of && overOne(of)) list.splice(0, list.length, ...rest, ...mid);
        else list.splice(0, list.length, ...rest.slice(0, Math.ceil(rest.length / 2)), ...mid, ...rest.slice(Math.ceil(rest.length / 2)));
      }
    }
    return list;
  };
  /** One kind's units as what stands on a shelf: branches one by one, or
   *  the whole group together. */
  const itemsOfGroup = (cells: readonly Unit[], of: Unit | null, across = policy.across): Item[] => {
    const list = inOrder(cells, of);
    if (list.every(isCell)) {
      const rows = rowsFor(list.length, across);
      if (rows === 1) return [{ kind: 'group', cells: list, owner: of, rows }];
      // On several rows every device has the room of the widest: the few
      // that carry more than one leaf stand by themselves where the rest
      // carry none.
      const broad = list.filter((u) => kids(u).length > 1);
      if (broad.length && broad.length * 3 <= list.length) {
        const rest = list.filter((u) => kids(u).length <= 1);
        return [{ kind: 'group', cells: rest, owner: of, rows: rowsFor(rest.length, across) }, { kind: 'group', cells: broad, owner: of, rows: 1 }];
      }
      return [{ kind: 'group', cells: list, owner: of, rows }];
    }
    const small = list.filter(isCell);
    if (list.length <= Math.max(policy.across, TWO_ROWS_MOST) || small.length <= WHOLE) {
      // Each in its place: the devices between two branches as one group.
      const out: Item[] = [];
      let run: Unit[] = [];
      const close = () => {
        if (run.length) out.push({ kind: 'group', cells: run, owner: of, rows: 1, among: true });
        run = [];
      };
      for (const u of list) {
        if (isCell(u)) run.push(u);
        else {
          close();
          out.push({ kind: 'unit', unit: u });
        }
      }
      close();
      return out;
    }
    // Too many for one row, some with a branch of their own: the branches
    // side by side, and the rest a group between them.
    const deep: Item[] = list.filter((u) => !isCell(u)).map((unit) => ({ kind: 'unit', unit }));
    const half = Math.ceil(deep.length / 2);
    return [...deep.slice(0, half), { kind: 'group', cells: small, owner: of, rows: rowsFor(small.length, policy.across) }, ...deep.slice(half)];
  };
  const unitsOf = (item: Item): Unit[] => (item.kind === 'unit' ? [item.unit] : item.kind === 'group' ? [...item.cells, ...(item.under ?? [])] : item.kind === 'stack' ? item.groups.flatMap(unitsOf) : []);
  /** Devices of one kind as blocks of up to so many: those of one building
   *  or floor together, by the beginning of their names, where the names say
   *  so, and otherwise in even parts. */
  const blocksOf = (cells: readonly Unit[], of: Unit | null, most: number): Item[] => {
    const parts = prefixParts(cells.map((u) => s.unitName(u)), most);
    const out: Item[] = [];
    let from = 0;
    for (const n of parts) {
      out.push({ kind: 'group', cells: cells.slice(from, from + n), owner: of, rows: n > TWO_ROWS_MOST / 2 && n > policy.across ? 2 : 1 });
      from += n;
    }
    return out;
  };
  /** Whether what hangs off a head is parted into blocks. */
  const inBlocks = (all: readonly Unit[], of: Unit | null): boolean => {
    if ((!policy.block && !policy.lanes) || !of) return false;
    const cells = all.filter(isCell);
    return cells.length > TWO_ROWS_MOST && (of.members.length > 1 || cells.some((u) => layerOf(u.members[0]!) <= ACCESS));
  };
  /** What stands on the shelf under a head: a group for each kind. The
   *  kind with the most under it is parted by the others where it is made
   *  of branches, and stands whole between them where it is not. */
  const itemsFor = (all: readonly Unit[], of: Unit | null): Item[] => {
    if (all.length === 0) return [];
    if (policy.close && of) {
      // The few that carry something of their own stand under the rest, which
      // would all be as far apart as they are deep.
      const bare = all.filter((u) => isCell(u) && kids(u).length === 0);
      const cells = bare.length * 3 >= all.length * 2 ? bare : all.filter(isCell);
      const rows = Math.min(!policy.packed && cells.length <= TWO_ROWS_MOST ? 2 : policy.lanes!, Math.floor(cells.length / CLOSE_ROW));
      if (rows > 1) {
        const deep = inOrder(all.filter((u) => !cells.includes(u)), of);
        const list = inOrder([...cells].sort((a, b) => tierOf(a) - tierOf(b)), of);
        const figure: Item = { kind: 'group', cells: list, owner: of, rows, lanes: true, aside: true };
        if (cells.length > TWO_ROWS_MOST) return [{ ...figure, under: deep }];
        const half = Math.ceil(deep.length / 2);
        return [...deep.slice(0, half).map((unit): Item => ({ kind: 'unit', unit })), figure, ...deep.slice(half).map((unit): Item => ({ kind: 'unit', unit }))];
      }
    }
    if (inBlocks(all, of)) {
      const kinds = new Map<number, Unit[]>();
      for (const u of all) if (isCell(u)) kinds.set(tierOf(u), [...(kinds.get(tierOf(u)) ?? []), u]);
      const deep = inOrder(all.filter((u) => !isCell(u)), of).map((unit): Item => ({ kind: 'unit', unit }));
      if (policy.lanes) {
        const half = Math.ceil(deep.length / 2);
        const cells = [...kinds.keys()].sort((a, b) => a - b).flatMap((t) => kinds.get(t)!);
        return [...deep.slice(0, half), { kind: 'group', cells, owner: of, rows: policy.lanes, lanes: true, aside: true }, ...deep.slice(half)];
      }
      return [
        ...deep,
        ...[...kinds.keys()].sort((a, b) => a - b).flatMap((t) => blocksOf(kinds.get(t)!, of, policy.block!)),
      ];
    }
    const roles = new Map<number, Unit[]>();
    for (const u of all) {
      const t = tierOf(u);
      const list = roles.get(t);
      if (list) list.push(u);
      else roles.set(t, [u]);
    }
    const groups = [...roles.keys()].sort((a, b) => a - b).map((t) => roles.get(t)!);
    if (groups.length === 1) return itemsOfGroup(groups[0]!, of);
    let main = 0;
    let most = -1;
    groups.forEach((g, i) => {
      let n = 0;
      for (const u of g) n += weigh(u);
      if (n > most) {
        most = n;
        main = i;
      }
    });
    const others = groups.filter((_, i) => i !== main).map((g) => itemsOfGroup(g, of)).flat();
    // All the leaves of one head count towards how long its row is, of
    // whatever kind they are.
    const total = all.every(isCell) ? all.length : 0;
    const items = itemsOfGroup(groups[main]!, of, total > policy.across ? Math.min(policy.across, Math.ceil(total / 2)) : policy.across);
    // More leaves than two rows hold, of several kinds: one under the
    // other, in one figure under the head.
    const both = [...items, ...others];
    const many = both.filter((i) => i.kind === 'group' && !i.among);
    const leaves = many.reduce((n, i) => n + (i.kind === 'group' ? i.cells.length : 0), 0);
    if (many.length > 1 && leaves > TWO_ROWS_MOST && many.some((i) => i.kind === 'group' && i.rows > 1)) {
      const branches = both.filter((i) => !many.includes(i));
      const half = Math.ceil(branches.length / 2);
      // No wider than the branches beside it need it to be.
      const figure = many.map((i): Item => (i.kind === 'group' ? { ...i, rows: rowsFor(i.cells.length, Math.min(policy.across, ROW_LEAST)) } : i));
      return [...branches.slice(0, half), { kind: 'stack', groups: figure, aside: true }, ...branches.slice(half)];
    }
    // Beside a group on several rows, the few of other kinds one under the
    // other.
    if (others.length > 1 && items.length === 1 && items[0]!.kind === 'group' && items[0]!.rows > 1 && others.every((o) => o.kind === 'group' && o.rows === 1)) {
      const order2 = [...others].sort((a, b) => unitsOf(a).length - unitsOf(b).length);
      return [...items, { kind: 'stack', groups: order2, aside: true }];
    }
    for (const o of others) if (o.kind === 'group') o.aside = true;
    if (items.length >= 2) {
      const half = Math.ceil(items.length / 2);
      const first = new Set(items.slice(0, half).flatMap(unitsOf));
      const cabled = items.slice(half).flatMap(unitsOf).some((u) => u.members.some((m) => s.adj.get(m)!.some((o) => first.has(s.unitOf.get(o)!))));
      // Not between branches that are cabled to each other.
      if (cabled) return [...others, ...items];
      return [...items.slice(0, half), ...others, ...items.slice(half)];
    }
    // On both sides of the one group; all of them on one side where the
    // group's own cables go the other way.
    const way = Math.sign(groups[main]!.reduce((sum, u) => sum + pull(u), 0));
    if (way) return way > 0 ? [...others, ...items] : [...items, ...others];
    const left = others.filter((_, i) => i % 2 === 1).reverse();
    const right = others.filter((_, i) => i % 2 === 0);
    return [...left, ...items, ...right];
  };

  let itemsCache = new Map<Unit, Item[]>();
  const itemsOf = (u: Unit): Item[] => {
    let items = itemsCache.get(u);
    if (!items) {
      items = itemsFor(kids(u), u);
      itemsCache.set(u, items);
    }
    return items;
  };

  const headBox = (u: Unit, asked: Slot = wide): Box => {
    const w = unitW(u, asked);
    const slot = spaced(u, asked);
    const tops: Top[] = [];
    let at = 0;
    let h = 0;
    let foots = 0;
    let x1 = Infinity;
    let x2 = -Infinity;
    for (const m of u.members) {
      const f = foot(m);
      const x = at + slot(m) / 2;
      const b = footprintBox({ x: x - f.width / 2, y: 0 }, f);
      tops.push({ id: m, x, half: f.width / 2, halfH: f.height / 2, foot: b.h - f.height / 2 });
      x1 = Math.min(x1, b.x);
      x2 = Math.max(x2, b.x + b.w);
      foots = Math.max(foots, b.h);
      h = Math.max(h, f.slotH);
      at += slot(m);
    }
    return {
      w,
      h,
      head: w / 2,
      tops,
      rows: [{ y1: 0, y2: foots, x1, x2 }],
      put(x, y) {
        let px = x;
        for (const m of u.members) {
          const f = foot(m);
          pos.set(m, { x: px + (slot(m) - f.width) / 2, y });
          px += slot(m);
        }
      },
    };
  };
  const moved = (rows: readonly Row[], dx: number, dy: number): Row[] => rows.map((r) => ({ y1: r.y1 + dy, y2: r.y2 + dy, x1: r.x1 + dx, x2: r.x2 + dx }));
  const movedTops = (tops: readonly Top[], dx: number): Top[] => tops.map((t) => ({ ...t, x: t.x + dx }));

  /** A device of a group with two leaves under it, one lower than the
   *  other and to either side of its middle: the link to the lower passes
   *  the upper, and the device takes no more room in its row than one. */
  const closeBox = (u: Unit, of: Unit | null, head: Box, pend: readonly Unit[], boxes: readonly Box[], level: Level): Box => {
    const w = Math.max(head.w, boxes[0]!.w, boxes[1]!.w);
    const lead = (w - head.w) / 2;
    const off = Math.min(w / 2, Math.max(...boxes.flatMap((b) => b.tops.map((t) => t.half))) * 0.8);
    const drop = kept(`${level.band}:${level.depth}:p`, Math.max(head.rows[0]!.y2, headH(u)) + PEND_DROP);
    const step = Math.max(boxes[0]!.h, boxes[1]!.h);
    const at = boxes.map((b, i) => ({ x: w / 2 - b.w / 2 + (i === 0 ? -off : off), y: drop + i * step }));
    return {
      w,
      h: drop + 2 * step + PEND_CLEAR - PEND_DROP,
      head: w / 2,
      tops: movedTops(head.tops, lead),
      rows: [...moved(head.rows, lead, 0), ...boxes.flatMap((b, i) => moved(b.rows, at[i]!.x, at[i]!.y))],
      put(x, y) {
        head.put(x + lead, y);
        if (of) for (const m of u.members) owner.set(m, of.id);
        pend.forEach((k, i) => {
          boxes[i]!.put(x + at[i]!.x, y + at[i]!.y);
          for (const m of k.members) owner.set(m, of ? of.id : u.id);
        });
      },
    };
  };
  /** A device of a group, with the few leaves hung close under it. */
  const cellBox = (u: Unit, of: Unit | null, slot: Slot, level: Level, among = false, close = false): Box => {
    const head = headBox(u, u.members.length > 1 ? wide : slot);
    const pend = inOrder(kids(u), u);
    const boxes = pend.map((k) => headBox(k, slot));
    if (close && boxes.length === 2) return closeBox(u, of, head, pend, boxes, level);
    let pw = 0;
    let ph = 0;
    const tops: Top[] = [];
    const rows: Row[] = [];
    for (const b of boxes) {
      tops.push(...movedTops(b.tops, pw));
      rows.push(...moved(b.rows, pw, 0));
      pw += b.w;
      ph = Math.max(ph, b.h);
    }
    const w = Math.max(head.w, pw);
    const lead = (w - head.w) / 2;
    const under = (w - pw) / 2;
    let drop = 0;
    if (boxes.length) {
      // Under the foot of its name, by less than a row keeps from the next.
      const own = movedTops(head.tops, lead);
      const need = clearance(own, movedTops(tops, under), linked);
      // Beside branches, level with what hangs off those; and a switch
      // under a switch stands a layer down, which an access point under one
      // need not.
      const layer = layerOf(u.members[0]!) <= ACCESS && pend.some((k) => layerOf(k.members[0]!) <= ACCESS);
      drop = among || layer
        ? kept(dropAt(level), Math.max(headH(u) + HEAD_DROP, Math.round(need)))
        : kept(`${level.band}:${level.depth}:p`, Math.max(head.rows[0]!.y2 + PEND_DROP, headH(u) + PEND_DROP, Math.round(need)));
    }
    return {
      w,
      h: boxes.length ? drop + ph + PEND_CLEAR - PEND_DROP : head.h,
      head: w / 2,
      over: overOf(u, drop),
      tops: movedTops(head.tops, lead),
      rows: [...moved(head.rows, lead, 0), ...moved(rows, under, drop)],
      put(x, y) {
        head.put(x + lead, y);
        if (of) for (const m of u.members) owner.set(m, of.id);
        let at = x + under;
        pend.forEach((k, i) => {
          boxes[i]!.put(at, y + drop);
          at += boxes[i]!.w;
          for (const m of k.members) owner.set(m, of ? of.id : u.id);
        });
      },
    };
  };

  /** What stands at the same heights with no room between for a link, as
   *  one. */
  const merged = (rows: readonly Row[]): Row[] => {
    if (rows.length < 2) return [...rows];
    const at = new Map<number, Row[]>();
    for (const r of rows) {
      const key = r.y1 * (1 << 20) + r.y2;
      const list = at.get(key);
      if (list) list.push(r);
      else at.set(key, [r]);
    }
    const out: Row[] = [];
    for (const list of at.values()) {
      list.sort((a, b) => a.x1 - b.x1);
      let last: Row | null = null;
      for (const r of list) {
        if (last && r.x1 - last.x2 < 2 * corridor()) last.x2 = Math.max(last.x2, r.x2);
        else out.push((last = { ...r }));
      }
    }
    return out;
  };

  /** Boxes side by side, their tops level. */
  const abreast = (built: readonly Box[], gap: number): Box => {
    let w = gap * Math.max(0, built.length - 1);
    let h = 0;
    const tops: Top[] = [];
    const rows: Row[] = [];
    let at = 0;
    let several = false;
    let over = 0;
    for (const b of built) {
      over = Math.max(over, b.over ?? 0);
      tops.push(...movedTops(b.tops, at));
      rows.push(...moved(b.rows, at, 0));
      at += b.w + gap;
      w += b.w;
      h = Math.max(h, b.h);
      several ||= b.several ?? false;
    }
    return {
      w, h, head: w / 2, tops, rows: merged(rows), several, over,
      put(x, y) {
        let px = x;
        for (const b of built) {
          b.put(px, y);
          px += b.w + gap;
        }
      },
    };
  };
  /** How far under its head a figure of so many rows in lanes stands. */
  const lanesDrop = (rows: number, step: number) => Math.max(GRID_DROP, Math.round((policy.deep ?? 1) * (rows - 1) * step) + 2 * SYMBOL + CORNER_CLEAR);
  /** A group on so many rows, each half a place along from the one before. */
  const groupBox = (cells: readonly Unit[], of: Unit | null, rows: number, level: Level, among = false, lanes = false): Box => {
    // A group most of whose devices carry two leaves each would be twice as
    // wide as its own row for them: there the two hang one lower than the
    // other.
    const close = !among && cells.length >= CLOSE_LEAST && cells.filter((u) => kids(u).length === 2).length * 2 > cells.length;
    if (rows <= 1) return abreast(cells.map((u) => cellBox(u, of, inRow, level, among, close)), 0);
    if (of && of.members.length > 1 && !lanes) {
      // What is plugged into one of a pair only stands on that one's side.
      const lanes = [0, 1, 2].map((k) => cells.filter((u) => side(u, of) === k)).filter((l) => l.length);
      if (lanes.length > 1) return abreast(lanes.map((l) => groupBox(l, null, Math.min(rows, Math.max(1, Math.floor(l.length / 2))), level)).map((b, i) => ({
        ...b,
        put(x, y) {
          b.put(x, y);
          for (const u of lanes[i]!) for (const m of [...u.members, ...kids(u).flatMap((k) => k.members)]) owner.set(m, of.id);
        },
      })), 0);
    }
    const built = cells.map((u) => cellBox(u, of, lanes ? inRow : inGrid, level, false, close));
    let pitch = 0;
    let tall = 0;
    for (const b of built) {
      pitch = Math.max(pitch, b.w);
      tall = Math.max(tall, b.h);
    }
    const step = kept(`${level.band}:${level.depth}:r`, tall);
    const spots: Point[] = [];
    let w = 0;
    let top = 0;
    if (lanes) {
      let broadest = 0;
      for (const b of built) for (const r of b.rows) broadest = Math.max(broadest, r.x2 - r.x1);
      // One place after another along, each a row down from the one before,
      // and the rows further down drawn wider by as much as a link to them
      // is still on its way across where it passes the first.
      const lane = (broadest + LANE[drawn]) / 2;
      const half = SYMBOL / 2;
      top = lanesDrop(rows, step);
      const wider = Array.from({ length: rows }, (_, r) => 1 / alongAt(drawn, (top - half) / (top + r * step - 2 * half)));
      cells.forEach((_, i) => spots.push({ x: (i - (cells.length - 1) / 2) * lane * wider[i % rows]!, y: (i % rows) * step }));
      for (const [i, p] of spots.entries()) w = Math.max(w, 2 * Math.abs(p.x) + built[i]!.w);
      for (const p of spots) p.x += w / 2;
    } else {
      const plan = rowsOf(cells.length, rows);
      let places = 0;
      for (const r of plan) places = Math.max(places, r.count + 2 * Math.abs(r.shift));
      w = places * pitch;
      plan.forEach((r, i) => {
        for (let k = 0; k < r.count; k += 1) spots.push({ x: w / 2 + (k - (r.count - 1) / 2 + r.shift) * pitch, y: i * step });
      });
    }
    const tops: Top[] = [];
    const out: Row[] = [];
    built.forEach((b, i) => {
      const at = spots[i]!;
      if (at.y === 0) tops.push(...movedTops(b.tops, at.x - b.w / 2));
      out.push(...moved(b.rows, at.x - b.w / 2, at.y));
    });
    return {
      w, h: Math.max(...spots.map((p) => p.y)) + tall, head: w / 2, tops, rows: merged(out), several: true, over: top,
      put(x, y) {
        built.forEach((b, i) => b.put(x + spots[i]!.x - b.w / 2, y + spots[i]!.y));
      },
    };
  };
  const lanesKnown = new Map<string, Point[]>();
  /** How far to either side of the middle of a box its symbols reach, and
   *  how far down. */
  const reachOf = (b: Box): { half: number; down: number } => {
    const [keep, own] = [pos, owner];
    pos = new Map();
    owner = new Map();
    b.put(0, 0);
    let half = 0;
    let down = 0;
    for (const [id, at] of pos) {
      half = Math.max(half, b.w / 2 - at.x, at.x + foot(id).width - b.w / 2);
      down = Math.max(down, at.y + foot(id).height);
    }
    [pos, owner] = [keep, own];
    return { half, down };
  };
  /**
   * A group on so many rows in close lanes: from the middle out, one device
   * after another and each a row down from the one before, as near as it can
   * stand with its links passing between the symbols of the rows over it, and
   * itself clear of the links to those under it. What has branches of its own
   * stands under all of them.
   */
  const lanesBox = (cells: readonly Unit[], under: readonly Unit[], of: Unit, rows: number, level: Level): Box => {
    const built = cells.map((u) => cellBox(u, of, inRow, level, false, true));
    const branches = under.map((u) => unitBox(u, { band: `${level.band}/${of.id}_`, depth: level.depth }));
    const reach = built.map(reachOf);
    const deep = Math.max(...reach.map((r) => r.down));
    let tall = 0;
    for (const b of built) tall = Math.max(tall, b.h);
    const step = tall;
    const foot0 = rows * step + BRANCH_CLEAR;
    // With corners a link turns half way down: over the whole figure, also
    // on its way to what stands under it.
    const turn = drawn === 'cornered' ? (branches.length ? foot0 : (Math.min(rows, cells.length) - 1) * step) + 2 * SYMBOL + 3 * CORNER_CLEAR : 0;
    const across = Math.max(cells.length * (SYMBOL / 2 + LANE_CLOSE), branches.reduce((sum, b) => sum + b.w + PART_GAP, 0));
    const top = Math.max(GRID_DROP, Math.round((policy.deep! * across) / 2), turn, levels.get(dropAt({ band: level.band, depth: level.depth - 1 })) ?? 0);
    const heads = headBox(of).tops.map((t) => ({ id: t.id, x: t.x - unitW(of) / 2, half: t.halfH }));

    interface End {
      x: number;
      row: number;
      y: number;
      half: number;
      /** Its links: from which head, and in which place there. */
      on: { head: number; slot: number }[];
      /** Where across its links are in each row over it. */
      at: [number, number][][];
    }
    const joins = (id: string) => heads.flatMap((h, head) => Array.from({ length: s.cables(h.id, id) }, () => ({ head, slot: 0 })));
    const total = branches.reduce((sum, b) => sum + b.w + PART_GAP, -PART_GAP);
    const lefts: number[] = [];
    let along = -total / 2;
    for (const b of branches) {
      lefts.push(along);
      along += b.w + PART_GAP;
    }
    const below: End[] = branches.flatMap((b, i) => b.tops.map((t): End => ({ x: lefts[i]! + t.x, row: rows, y: foot0, half: t.halfH, on: joins(t.id), at: [] })));
    // In the middle place, the first row; and outwards from it, row by row.
    const mid = Math.floor(cells.length / 2);
    const rowAt = (i: number) => (((i - mid) % rows) + rows) % rows;
    const ends: End[] = cells.map((u, i) => ({ x: (i - (cells.length - 1) / 2) * SYMBOL, row: rowAt(i), y: rowAt(i) * step, half: built[i]!.tops[0]!.halfH, on: joins(u.members[0]!), at: [] }));
    const count = heads.map(() => 0);
    const starts: LinkEnd[][] = heads.map(() => []);
    /** Where a device's links are in each row over it, were it put at x. */
    const linksAt = (e: End, x: number): [number, number][][] => {
      const over: [number, number][][] = Array.from({ length: e.row }, () => []);
      e.on.forEach((o, k) => {
        const at = crossingAt(drawn, starts[o.head]![o.slot]!, ringEnd(x, e.y + e.half, e.half, 't', k, e.on.length));
        for (let r = e.row - 1; r >= 0; r -= 1) {
          const q = at(r * step + deep);
          const p = at(r * step);
          over[r]!.push([Math.min(p, q), Math.max(p, q)]);
        }
      });
      return over;
    };
    /** How far a device has to be moved on, one way, for its links to pass
     *  the symbols over it, and it the links to those already put under it. */
    const inWay = (i: number, at: readonly (readonly [number, number][])[], x: number, way: -1 | 1, near: readonly (readonly number[])[]): number => {
      let by = 0;
      const past = (low: number, high: number, mid: number, half: number) => {
        if (low >= mid + half || high <= mid - half) return;
        by = Math.max(by, way > 0 ? mid + half - low : high - mid + half);
      };
      at.forEach((links, r) => {
        for (const [low, high] of links) for (const k of near[r]!) past(low, high, ends[k]!.x, reach[k]!.half + LANE_CLOSE);
      });
      const row = ends[i]!.row;
      const wide = reach[i]!.half + LANE_CLOSE;
      const mine = (o: End) => {
        for (const [low, high] of o.at[row] ?? []) if (low < x + wide && high > x - wide) by = Math.max(by, way > 0 ? high + wide - x : x - low + wide);
      };
      for (let r = row + 1; r < rows; r += 1) for (const k of near[r]!) mine(ends[k]!);
      below.forEach(mine);
      return by;
    };
    /** The next device, one way: in the row where it stands nearest the
     *  middle, and of two as near in the one whose turn it is. */
    const set = (i: number, way: -1 | 1, placed: number[][]) => {
      const e = ends[i]!;
      const near = placed.map((list) => list.slice(-LANE_NEAR));
      const turn = i === mid ? 0 : (ends[i - way]!.row + 1) % rows;
      let best: Pick<End, 'x' | 'row' | 'at'> | null = null;
      for (let k = 0; k < rows; k += 1) {
        e.row = (turn + k) % rows;
        if (i === mid && k > 0) break;
        e.y = e.row * step;
        const row = placed[e.row]!;
        const last = row[row.length - 1];
        const from = i === mid ? 0 : ends[i - way]!.x - way * LANE_BACK;
        let x = i === mid || last === undefined ? from : way * Math.max(way * from, way * ends[last]!.x + (built[last]!.w + built[i]!.w) / 2);
        let at = linksAt(e, x);
        for (let tries = 0; tries < LANE_TRIES; tries += 1) {
          if (best && way * (x - best.x) >= -LANE_SAME) break;
          const by = inWay(i, at, x, way, near);
          if (by === 0) {
            best = { x, row: e.row, at };
            break;
          }
          x += way * (by + 1);
          at = linksAt(e, x);
        }
        best ??= { x, row: e.row, at };
      }
      Object.assign(e, best);
      e.y = e.row * step;
      placed[e.row]!.push(i);
    };
    // The same figure under the same drop is the same in every plan, and
    // most heads of a page carry one like the next one's.
    const like = (e: End) => `${e.half}:${e.on.map((o) => o.head).join('')}`;
    const key = [rows, step, deep, top, ...heads.map((h) => `${h.x}/${h.half}`), ...below.map((e) => `${e.x}/${like(e)}`), ...ends.map((e, i) => `${built[i]!.w}/${reach[i]!.half}/${like(e)}`)].join(' ');
    const known = lanesKnown.get(key);
    if (known) known.forEach((k, i) => Object.assign(ends[i]!, k));
    // Which place at its head a link has follows from where the devices
    // stand, and the other way round: it comes to rest in a few turns.
    else for (let round = 0; round < LANE_ROUNDS; round += 1) {
      count.fill(0);
      let same = round > 0;
      for (const e of [...ends, ...below].sort((a, b) => a.x - b.x)) {
        for (const o of e.on) {
          const slot = count[o.head]!++;
          if (slot !== o.slot) same = false;
          o.slot = slot;
        }
      }
      if (same) break;
      heads.forEach((h, i) => {
        starts[i] = Array.from({ length: count[i]! }, (_, k) => ringEnd(h.x, h.half - top, h.half, 'b', k, count[i]!));
      });
      for (const e of below) e.at = linksAt(e, e.x);
      const right: number[][] = Array.from({ length: rows }, () => []);
      for (let i = mid; i < cells.length; i += 1) set(i, 1, right);
      // The first few on the one side are in the way on the other as well.
      const left = right.map((list) => list.slice(0, 1));
      for (let i = mid - 1; i >= 0; i -= 1) set(i, -1, left);
    }
    if (!known) lanesKnown.set(key, ends.map(({ x, y }) => ({ x, y })));
    let x1 = Infinity;
    let x2 = -Infinity;
    const lay = [...built.map((b, i) => ({ b, x: ends[i]!.x - b.w / 2, y: ends[i]!.y })), ...branches.map((b, i) => ({ b, x: lefts[i]!, y: foot0 }))];
    for (const { b, x } of lay) {
      x1 = Math.min(x1, x);
      x2 = Math.max(x2, x + b.w);
    }
    return {
      w: x2 - x1, h: Math.max(...lay.map(({ b, y }) => y + b.h)), head: -x1, several: true, over: top,
      tops: lay.flatMap(({ b, x, y }) => (y === 0 ? movedTops(b.tops, x - x1) : [])),
      rows: merged(lay.flatMap(({ b, x, y }) => moved(b.rows, x - x1, y))),
      put(x0, y0) {
        for (const { b, x, y } of lay) b.put(x0 + x - x1, y0 + y);
      },
    };
  };
  /** Groups of several kinds, one under the other. */
  const stackBox = (built: readonly Box[]): Box => {
    let w = 0;
    for (const b of built) w = Math.max(w, b.w);
    const rows: Row[] = [];
    const tops: number[] = [];
    let y = 0;
    for (const b of built) {
      tops.push(y);
      rows.push(...moved(b.rows, (w - b.w) / 2, y));
      y += b.h + KIND_GAP;
    }
    return {
      w, h: y - KIND_GAP, head: w / 2, tops: movedTops(built[0]!.tops, (w - built[0]!.w) / 2), rows, several: true,
      put(x, y0) {
        built.forEach((b, i) => b.put(x + (w - b.w) / 2, y0 + tops[i]!));
      },
    };
  };
  const ringBox = (ring: number): Box => {
    const fig = rings[ring]!;
    return {
      w: fig.w, h: fig.h, head: fig.w / 2, tops: [], rows: [{ y1: 0, y2: fig.h, x1: 0, x2: fig.w }],
      put(x, y) {
        for (const [id, at] of fig.pos) pos.set(id, { x: x + at.x, y: y + at.y });
      },
    };
  };
  /** A unit with nothing above it stands as far down as its rank says:
   *  spines level with a core, not beside the way out. */
  let topRank = 0;
  const itemBox = (item: Item, level: Level): Box => {
    if (item.kind === 'ring') return ringBox(item.ring);
    if (item.kind === 'group' && item.lanes && policy.close && item.owner) return lanesBox(item.cells, item.under ?? [], item.owner, item.rows, level);
    if (item.kind === 'group' && item.down) {
      const b = groupBox(item.cells, item.owner, item.rows, level, item.among, item.lanes);
      const by = item.down * TIER_STEP;
      return { ...b, h: b.h + by, tops: [], rows: moved(b.rows, 0, by), put: (x, y) => b.put(x, y + by) };
    }
    if (item.kind === 'group') return groupBox(item.cells, item.owner, item.rows, level, item.among, item.lanes);
    if (item.kind === 'stack') return stackBox(item.groups.map((g, i) => itemBox(g, { band: `${level.band}+${i}`, depth: level.depth })));
    const u = item.unit;
    const b = unitBox(u, level);
    if (u.parent || cut(u)) return b;
    const by = (u.rank - topRank) * TIER_STEP - (b.up ?? 0);
    return by <= 0 ? b : { ...b, h: b.h + by, tops: [], rows: moved(b.rows, 0, by), put: (x, y) => b.put(x, y + by) };
  };

  interface Band {
    items: readonly Item[];
    boxes: readonly Box[];
    h: number;
    y: number;
    /** Where each box's left edge is, from the head's middle. */
    at: number[];
  }

  interface Shelf {
    box: Box;
    mid: number;
    /** How far under the head's top it starts. */
    drop: number;
    /** How far off the middle of what hangs under it a head stands, as a
     *  part of the width: of this shelf's own head, or with none of the
     *  widest thing on it. */
    lean: number;
  }
  /** Whether a cable runs from what is under one item to another. */
  const cabled = (items: readonly Item[]): boolean => {
    const at = new Map<Unit, number>();
    items.forEach((item, i) => {
      const walk = item.kind === 'ring' ? s.rings[item.ring]!.map((id) => s.unitOf.get(id)!) : [...unitsOf(item)];
      for (let k = 0; k < walk.length; k += 1) {
        at.set(walk[k]!, i);
        walk.push(...kids(walk[k]!), ...besides(walk[k]!));
      }
    });
    for (const [u, i] of at) {
      for (const m of u.members) for (const o of s.adj.get(m)!) if ((at.get(s.unitOf.get(o)!) ?? i) !== i) return true;
    }
    return false;
  };
  const isAside = (item: Item) => (item.kind === 'group' || item.kind === 'stack') && item.aside === true;
  /** Bands of branches, as even in width as they can be made; what is no
   *  branch stays in the first. */
  const partition = (items: readonly Item[], widths: readonly number[], limit: number, least: number): number[] | null => {
    const total = widths.reduce((sum, w) => sum + w + PART_GAP, -PART_GAP);
    const branches = items.map((_, i) => i).filter((i) => !isAside(items[i]!));
    if (total <= limit || branches.length < 2) return null;
    const taken = items.reduce((sum, item, i) => sum + (isAside(item) ? widths[i]! + PART_GAP : 0), 0);
    const fill = (most: number): number[] => {
      const out: number[] = items.map(() => 0);
      let band = 0;
      let used = taken;
      let held = 0;
      for (const i of branches) {
        const w = widths[i]!;
        // Never one branch by itself with others under it.
        if (held >= least && used + w > most) {
          band += 1;
          used = 0;
          held = 0;
        }
        held += 1;
        used += w + PART_GAP;
        out[i] = band;
      }
      return out;
    };
    let low = Math.max(...branches.map((i) => widths[i]!));
    let high = Math.max(low, limit);
    const count = Math.max(...fill(high));
    if (count === 0) return null;
    for (let i = 0; i < 16 && high - low > 4; i += 1) {
      const mid = (low + high) / 2;
      if (Math.max(...fill(mid)) <= count) high = mid;
      else low = mid;
    }
    return fill(high);
  };

  /** Where a list is parted so that both halves are as wide as each other. */
  const partOf = (widths: readonly number[]): number => {
    const all = widths.reduce((sum, w) => sum + w, 0);
    let run = 0;
    let part = 0;
    let least = Infinity;
    for (let k = 0; k <= widths.length; k += 1) {
      const off = Math.abs(all - 2 * run);
      if (off < least - 1) {
        least = off;
        part = k;
      }
      run += widths[k] ?? 0;
    }
    return part;
  };

  /**
   * The boxes of a band put as near the head as they can be with every link
   * to a lower band passing between two of them: what is no branch in the
   * middle where there is room for it there, and the branches outward from
   * it, each past the links that would run through it.
   */
  const placeRound = (band: Band, lines: readonly Point[][]): void => {
    const spans = band.boxes.map((m) => m.rows.map((r) => ({ r, over: lines.flatMap((l, n): [number, number, number][] => {
      const span = across(l, band.y + r.y1, band.y + r.y2);
      return span ? [[span[0], span[1], n]] : [];
    }) })));
    /** How far to go on, one way or the other, for box i put at x. */
    const push = (i: number, x: number, way: -1 | 1): number => {
      let by = 0;
      for (const { r, over } of spans[i]!) {
        for (const [low, high] of over) {
          if (high + corridor() <= x + r.x1 || low - corridor() >= x + r.x2) continue;
          by = Math.max(by, way < 0 ? x + r.x2 - (low - corridor()) : high + corridor() - (x + r.x1));
        }
      }
      return by;
    };
    /** How many links would run through box i put at x. */
    const under = (i: number, x: number): number => {
      const hit = new Set<number>();
      for (const { r, over } of spans[i]!) {
        for (const [low, high, l] of over) if (high > x + r.x1 && low < x + r.x2) hit.add(l);
      }
      return hit.size;
    };
    const settle = (i: number, from: number, way: -1 | 1): number => {
      let x = from;
      for (let n = 0; n < 40; n += 1) {
        const by = push(i, x, way);
        if (by <= 0) return x;
        x += way * (by + 0.5);
        if (Math.abs(x - from) > policy.aside) break;
      }
      if (policy.aside === Infinity) return x;
      // Not all of them can pass: where the fewest do not, within reach.
      let best = from;
      let least = Infinity;
      for (let n = 0; n <= 16; n += 1) {
        const at = from + (way * policy.aside * n) / 16;
        const hits = under(i, at);
        if (hits < least) {
          least = hits;
          best = at;
        }
      }
      return best;
    };
    const asides = band.items.map((_, i) => i).filter((i) => isAside(band.items[i]!));
    const branches = band.items.map((_, i) => i).filter((i) => !isAside(band.items[i]!));
    let left = -PART_GAP / 2;
    let right = PART_GAP / 2;
    if (asides.length) {
      const w = asides.reduce((sum, i) => sum + band.boxes[i]!.w + PART_GAP, -PART_GAP);
      let x = -w / 2;
      const at = asides.map((i) => {
        const here = x;
        x += band.boxes[i]!.w + PART_GAP;
        return here;
      });
      if (asides.every((i, k) => push(i, at[k]!, 1) === 0)) {
        asides.forEach((i, k) => {
          band.at[i] = at[k]!;
        });
        left = -w / 2 - PART_GAP;
        right = w / 2 + PART_GAP;
        asides.length = 0;
      }
    }
    // Half the branches each side, by width; what is no branch and has no
    // room in the middle, on the side that has less.
    const width = (list: readonly number[]) => list.reduce((sum, i) => sum + band.boxes[i]!.w + PART_GAP, 0);
    const part = partOf(branches.map((i) => band.boxes[i]!.w + PART_GAP));
    const lefts = branches.slice(0, part).reverse();
    const rights = branches.slice(part);
    if (width(lefts) < width(rights)) lefts.unshift(...[...asides].reverse());
    else rights.unshift(...asides);
    for (const i of lefts) {
      band.at[i] = settle(i, left - band.boxes[i]!.w, -1);
      left = band.at[i]! - PART_GAP;
    }
    for (const i of rights) {
      band.at[i] = settle(i, right, 1);
      right = band.at[i]! + band.boxes[i]!.w + PART_GAP;
    }
  };

  /**
   * What stands under a head, from the head's middle: `heads` are its
   * symbols and those that stand beside it, their middles from its own.
   */
  const shelfOf = (key: Unit | null, items: readonly Item[], heads: readonly Top[], headTall: number, level: Level): Shelf => {
    const below = (band: number): Level => ({ band: band === 0 ? level.band : `${level.band}/${key?.id ?? ''}#${band}`, depth: level.depth + 1 });
    const first = below(0);
    let into = bandsOf.get(key);
    let built: Box[] | null = null;
    if (into === undefined) {
      built = items.map((item) => itemBox(item, first));
      // With no head over them, things cabled to each other stay in one
      // band, since one put under the other would read as hanging off it:
      // while one band of them can be seen at all.
      const whole = built.reduce((sum, b) => sum + b.w + PART_GAP, -PART_GAP);
      into = heads.length === 0 && whole <= CABLED_MOST && cabled(items) ? null : partition(items, built.map((b) => b.w), policy.limit, heads.length ? 2 : 1);
      bandsOf.set(key, into);
    }
    const dropKey = dropAt(level);
    const headHalf = heads.length ? Math.max(...heads.map((h) => h.halfH)) : 0;
    const need = (tops: readonly Top[], several: boolean, over: number): number => {
      if (heads.length === 0) return 0;
      let low = 0;
      for (const t of tops) low = Math.max(low, t.halfH);
      let far = 0;
      for (const t of tops) far = Math.max(far, Math.abs(t.x));
      const middle = Math.max(Math.min(policy.drop, clearance(heads, tops, linked)), Math.min(SLOPE_MOST, SLOPE * far), several ? GRID_DROP : 0);
      // With corners, room for the runs from one of a pair to pass under the
      // name of the other.
      const pairs = drawn === 'cornered' && heads.length > 1 && tops.length > 2 ? PAIR_RUNS : 0;
      return kept(dropKey, Math.max(over, 2 * headHalf + HEAD_DROP + pairs, headTall + PART_GAP, Math.round(middle + headHalf - low)));
    };
    const branches = items.filter((i) => !isAside(i)).length;
    if (!into) {
      built ??= items.map((item) => itemBox(item, first));
      const box = abreast(built, PART_GAP);
      if (branches > 1) fullest = Math.max(fullest, box.w);
      let at = 0;
      const mids = built.map((b) => {
        const m = at + b.head;
        at += b.w + PART_GAP;
        return m;
      });
      const mid = (mids[0]! + mids[mids.length - 1]!) / 2;
      const widest = built.reduce((a, b) => (b.w > a.w ? b : a));
      const lean = heads.length ? Math.abs(mid / box.w - 0.5) : Math.abs(widest.head / widest.w - 0.5) * (widest.w / box.w);
      return { box, mid, lean, drop: need(movedTops(box.tops, -mid), box.several ?? false, box.over ?? 0) };
    }
    const count = Math.max(...into) + 1;
    wrapped += count - 1;
    // Each band by itself, its middle under the head's; then, from the
    // last but one up, parted as far as the links to the lower ones ask.
    const bands: Band[] = Array.from({ length: count }, (_, b) => {
      const mine = items.filter((_, i) => into![i] === b);
      const boxes = mine.map((item) => itemBox(item, below(b)));
      return { items: mine, boxes, h: Math.max(...boxes.map((m) => m.h)), y: 0, at: [] as number[] };
    });
    let y = 0;
    const bandDrop = heads.length ? BAND_DROP : CABLED_DROP;
    for (const band of bands) {
      if (band.boxes.length > 1) fullest = Math.max(fullest, band.boxes.reduce((sum, m) => sum + m.w + PART_GAP, -PART_GAP));
      band.y = y;
      y += band.h + bandDrop;
      let at = 0;
      const lefts = band.boxes.map((b) => {
        const x = at;
        at += b.w + PART_GAP;
        return x;
      });
      const mid = (lefts[0]! + band.boxes[0]!.head + lefts[lefts.length - 1]! + band.boxes[band.boxes.length - 1]!.head) / 2;
      band.at = lefts.map((x) => x - (heads.length ? mid : (at - PART_GAP) / 2));
    }
    const h = y - bandDrop;
    if (heads.length) {
      const headY = -Math.max(levels.get(dropKey) ?? 0, 2 * headHalf + HEAD_DROP) + headHalf;
      const lines: Point[][] = [];
      /** The links from the head to a box of a band, were it put at x. */
      const linesTo = (band: Band, i: number, x: number): Point[][] => {
        const out: Point[][] = [];
        for (const t of band.boxes[i]!.tops) {
          for (const head of heads) {
            if (!linked(head.id, t.id)) continue;
            const ways = waysTo(head.x, headY, head.halfH, x + t.x, band.y + t.halfH, t.halfH);
            // Where not every link can be let pass, room for the corners of
            // one is taken from another.
            out.push(...(policy.own ? [ways[drawn === 'straight' ? 0 : drawn === 'curved' ? 1 : 2]!] : policy.aside === Infinity ? ways : ways.slice(0, 2)));
          }
        }
        return out;
      };
      for (let b = count - 1; b >= 0; b -= 1) {
        const band = bands[b]!;
        if (b < count - 1) placeRound(band, lines);
        if (b === 0) break;
        band.boxes.forEach((_, i) => lines.push(...linesTo(band, i, band.at[i]!)));
      }
    }
    let x1 = Infinity;
    let x2 = -Infinity;
    for (const band of bands) {
      band.boxes.forEach((m, i) => {
        x1 = Math.min(x1, band.at[i]!);
        x2 = Math.max(x2, band.at[i]! + m.w);
      });
    }
    const top = bands[0]!;
    const tops = top.boxes.flatMap((m, i) => movedTops(m.tops, top.at[i]!));
    const several = top.boxes.some((m) => m.several);
    return {
      mid: -x1,
      lean: heads.length ? Math.abs(-x1 / (x2 - x1) - 0.5) : 0,
      drop: need(tops, several, Math.max(...top.boxes.map((m) => m.over ?? 0))),
      box: {
        w: x2 - x1, h, head: -x1, several, tops: movedTops(tops, -x1),
        rows: bands.flatMap((band) => band.boxes.flatMap((m, i) => moved(m.rows, band.at[i]! - x1, band.y))),
        put(x, y0) {
          for (const band of bands) band.boxes.forEach((m, i) => m.put(x + band.at[i]! - x1, y0 + band.y));
        },
      },
    };
  };

  /** A unit that stands beside a head, with its chain over it, a tier's
   *  step up for each. */
  const crownBox = (b: Unit): Box => {
    const own = headBox(b);
    const chain = crownOf(b);
    if (chain.length === 0) return own;
    let w = own.w;
    for (const c of chain) w = Math.max(w, unitW(c));
    return {
      ...own, w, head: w / 2, tops: movedTops(own.tops, (w - own.w) / 2), rows: moved(own.rows, (w - own.w) / 2, 0),
      put(x, y) {
        own.put(x + (w - own.w) / 2, y);
        chain.forEach((c, i) => headBox(c).put(x + (w - unitW(c)) / 2, y - (i + 1) * TIER_STEP));
      },
    };
  };
  /** A head, with what stands beside it on its right and its left in
   *  turn, and its shelf under it. */
  const unitBox = (u: Unit, level: Level): Box => {
    const own = headBox(u);
    const co = besides(u);
    // Several over the same thing (the firewalls and the routers of a border
    // pair) stand together on the one side, over the end it stands at.
    const together = overOne(u);
    const right = co.filter((_, i) => together || i % 2 === 0);
    const lefts = together ? [] : co.filter((_, i) => i % 2 === 1).reverse();
    const rowBoxes = [...lefts.map(crownBox), own, ...right.map(crownBox)];
    let up = 0;
    for (const x of co) up = Math.max(up, crownOf(x).length * TIER_STEP);
    let before = 0;
    for (let i = 0; i < lefts.length; i += 1) before += rowBoxes[i]!.w;
    const line = abreast(rowBoxes, 0);
    const items = itemsOf(u);
    if (items.length === 0) {
      return { ...line, h: up + line.h, head: before + own.head, tops: up ? [] : line.tops, rows: moved(line.rows, 0, up), up, put: (x, y) => line.put(x, y + up) };
    }
    const middle = before + own.head;
    // What cables run past stands beside them.
    const by = co.length ? 0 : (shift.get(u) ?? 0);
    const shelf = shelfOf(u, items, movedTops(line.tops, by - middle), line.h, level);
    // The head's own middle is over the middle of its shelf.
    const left = Math.min(0, shelf.mid - middle + by);
    const w = Math.max(shelf.box.w, shelf.mid - middle + by + line.w) - left;
    const lineAt = shelf.mid - middle + by - left;
    const shelfAt = -left;
    return {
      w,
      h: up + shelf.drop + shelf.box.h,
      head: shelfAt + shelf.mid,
      over: overOf(u, shelf.drop),
      tops: up ? [] : movedTops(line.tops, lineAt),
      rows: [...(up ? [{ y1: 0, y2: up, x1: lineAt, x2: lineAt + line.w }] : []), ...moved(line.rows, lineAt, up), ...moved(shelf.box.rows, shelfAt, up + shelf.drop)],
      up,
      put(x, y) {
        line.put(x + lineAt, y + up);
        shelf.box.put(x + shelfAt, y + up + shelf.drop);
      },
    };
  };

  /** Where the cables that run past each such device run, as the drawing now
   *  stands, and how far aside it has to stand for them: the nearest place
   *  that is clear of all of them, on either side or between two. Whether any
   *  has to stand somewhere else than it does. */
  const stepAside = (): boolean => {
    let any = false;
    for (const [u, cables] of passing) {
      const id = u.members[0]!;
      const at = pos.get(id);
      if (!at || besides(u).length) continue;
      const f = foot(id);
      const now = shift.get(u) ?? 0;
      const column = at.x + f.width / 2 - now;
      const half = Math.max(f.width, f.labelW) / 2 + PASSED_CLEAR[drawn];
      const spans: [number, number][] = [];
      for (const c of cables) {
        const p = pos.get(c.from);
        const q = pos.get(c.to);
        if (!p || !q) continue;
        const [a, b] = [foot(c.from), foot(c.to)];
        const way = waysTo(p.x + a.width / 2, p.y + a.height / 2, a.height / 2, q.x + b.width / 2, q.y + b.height / 2, b.height / 2)[drawn === 'straight' ? 0 : drawn === 'curved' ? 1 : 2]!;
        const span = across(way, at.y - CORNER_CLEAR, at.y + f.slotH);
        if (span) spans.push([span[0] - half - column, span[1] + half - column]);
      }
      // On the side of the one of a pair it is plugged into, where that is
      // not much further.
      const toward = u.parent ? side(u, u.parent) - 1 : 0;
      const far = (x: number) => Math.abs(x) + (toward !== 0 && Math.sign(x) === -toward ? PASSED_SIDE : 0);
      // What is taken from end to end, as one; clear at its ends and between.
      spans.sort((a, b) => a[0] - b[0]);
      const taken: [number, number][] = [];
      for (const [low, high] of spans) {
        const last = taken[taken.length - 1];
        if (last && low < last[1]) last[1] = Math.max(last[1], high);
        else taken.push([low, high]);
      }
      const places = [...(taken.some(([low, high]) => low < 0 && high > 0) ? [] : [0]), ...taken.flat()];
      const to = Math.round(places.reduce((best, x) => (far(x) < far(best) ? x : best), Infinity));
      if (!Number.isFinite(to) || Math.abs(to - now) <= 1) continue;
      shift.set(u, to);
      any = true;
    }
    return any;
  };

  const pieceOf = (key: Unit | null, itemsNow: () => Item[], devices: number): Piece | null => {
    if (devices === 0) return null;
    return {
      devices,
      plan(wanted) {
        policy = wanted;
        levels = new Map();
        bandsOf = new Map();
        itemsCache = new Map();
        const items = itemsNow();
        const heads = key ? movedTops(headBox(key).tops, -unitW(key) / 2) : [];
        const tall = key ? headBox(key).h : 0;
        let shelf: Shelf | null = null;
        shift = new Map();
        // What is kept level is known once everything has been built; and
        // where the cables run that something has to stand beside.
        for (let round = 0; round < (passing.size ? ROUNDS_PASSED : 3); round += 1) {
          asked = new Map();
          wrapped = 0;
          fullest = 0;
          shelf = shelfOf(key, items, heads, tall, { band: '', depth: 0 });
          let same = true;
          for (const [k, v] of asked) if (v > (levels.get(k) ?? 0)) same = false;
          if (passing.size) {
            pos = new Map();
            owner = new Map();
            shelf.box.put(0, 0);
            if (key) heads.forEach((h, i) => pos.set(key.members[i]!, { x: shelf!.mid + h.x - foot(key.members[i]!).width / 2, y: -shelf!.drop }));
            if (stepAside()) same = false;
          }
          if (same) break;
          for (const [k, v] of asked) levels.set(k, Math.max(v, levels.get(k) ?? 0));
        }
        let deepest = 0;
        for (const [k, v] of levels) if (k.endsWith(':d')) deepest = Math.max(deepest, v);
        pos = new Map();
        owner = new Map();
        shelf!.box.put(0, 0);
        return { pos, owner, w: shelf!.box.w, h: shelf!.box.h, mid: shelf!.mid, lean: shelf!.lean, tops: shelf!.box.tops, several: shelf!.box.several ?? false, wrapped, deepest, fullest };
      },
    };
  };
  const countUnder = (u: Unit): number => {
    let n = 0;
    const walk: { u: Unit; own: boolean }[] = [{ u, own: false }];
    for (let i = 0; i < walk.length; i += 1) {
      const at = walk[i]!;
      if (at.own) n += at.u.members.length;
      for (const b of besides(at.u)) {
        n += b.members.length;
        for (const c of crownOf(b)) n += c.members.length;
      }
      for (const k of kids(at.u)) walk.push({ u: k, own: true });
    }
    return n;
  };

  // The forest: the free roots as what stands on one shelf with no head.
  const deep: Item[] = [];
  const cells: Unit[] = [];
  const loose: Unit[] = [];
  const ringSeen = new Set<number>();
  let free = 0;
  const tops = s.roots
    .concat(s.units.filter((u) => cut(u) && !held(u)))
    // What stands beside a unit that stays is placed as a head of its own.
    .concat(s.units.filter((u) => u.besideOf !== null && u.parent === null && held(u.besideOf) && !held(u)));
  for (const r of tops) {
    const ring = s.ringOf.get(r.members[0]!);
    if (ring !== undefined) {
      if (ringSeen.has(ring)) continue;
      ringSeen.add(ring);
      // A ring one of whose members stays is put where that member is.
      if (s.rings[ring]!.some(stays)) continue;
      deep.push({ kind: 'ring', ring });
      free += rings[ring]!.pos.size;
      continue;
    }
    if (held(r) || crowned.has(r)) continue;
    free += r.members.length + countUnder(r);
    if (r.members.length === 1 && s.adj.get(r.members[0]!)!.length === 0) loose.push(r);
    else if (isCell(r)) cells.push(r);
    else deep.push({ kind: 'unit', unit: r });
  }
  // The highest of them is the top; the others start as far under it as
  // their ranks say.
  topRank = Math.min(...deep.map((p) => (p.kind === 'unit' ? p.unit.rank : Infinity)), ...cells.map((c) => c.rank), Infinity);
  if (!Number.isFinite(topRank)) topRank = 0;
  const forest = pieceOf(null, () => {
    const half = Math.ceil(deep.length / 2);
    const items = [...deep.slice(0, half), ...itemsFor(cells, null), ...deep.slice(half)];
    // Devices linked to nothing, a group to each row their ranks put them in.
    for (const rank of [...new Set(loose.map((u) => u.rank))].sort((a, b) => a - b)) {
      const cells = loose.filter((u) => u.rank === rank);
      const down = Math.max(0, rank - topRank);
      items.push({ kind: 'group', cells, owner: null, rows: rowsFor(cells.length, Math.min(policy.across, ROW_LEAST)), ...(down ? { down } : {}) });
    }
    return items;
  }, free);

  const under: BlockPlan['under'] = [];
  const mixed: Unit[] = [];
  let over: BlockPlan['over'] = null;
  const inForest = (u: Unit) => {
    for (let at: Unit | null = u; at; at = at.parent) if (held(at)) return false;
    return true;
  };
  const topLeft = (u: Unit): Point => {
    let x = Infinity;
    let y = Infinity;
    for (const m of u.members) {
      if (!stays(m)) continue;
      const at = standing(m);
      x = Math.min(x, at.x);
      y = Math.min(y, at.y);
    }
    return { x, y };
  };
  const above = (a: Unit, b: Unit): boolean => {
    const pa = topLeft(a);
    const pb = topLeft(b);
    return pa.y < pb.y || (pa.y === pb.y && pa.x < pb.x);
  };
  for (const u of s.units) {
    if (!held(u)) continue;
    if (u.members.some((m) => !stays(m))) mixed.push(u);
    // What hangs off a ring's member is drawn with the ring.
    const piece = s.ringOf.has(u.members[0]!) ? null : pieceOf(u, () => itemsOf(u), countUnder(u));
    if (piece) under.push({ head: u, piece });
    if (u.parent && !held(u.parent) && inForest(u.parent) && !s.ringOf.has(u.parent.members[0]!)) {
      if (!over || above(u, over.child)) over = { parent: u.parent, child: u };
    }
  }
  return { structure: s, forest, over, under, mixed };
}
