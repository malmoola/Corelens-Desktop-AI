/**
 * The fans Hub and spoke is made of: what hangs off a unit, on an arc round
 * that unit, each thing as near the one before it as it can stand with
 * nothing on anything else and with every link from the unit clear of every
 * other device, however the page draws the link: straight, curved or with
 * corners. The arc is let out until all of it fits in the part of the
 * circle there is for it, so a fan is never broken up and nothing in it is
 * put away from the rest.
 *
 * Where that makes a smaller drawing, neighbours stand on two or more arcs
 * in turn, and the link to an outer one passes between two of the inner
 * ones.
 */
import { lineInFan } from './linesDrawn';
import { waysBetween, type LineEnd } from './linksThrough';
import { Ground, segmentHits, type Point, type Rect } from './layoutPieces';

/** One of the devices a fan is drawn round: its room, from their middle. */
export interface FanHead {
  id: string;
  box: Rect;
}

/** A unit of a fan with everything that hangs off it. */
export interface Spoke {
  /** The room each thing takes, from the middle of the unit: the unit's own
   *  devices first, in the order of `ids`. */
  boxes: readonly Rect[];
  ids: readonly string[];
  /** What of it a link of the fan is kept clear of, where that is not all of
   *  it: on a page whose names are not read while all of it is seen, a link
   *  may pass behind a name, and is kept from the symbols alone. */
  solid?: readonly Rect[];
  /** The links to the unit the fan is round: each end from the middle of
   *  the unit it is at. */
  cables: readonly { from: LineEnd; to: LineEnd }[];
}

export interface FanRoom {
  /** The way the middle of the fan points, as an angle on the page. */
  middle: number;
  /** How far to either side of that it may reach. */
  half: number;
  /** The whole circle: the first spoke at `middle`, the rest clockwise. */
  full: boolean;
  /** The least a spoke stands from the middle, and how many times the least
   *  that would do. */
  least: number;
  scale: number;
  /** The spoke that stands straight ahead: a chain goes on in one line. */
  ahead?: number;
  /** Where on the circle each stood the time before, when what hangs off
   *  each was turned to point away from there: it is best kept to. */
  angles?: readonly number[];
  /** Fewer shapes tried: for a large page. */
  brisk?: boolean;
  /** Several arcs are tried however many there are, and round a pair too:
   *  where the links have only the symbols to pass, and only as the page
   *  draws them, with so much kept clear: the end of a link among many
   *  leaves its device a little to one side, and on a slant. */
  close?: { drawn: 'straight' | 'curved' | 'cornered'; gap: number };
  /** One arc and no other shape: for a first idea of where things stand. */
  rough?: boolean;
}

/** Kept clear round everything in a fan, and round a link. */
const CLEAR = 13;
const CABLE_CLEAR = 5;
/** The next place tried is this much of a spoke's own size along the arc,
 *  and the place found is brought back by halves this many times. */
const STEP_PART = 0.3;
const HALVES = 3;
/** How much further out each arc tried is, and how many are: past the
 *  last, some link has nowhere to pass however far out they stand. */
const OUT = 1.18;
const OUT_MOST = 17;
/** What a fan that has room to spare opens each gap by, at the most. */
const LOOSE = 34;
/** All round a unit, so many widths of gap are tried for up to so many
 *  spokes. */
const FILLS = 16;
const FILL_MOST = 40;
/** How much further out, and how often, what is to keep its angle is tried. */
const FIXED_OUT = 1.07;
const FIXED_MOST = 14;
/** How near to that angle: so many steps of so much, to either side. */
const NEAR_STEP = Math.PI / 45;
const NEAR_TRIES = 6;
/** From the devices of one arc to those of the next. */
const ARC_GAP = 26;
/** What is this many times as deep as most of a fan is a branch in it. */
const USUAL = 1.7;
/** Up to this many on one arc whatever comes of it; and every number of
 *  arcs tried past that. */
const ONE_ARC = 7;
const TURNS: readonly number[] = [2, 3, 4, 6];
/** How flat an arc over or under a pair may be, and the fewest it is tried
 *  for; and the fewest all round a unit. */
const FLATS: readonly number[] = [0.8, 0.62, 0.48, 0.36, 0.27];
const BRISK_FLATS: readonly number[] = [0.62];
const FLAT_LEAST = 5;
const FLAT_ROUND = 40;
/** What each further arc counts for, beside the size of the drawing. */
const TURN_COUNTS = 0.12;
/** Past this many the links are only measured straight, and past this many
 *  not at all. */
const WAYS_MOST = 160;
/** Past this many, two arcs are the most tried. */
const MANY = 100;
const LINKS_MOST = 1200;

interface Line extends Bounds {
  from: string;
  to: string;
  line: Point[];
}

interface Bounds {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
}

interface Stand {
  at: Point;
  boxes: Rect[];
  /** What of it links are kept clear of. */
  solid: Rect[];
  lines: Line[];
  /** Round all of its boxes, and round all of its links. */
  room: Bounds;
  reach: Bounds;
}

const apart = (a: Bounds, b: Bounds, gap: number) => a.x1 > b.x2 + gap || b.x1 > a.x2 + gap || a.y1 > b.y2 + gap || b.y1 > a.y2 + gap;

export interface Spread {
  at: Point[];
  radius: number;
  /** Some link has no clear way. */
  blocked?: boolean;
}

const meets = (a: Rect, b: Rect) => a.x < b.x + b.w + CLEAR && b.x < a.x + a.w + CLEAR && a.y < b.y + b.h + CLEAR && b.y < a.y + a.h + CLEAR;

function through(l: Line, b: Rect, gap: number): boolean {
  const r = { x: b.x - gap, y: b.y - gap, w: b.w + 2 * gap, h: b.h + 2 * gap };
  if (l.x2 < r.x || l.x1 > r.x + r.w || l.y2 < r.y || l.y1 > r.y + r.h) return false;
  for (let i = 1; i < l.line.length; i += 1) {
    const p = l.line[i - 1]!;
    const q = l.line[i]!;
    if (segmentHits(p.x, p.y, q.x, q.y, r)) return true;
  }
  return false;
}

/** What the links of a fan are kept clear of: everything; everything but
 *  what hangs off the spoke itself; the devices at either end alone; or
 *  nothing. */
type Clear = 'all' | 'others' | 'heads' | 'none';

function sizeOf(s: Spoke): Bounds {
  const out = { x1: Infinity, y1: Infinity, x2: -Infinity, y2: -Infinity };
  for (const b of s.boxes) {
    out.x1 = Math.min(out.x1, b.x);
    out.y1 = Math.min(out.y1, b.y);
    out.x2 = Math.max(out.x2, b.x + b.w);
    out.y2 = Math.max(out.y2, b.y + b.h);
  }
  return out;
}

function arcs(heads: readonly FanHead[], spokes: readonly Spoke[], room: FanRoom, turns: number, flat: number, most: number, clear: Clear = 'all'): Spread | null {
  const n = spokes.length;
  // The arcs are as far apart as the most of what hangs there is deep: a
  // branch among leaves keeps to the first.
  const sizes = spokes.map(sizeOf);
  const deep = sizes.map((b) => Math.min(b.y2 - b.y1, b.x2 - b.x1));
  const usual = [...deep].sort((a, b) => a - b)[Math.floor(n / 2)]! * USUAL;
  let step = 0;
  let along = 0;
  const arcOf: number[] = [];
  let count = 0;
  for (let i = 0; i < n; i += 1) {
    const d = deep[i]!;
    along += d + CLEAR;
    if (d <= usual) step = Math.max(step, sizes[i]!.y2 - sizes[i]!.y1);
    arcOf.push(d <= usual ? count % turns : 0);
    if (d <= usual) count += 1;
  }
  step += ARC_GAP;
  const kept = 4 * turns + 4;
  const every = n <= WAYS_MOST;
  const gap = room.close?.gap ?? CABLE_CLEAR;
  // How many of the links stand on one side of each device they start at.
  let cables = 0;
  for (const s of spokes) cables += s.cables.length;
  const side = Math.max(1, Math.round((cables / heads.length) * (room.full ? 0.5 : 1)));
  const { middle, half, full } = room;
  // What stands in the middle: the first of a circle, the one ahead of a
  // fan, or the one half of what the fan holds is reached at; and of an
  // even number all alike, two either side of it.
  let first = full ? 0 : (room.ahead ?? -1);
  if (first < 0 && (n % 2 === 1 || Math.max(...deep) > USUAL * Math.min(...deep))) {
    let run = 0;
    for (first = 0; first < n - 1 && run + deep[first]! + CLEAR < along / 2; first += 1) run += deep[first]! + CLEAR;
  }

  const tryAt = (radius: number, extra: number, angles?: readonly number[]): Point[] | null => {
    const stands = new Array<Stand>(n);
    const placed: Stand[] = [];
    const ground = new Ground();
    const probe: Rect = { x: 0, y: 0, w: 0, h: 0 };
    /** A spoke at an angle, or nothing where it cannot stand there. */
    const stand = (i: number, angle: number): Stand | null => {
      const s = spokes[i]!;
      const r = radius + arcOf[i]! * step;
      const at = { x: r * Math.cos(angle), y: r * Math.sin(angle) * flat };
      // Most places tried are taken: nothing is made for one before all of
      // it is known to be clear.
      for (const b of s.boxes) {
        probe.x = b.x + at.x - CLEAR;
        probe.y = b.y + at.y - CLEAR;
        probe.w = b.w + 2 * CLEAR;
        probe.h = b.h + 2 * CLEAR;
        if (ground.hits(probe)) return null;
        for (const h of heads) {
          const k = h.box;
          if (probe.x < k.x + k.w && k.x < probe.x + probe.w && probe.y < k.y + k.h && k.y < probe.y + probe.h) return null;
        }
      }
      const there = (b: Rect): Rect => ({ x: b.x + at.x, y: b.y + at.y, w: b.w, h: b.h });
      const boxes = s.boxes.map(there);
      const solid = s.solid ? s.solid.map(there) : boxes;
      const lines: Line[] = [];
      if (clear !== 'none' && n <= LINKS_MOST) {
        for (const c of s.cables) {
          const to = { ...c.to, x: c.to.x + at.x, y: c.to.y + at.y };
          for (const line of room.close ? [lineInFan(c.from, to, room.close.drawn, (at.x / r + 1) / 2, side, s.cables.indexOf(c), s.cables.length)] : waysBetween(c.from, to, every)) {
            let x1 = Infinity;
            let y1 = Infinity;
            let x2 = -Infinity;
            let y2 = -Infinity;
            for (const p of line) {
              x1 = Math.min(x1, p.x);
              y1 = Math.min(y1, p.y);
              x2 = Math.max(x2, p.x);
              y2 = Math.max(y2, p.y);
            }
            lines.push({ from: c.from.id, to: c.to.id, line, x1, y1, x2, y2 });
          }
        }
      }
      for (const l of lines) {
        for (const h of heads) if (h.id !== l.from && through(l, h.box, gap)) return null;
        for (let k = 0; k < (clear === 'all' ? solid.length : s.ids.length); k += 1) if (s.ids[k] !== l.to && through(l, solid[k]!, gap)) return null;
      }
      const bounds = (list: readonly Bounds[]): Bounds => {
        const out = { x1: Infinity, y1: Infinity, x2: -Infinity, y2: -Infinity };
        for (const b of list) {
          out.x1 = Math.min(out.x1, b.x1);
          out.y1 = Math.min(out.y1, b.y1);
          out.x2 = Math.max(out.x2, b.x2);
          out.y2 = Math.max(out.y2, b.y2);
        }
        return out;
      };
      const size = sizes[i]!;
      const made = { at, boxes, solid, lines, room: { x1: size.x1 + at.x, y1: size.y1 + at.y, x2: size.x2 + at.x, y2: size.y2 + at.y }, reach: bounds(lines) };
      if (clear === 'all' || clear === 'others') for (let k = placed.length - 1; k >= Math.max(0, placed.length - kept); k -= 1) if (inTheWay(made, placed[k]!)) return null;
      return made;
    };
    const inTheWay = (a: Stand, b: Stand): boolean => {
      if (!apart(a.reach, b.room, gap)) for (const l of a.lines) if (!apart(l, b.room, gap)) for (const r of b.solid) if (through(l, r, gap)) return true;
      if (!apart(b.reach, a.room, gap)) for (const l of b.lines) if (!apart(l, a.room, gap)) for (const r of a.solid) if (through(l, r, gap)) return true;
      return false;
    };
    const put = (i: number, s: Stand) => {
      stands[i] = s;
      placed.push(s);
      for (const b of s.boxes) ground.add(b);
    };
    if (angles) {
      for (let i = 0; i < n; i += 1) {
        let s = stand(i, angles[i]!);
        for (let k = 1; !s && k <= NEAR_TRIES; k += 1) s = stand(i, angles[i]! + k * NEAR_STEP) ?? stand(i, angles[i]! - k * NEAR_STEP);
        if (!s) return null;
        put(i, s);
      }
      return stands.map((s) => s.at);
    }
    const tickOf = (i: number) => (STEP_PART * deep[i]!) / radius;
    /** The first place at `from` or past it where a spoke can stand. */
    const find = (i: number, from: number, last: number, way: 1 | -1): { a: number; s: Stand } | null => {
      const tick = tickOf(i);
      for (let a = from; ; a += tick) {
        const end = a >= last;
        let s = stand(i, middle + way * Math.min(a, last));
        if (!s) {
          if (end) return null;
          continue;
        }
        let good = Math.min(a, last);
        let bad = good - tick;
        for (let k = 0; k < HALVES && bad >= from - 1e-9; k += 1) {
          const mid = (good + bad) / 2;
          const t = stand(i, middle + way * mid);
          if (t) {
            s = t;
            good = mid;
          } else bad = mid;
        }
        return { a: good, s };
      }
    };
    // From the middle outward, a spoke to one side and one to the other, so
    // that the two sides come out alike.
    let right: number;
    let left: number;
    let next = 1;
    let prev = n - 1;
    if (full || first >= 0) {
      let off = 0;
      let s = stand(first, middle);
      while (!s && off < half) {
        off = off > 0 ? -off : -off + tickOf(first) / 3;
        s = stand(first, middle + off);
      }
      if (!s) return null;
      put(first, s);
      right = off;
      left = -off;
      if (!full) {
        next = first + 1;
        prev = first - 1;
      }
    } else {
      next = n / 2;
      prev = next - 1;
      let off = extra / 2;
      for (; off <= half; off += Math.min(tickOf(next), tickOf(prev)) / 4) {
        const a = stand(next, middle + off);
        const b = a && stand(prev, middle - off);
        if (!a || !b || a.boxes.some((p) => b.boxes.some((q) => meets(p, q))) || inTheWay(a, b)) continue;
        put(next, a);
        put(prev, b);
        break;
      }
      if (off > half) return null;
      right = off;
      left = off;
      next += 1;
      prev -= 1;
    }
    let toDo = n - placed.length;
    while (toDo > 0) {
      // The side that reaches less far; in a fan, whichever has any left.
      const onRight = full ? right <= left : next < n && (prev < 0 || right <= left);
      const i = onRight ? next : prev;
      const from = onRight ? right : left;
      const last = full ? 2 * Math.PI - (onRight ? left : right) : half;
      const way = onRight ? 1 : -1;
      let got = find(i, from + tickOf(i), last, way);
      if (got && extra > 0) got = find(i, got.a + extra, last, way);
      if (!got) return null;
      const { a } = got;
      put(i, got.s);
      if (onRight) {
        right = a;
        next += 1;
      } else {
        left = a;
        prev -= 1;
      }
      toDo -= 1;
    }
    return stands.map((s) => s.at);
  };

  const fixed = turns === 1 && clear === 'all' && n <= FILL_MOST ? room.angles : undefined;
  if (fixed) {
    for (let r = room.least, i = 0; i < FIXED_MOST; r *= FIXED_OUT, i += 1) {
      const at = tryAt(r * room.scale, 0, fixed);
      if (at) return { at, radius: r * room.scale };
    }
  }
  let radius = Math.max(room.least, (0.6 * along) / turns / (2 * Math.min(half, Math.PI)));
  let at = tryAt(radius, 0);
  const outer = (turns - 1) * step;
  for (let i = 0; !at && i < OUT_MOST && radius * OUT + outer < most; i += 1) {
    radius *= OUT;
    at = tryAt(radius, 0);
  }
  if (!at) return null;
  // And back in, as far as they still fit.
  for (let i = 0, by = Math.sqrt(OUT); i < 2; i += 1, by = Math.sqrt(by)) {
    const nearer = radius / by;
    if (nearer < room.least) continue;
    const got = tryAt(nearer, 0);
    if (!got) continue;
    at = got;
    radius = nearer;
  }
  if (room.scale > 1) {
    radius *= room.scale;
    at = tryAt(radius, 0) ?? at.map((p) => ({ x: p.x * room.scale, y: p.y * room.scale }));
  }
  // What is over is shared out between them.
  let low = 0;
  let high = full ? (2 * Math.PI) / Math.max(1, n) : LOOSE / radius;
  const wide = tryAt(radius, high);
  if (wide) return { at: wide, radius };
  if (full && n <= FILL_MOST) {
    // Round a pair the room that is left is in pieces, and a wider gap may
    // fit where a narrower did not.
    for (let k = FILLS - 1; k > 0; k -= 1) {
      const got = tryAt(radius, (high * k) / FILLS);
      if (got) return { at: got, radius };
    }
    return { at, radius };
  }
  for (let i = 0; i < 6; i += 1) {
    const mid = (low + high) / 2;
    const got = tryAt(radius, mid);
    if (got) {
      at = got;
      low = mid;
    } else high = mid;
  }
  return { at, radius };
}

/** Fans made already in one drawing: most branches of a network are alike. */
export type FanCache = Map<string, Spread>;

/** The fan of a unit: where the middle of each spoke stands, from the
 *  middle of the unit. */
export function spread(heads: readonly FanHead[], spokes: readonly Spoke[], room: FanRoom, cache: FanCache): Spread {
  const at = new Map(heads.map((h, i) => [h.id, i]));
  const rect = (r: Rect) => `${Math.round(r.x)},${Math.round(r.y)},${Math.round(r.w)},${Math.round(r.h)}`;
  const key = [
    room.middle, room.half, room.full, room.least, room.scale, room.rough, room.brisk, room.close?.drawn, room.close?.gap, room.ahead, ...(room.angles ?? []),
    ...heads.map((h) => rect(h.box)),
    ...spokes.map((s) => `${s.boxes.map(rect).join(' ')}|${s.solid ? s.solid.map(rect).join(' ') : ''}|${s.cables.map((c) => `${at.get(c.from.id)}-${s.ids.indexOf(c.to.id)}`).join(' ')}`),
  ].join(';');
  const known = cache.get(key);
  if (known) return known;
  const made = shaped(heads, spokes, room);
  cache.set(key, made);
  return made;
}

function shaped(heads: readonly FanHead[], spokes: readonly Spoke[], room: FanRoom): Spread {
  let best: Spread | null = null;
  let least = Infinity;
  const consider = (made: Spread | null, turns: number) => {
    if (!made) return;
    let x1 = 0;
    let y1 = 0;
    let x2 = 0;
    let y2 = 0;
    made.at.forEach((p, i) => {
      for (const b of spokes[i]!.boxes) {
        x1 = Math.min(x1, p.x + b.x);
        y1 = Math.min(y1, p.y + b.y);
        x2 = Math.max(x2, p.x + b.x + b.w);
        y2 = Math.max(y2, p.y + b.y + b.h);
      }
    });
    const cost = Math.log((x2 - x1 + 200) * (y2 - y1 + 200)) + TURN_COUNTS * (turns - 1);
    if (cost >= least - 1e-9) return;
    least = cost;
    best = made;
  };
  const everything = (clear: Clear) => {
    const one = arcs(heads, spokes, room, 1, 1, Infinity, clear);
    if (room.rough) return one;
    consider(one, 1);
    if (spokes.length > ONE_ARC && (heads.length === 1 || room.close)) {
      // Round a pair two links go to each outer one, and there is no room
      // for both between two inner ones that is worth having. And no further
      // out than those on one arc: that would be no smaller.
      for (const turns of TURNS) if (turns * 3 <= spokes.length && turns <= (spokes.length > MANY && !room.close ? 2 : Infinity)) consider(arcs(heads, spokes, room, turns, 1, one ? one.radius : Infinity, clear), turns);
    }
    // Spokes over or under a pair may stand on an arc flatter than a circle.
    if (spokes.length >= (heads.length > 1 ? FLAT_LEAST : FLAT_ROUND)) for (const flat of spokes.length > MANY || room.brisk ? BRISK_FLATS : FLATS) consider(arcs(heads, spokes, room, 1, flat, one ? one.radius * 1.6 : Infinity, clear), 1);
    return best;
  };
  // For a first idea of a circle, shared out evenly: which way a branch
  // points is not settled yet, and its links may run through it as it is.
  const first = (room.rough && room.full ? everything('heads') : null) ?? everything('all');
  if (first) return first;
  // The same where only the way a branch points is in its own link's way.
  const next = everything('others');
  if (next) return { ...next, blocked: true };
  // Nowhere for some link to pass however far out they stand: with nothing
  // on anything else, and the links clear of the pair they run between, or
  // failing that where they fall.
  const loose = arcs(heads, spokes, room, 1, 1, Infinity, 'heads') ?? arcs(heads, spokes, room, 1, 1, Infinity, 'none');
  if (loose) return { ...loose, blocked: true };
  const span = room.full ? 2 * Math.PI : 2 * room.half;
  let along = 0;
  for (const s of spokes) along += Math.max(...s.boxes.map((b) => 2 * Math.max(Math.abs(b.x), Math.abs(b.x + b.w), Math.abs(b.y), Math.abs(b.y + b.h)))) + CLEAR;
  const radius = Math.max(room.least, along / span) * room.scale;
  return {
    radius,
    blocked: true,
    at: spokes.map((_, i) => {
      const a = room.full ? room.middle + (i * span) / spokes.length : room.middle - room.half + ((i + 0.5) * span) / spokes.length;
      return { x: radius * Math.cos(a), y: radius * Math.sin(a) };
    }),
  };
}
