/**
 * Hub and spoke: one device, or one redundant pair, in the middle and
 * everything else round it, further out for each hop.
 *
 * - The hub is the one device selected, where exactly one is. Otherwise it
 *   is chosen by its part first: of the devices the network branches at
 *   (at least half as many branches as the one with the most, or a switch
 *   over that one; a firewall or a router only where no switch has more),
 *   the one highest up, then the one with the most branches, then the one
 *   fewest hops from everything else, then the first by name. Never the
 *   internet or a provider, while there is anything else.
 * - What hangs off a unit stands in one fan round that unit (`spokes.ts`),
 *   turned away from what it hangs off itself; over or under a pair and
 *   never beside it, where a link to the one would run through the other.
 *   A fan is let out until every link in it is clear of every device. In a
 *   star of more than some 120 units a large fan stands on several arcs, and
 *   its links are kept clear of the symbols where the page draws them and may
 *   pass behind a name.
 * - Clockwise round the hub from twelve: the branch the way out is on, then
 *   half of the others, the hub's own leaves at the bottom, and the other
 *   half. Branches that are cabled to each other stand side by side, so
 *   that such a cable does not cross the middle; otherwise they are in the
 *   order of their names.
 * - A redundant pair stands side by side wherever it is.
 * - A network most of whose switches, routers and firewalls stand on one
 *   ring is drawn as that ring, with a redundant pair that is part of it side
 *   by side at the top, and what hangs off each outside it. A few switches in
 *   a ring among many others are branches like any other.
 * - Each section, and each site where there are sites, is a star of its
 *   own; so is each part of a network not linked to the rest. Devices with
 *   no link at all go in a grid beside them. The stars stand in a row
 *   while that is no wider than three times its height, and past that in
 *   rows, as near the shape of a sheet of paper as they come.
 * - A section stands on the side of the rest, and as far down, as lets the
 *   links between the two pass.
 * - A device that stays where it is (locked, or put there by hand) holds
 *   its star in place, and what hangs off any other device that stays is
 *   fanned out from that one.
 *
 * Nothing here reads a clock or where a free device stood.
 */
import { footprintBox, type Footprint } from './layoutFootprint';
import {
  Ground, TIER_STEP, anyOverlap, besideWhatStays, clearOf, membersAt, originOf, ringFigure,
  type LayoutResult, type LayoutScope, type Point, type Rect,
} from './layoutPieces';
import { TIER_OF_TYPE } from './hierarchyLayout';
import { linesDrawn } from './linesDrawn';
import { uncrossed, type Row } from './uncross';
import { linksOver, linksThrough, mostlyDrawn, waysBetween } from './linksThrough';
import { spread, type FanCache, type Spoke } from './spokes';
import { CLOUDS, EDGE, natural, ringThrough, scopeTiers, structureOf, type Structure, type Unit } from './layoutUnits';

export interface HubScope extends LayoutScope {
  /** The device that is to be the hub of its star. */
  centre?: string;
}

/** The layer of an access switch: what is further down is plugged into the
 *  network and is not part of it. */
const ACCESS = TIER_OF_TYPE['access-switch']!;
/** The fewest places on a ring that is still one with cables across it. */
const RING_WITH_CHORDS = 6;
/** How far to either side of the way it points a fan reaches; and one of
 *  a pair, of straight over it or straight under it. */
const FAN_HALF = Math.PI / 2;
const PAIR_HALF = (58 * Math.PI) / 180;
/** Nearer level than this, what hangs off a pair stands under it. */
const LEVEL = 0.05;
/** The ways a fan may point are so far apart: branches that point nearly
 *  the same way are drawn alike. */
const WAY_STEP = Math.PI / 36;
/** The least from a unit to what hangs off it, but round the hub. */
const FAN_LEAST = 200;
/** How many times a star is laid out: the way each fan points is known from
 *  the time before. More times for a small one, and for one not so small
 *  where some link found no way. */
const ROUNDS = 2;
const ROUNDS_MOST = 4;
const ROUNDS_FEW = 100;
const ROUNDS_SMALL = 200;
/** Of more units than this a star is drawn with its links kept from the
 *  symbols alone. */
const CLOSE_FROM = 120;
/** How far from them; and the second, on a page of up to `EXACT_MOST`
 *  devices, where some link still clips one. */
const CLOSE_GAPS: readonly number[] = [7, 11];
const EXACT_MOST = 160;
/** The shape of the canvas a drawing is seen in, and what every link through
 *  a symbol counts, as a part of all links. */
const SHOWN = { w: 774, h: 694 };
const THROUGH_COUNTS = 24;
/** Among no more leaves than this, the one that goes on stands ahead; among
 *  more, only one that goes on further than its own leaves. */
const AHEAD_OF = 3;
/** The most boxes the room of a branch is measured by, and the grid its
 *  devices are gathered into past that. */
const BOXES_MOST = 90;
const BOXES_GRID = 24;
/** The room of a link in a fan, as boxes along it from so far out. */
const CABLE_FROM = 70;
const CABLE_STEP = 45;
const CABLE_HALF = 8;
/** Between the stars of one block, and between blocks. */
const STAR_GAP = 160;
const BLOCK_GAP = 240;
/** Between one row of blocks and the next, the widest one row of them may
 *  be for its height, and the shape rows of them are made for. */
const BLOCK_ROW_GAP = 240;
const ROW_WIDEST = 3;
const SHEET = 1.414;
/** Up to this many blocks every width a row of them could take is tried;
 *  past it, one width for each number of rows up to `ROWS_MOST`, found in
 *  `ROW_HALVINGS` halvings, so the work grows with the blocks and no
 *  faster. */
const ROWS_EVERY_LIMIT = 40;
const ROWS_MOST = 64;
const ROW_HALVINGS = 24;
/** Up to so many blocks, of up to so many devices, are put another way for
 *  the cables between them, so often; and how far one is let down, as a part
 *  of the room there is under it. */
const PASS_PIECES = 6;
const PASS_DEVICES = 300;
const PASS_ROUNDS = 5;
const PASS_DOWN: readonly number[] = [0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1, 1.25, 1.5, 2];
const PASS_STARTS = 12;
const PASS_FEW = 60;
/** How a star grows when something in it stands on something else. */
const GROW = 1.04;
const GROW_MOST = 12;
/** The links of a star of up to so many devices are measured, and so many
 *  of its fans turned round, at so many sizes, for one that runs through
 *  something. */
const REPAIR_MOST = 120;
const REPAIRS = 8;
const REPAIR_SIZES = 3;
/** How many times a star held in place grows for the sake of its links. */
const GROW_FOR_LINKS = 4;
/** The most devices equal in all but their hops whose hops are counted. */
const HOPS_MOST = 40;
/** Up to this many branches are put in the order of the cables between
 *  them, and while those cables are no more than so many a branch; and up
 *  to so many by trying every order. */
const ORDER_MOST = 40;
const ORDER_ALL = 7;
const ORDER_LINKS = 1.5;
interface Figure {
  pos: Map<string, Point>;
  owner: Map<string, string>;
}

interface Extent {
  x: number;
  y: number;
  w: number;
  h: number;
}

function extentOf(pos: ReadonlyMap<string, Point>, foot: (id: string) => Footprint): Extent {
  let x1 = Infinity;
  let y1 = Infinity;
  let x2 = -Infinity;
  let y2 = -Infinity;
  for (const [id, p] of pos) {
    const f = foot(id);
    x1 = Math.min(x1, p.x);
    y1 = Math.min(y1, p.y);
    x2 = Math.max(x2, p.x + f.width);
    y2 = Math.max(y2, p.y + f.height);
  }
  return { x: x1, y: y1, w: x2 - x1, h: y2 - y1 };
}

interface StarOptions {
  /** The way what hangs off the root points, and how far to either side. */
  middle: number;
  half: number;
  /** All the way round it, clockwise from `middle`. */
  full: boolean;
  /** Where the root's own devices stand, from its middle. */
  rootAt: Map<string, Point>;
  /** The branch the way out is on: it stands where the circle starts. */
  wayOut: Unit | null;
  /** On a page of many: the way it draws its links, which are kept so far
   *  from the symbols, and may pass behind a name. */
  close?: { drawn: 'straight' | 'curved' | 'cornered'; gap: number };
}

/** What hangs off a unit, drawn: where everything under it stands and the
 *  room it takes, both from the middle of the unit. */
interface Fan {
  boxes: Rect[];
  /** Where the middle of each unit that hangs off it is. */
  kids: Point[];
}

/** The boxes of a figure, in fewer where there are many: a grid laid over
 *  them, and each run of its cells that holds something as one box. */
function fewer(boxes: readonly Rect[]): Rect[] {
  if (boxes.length <= BOXES_MOST) return [...boxes];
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
  const w = Math.max(1, (x2 - x1) / BOXES_GRID);
  const h = Math.max(1, (y2 - y1) / BOXES_GRID);
  const last = BOXES_GRID - 1;
  const rows = Array.from({ length: BOXES_GRID }, () => new Array<{ y1: number; y2: number } | undefined>(BOXES_GRID));
  for (const b of boxes) {
    for (let r = Math.min(last, Math.floor((b.y - y1) / h)); r <= Math.min(last, Math.floor((b.y + b.h - y1) / h)); r += 1) {
      for (let c = Math.min(last, Math.floor((b.x - x1) / w)); c <= Math.min(last, Math.floor((b.x + b.w - x1) / w)); c += 1) {
        const top = Math.max(b.y, y1 + r * h);
        const foot = Math.min(b.y + b.h, y1 + (r + 1) * h);
        const at = rows[r]![c];
        rows[r]![c] = at ? { y1: Math.min(at.y1, top), y2: Math.max(at.y2, foot) } : { y1: top, y2: foot };
      }
    }
  }
  const out: Rect[] = [];
  for (const row of rows) {
    let from = 0;
    while (from < BOXES_GRID) {
      if (!row[from]) {
        from += 1;
        continue;
      }
      let to = from;
      let top = Infinity;
      let foot = -Infinity;
      for (; to < BOXES_GRID && row[to]; to += 1) {
        top = Math.min(top, row[to]!.y1);
        foot = Math.max(foot, row[to]!.y2);
      }
      out.push({ x: x1 + from * w, y: top, w: (to - from) * w, h: foot - top });
      from = to;
    }
  }
  return out;
}

/**
 * One star, from its root's middle: what hangs off each unit in one fan
 * round that unit, turned away from the unit it hangs off itself.
 *
 * A pair stands side by side, so what hangs off it stands over it or under
 * it, whichever is further from the root: anywhere to the side, the link
 * from the one would run through the other.
 */
function star(s: Structure, root: Unit, kidsOf: (u: Unit) => readonly Unit[], foot: (id: string) => Footprint, options: StarOptions, scale: number, turned: ReadonlySet<Unit>, cache: FanCache): Figure {
  const order = [root];
  const parent = new Map<Unit, Unit>();
  for (let i = 0; i < order.length; i += 1) {
    for (const k of kidsOf(order[i]!)) {
      parent.set(k, order[i]!);
      order.push(k);
    }
  }
  const weight = new Map<Unit, number>();
  for (let i = order.length - 1; i >= 0; i -= 1) {
    const u = order[i]!;
    let n = 0;
    for (const k of kidsOf(u)) n += weight.get(k)!;
    weight.set(u, Math.max(1, n));
  }
  /** What hangs off a unit in its order round it, clockwise: off the root the branch
   *  the way out is on, half the others, the root's own leaves opposite
   *  the way out, and the other half; off anything else as it is listed. */
  const listed = new Map<Unit, Unit[]>();
  const ahead = new Map<Unit, Unit>();
  for (const u of order) {
    const kids = kidsOf(u);
    if (u !== root || !options.full) {
      // One that goes on stands ahead of what ends here.
      const on = kids.filter((k) => kidsOf(k).length > 0);
      const ends = kids.filter((k) => kidsOf(k).length === 0);
      const side = Math.ceil(ends.length / 2);
      const one = on.length === 1 && (ends.length <= AHEAD_OF || kidsOf(on[0]!).some((k) => kidsOf(k).length > 0)) ? on[0]! : null;
      const list = one ? [...ends.slice(0, side), one, ...ends.slice(side)] : [...kids];
      listed.set(u, turned.has(u) ? list.reverse() : list);
      if (one) ahead.set(u, one);
      continue;
    }
    const first = options.wayOut && kids.includes(options.wayOut) ? [options.wayOut] : [];
    const rest = kids.filter((k) => k !== options.wayOut);
    const deep = rest.filter((k) => kidsOf(k).length > 0);
    const half = Math.ceil(deep.length / 2);
    listed.set(u, [...first, ...deep.slice(0, half), ...rest.filter((k) => kidsOf(k).length === 0), ...deep.slice(half)]);
  }
  const ends = (u: Unit) => {
    if (u === root) return u.members.map((id) => ({ id, ...options.rootAt.get(id)!, half: foot(id).height / 2 }));
    const out: { id: string; x: number; y: number; half: number }[] = [];
    membersAt(u, 0, 0, foot, (id, p) => out.push({ id, x: p.x + foot(id).width / 2, y: p.y + foot(id).height / 2, half: foot(id).height / 2 }));
    return out;
  };
  const endsOf = new Map(order.map((u) => [u, ends(u)]));
  const own = (u: Unit): Rect[] => endsOf.get(u)!.map((e) => footprintBox({ x: e.x - foot(e.id).width / 2, y: e.y - foot(e.id).height / 2 }, foot(e.id)));

  const symbols = (u: Unit): Rect[] => endsOf.get(u)!.map((e) => ({ x: e.x - foot(e.id).width / 2, y: e.y - foot(e.id).height / 2, w: foot(e.id).width, h: foot(e.id).height }));

  // The way each unit's fan points: first by its share of the fan it stands
  // in, then by where it came to stand.
  const way = new Map<Unit, number>([[root, options.middle]]);
  const roomOf = (u: Unit): { middle: number; half: number } => {
    if (u === root) return { middle: options.middle, half: options.full ? Math.PI : options.half };
    const out = Math.round(way.get(u)! / WAY_STEP) * WAY_STEP;
    if (u.members.length === 1) return { middle: out, half: FAN_HALF };
    return { middle: Math.sin(out) < -LEVEL ? -Math.PI / 2 : Math.PI / 2, half: PAIR_HALF };
  };
  for (const u of order) {
    const kids = listed.get(u)!;
    if (kids.length === 0) continue;
    const { middle, half } = roomOf(u);
    let total = 0;
    for (const k of kids) total += Math.sqrt(weight.get(k)!);
    let at = u === root && options.full ? -Math.sqrt(weight.get(kids[0]!)!) / 2 : 0;
    const from = u === root && options.full ? middle : middle - half;
    for (const k of kids) {
      const w = Math.sqrt(weight.get(k)!);
      way.set(k, from + ((at + w / 2) / total) * 2 * half);
      at += w;
    }
  }

  const fans = new Map<Unit, Fan>();
  /** The way each unit's fan was made to point. */
  const pointed = new Map<Unit, number>();
  const rounds = order.length <= ROUNDS_FEW ? ROUNDS_MOST : ROUNDS;
  for (let round = 0, blocked = false; round < rounds || (blocked && order.length <= ROUNDS_SMALL && round < ROUNDS_MOST); round += 1) {
    blocked = false;
    for (let i = order.length - 1; i >= 0; i -= 1) {
      const u = order[i]!;
      const kids = listed.get(u)!;
      const mine = own(u);
      if (kids.length === 0) {
        fans.set(u, { boxes: mine, kids: [] });
        continue;
      }
      const heads = endsOf.get(u)!;
      const room = roomOf(u);
      pointed.set(u, room.middle);
      const whole = u === root && options.full;
      // A fan that opens downward reads from left to right like any other.
      const list = !whole && Math.sin(room.middle) > 0 ? [...kids].reverse() : kids;
      const cablesOf = new Map(kids.map((k) => [k, endsOf.get(k)!.flatMap((to) => heads.flatMap((from) => Array.from({ length: options.close ? s.cables(from.id, to.id) : Math.min(1, s.cables(from.id, to.id)) }, () => ({ from, to }))))]));
      const spokes: Spoke[] = list.map((k) => ({
        boxes: fans.get(k)!.boxes,
        ...(options.close ? { solid: [...symbols(k), ...fans.get(k)!.boxes.slice(k.members.length)] } : {}),
        ids: k.members,
        cables: cablesOf.get(k)!,
      }));
      let wide = 0;
      for (const h of heads) wide = Math.max(wide, Math.abs(h.x) + foot(h.id).slotW / 2);
      const made = spread(heads.map((h, k) => ({ id: h.id, box: mine[k]! })), spokes, {
        ...room,
        full: whole,
        least: u === root ? Math.max(TIER_STEP, wide + 150) : FAN_LEAST,
        scale,
        rough: round + 1 < rounds,
        brisk: order.length > ROUNDS_SMALL || options.close !== undefined,
        ...(options.close ? { close: options.close } : {}),
        ...(whole && round > 0 ? { angles: list.map((k) => way.get(k)!) } : {}),
        ...(ahead.has(u) ? { ahead: list.indexOf(ahead.get(u)!) } : {}),
      }, cache);
      blocked ||= made.blocked ?? false;
      const at = new Map(list.map((k, j) => [k, made.at[j]!]));
      const under: Rect[] = [];
      for (const k of kids) {
        const p = at.get(k)!;
        for (const b of fans.get(k)!.boxes) under.push({ x: b.x + p.x, y: b.y + p.y, w: b.w, h: b.h });
        // The links to it are the fan's room as well, as they are drawn.
        for (const c of cablesOf.get(k)!) {
          const line = waysBetween(c.from, { ...c.to, x: c.to.x + p.x, y: c.to.y + p.y });
          const drawn = line[Math.min(1, line.length - 1)]!;
          for (let j = 1; j < drawn.length; j += 1) {
            const p1 = drawn[j - 1]!;
            const p2 = drawn[j]!;
            const parts = Math.ceil(Math.hypot(p2.x - p1.x, p2.y - p1.y) / CABLE_STEP);
            for (let i = 0; i < parts; i += 1) {
              const x = p1.x + ((p2.x - p1.x) * i) / parts;
              const y = p1.y + ((p2.y - p1.y) * i) / parts;
              if (Math.hypot(x, y) > CABLE_FROM) under.push({ x: x - CABLE_HALF, y: y - CABLE_HALF, w: 2 * CABLE_HALF, h: 2 * CABLE_HALF });
            }
          }
        }
      }
      fans.set(u, { boxes: [...mine, ...fewer(under)], kids: kids.map((k) => at.get(k)!) });
    }
    if (round + 1 < rounds || (blocked && order.length <= ROUNDS_SMALL)) {
      // From the root outward: a unit that now points another way than its
      // fan was made for takes what hangs off it round with it.
      for (const u of order) {
        const kids = listed.get(u)!;
        if (kids.length === 0) continue;
        const was = pointed.get(u)!;
        const now = roomOf(u).middle;
        kids.forEach((k, j) => {
          const at = fans.get(u)!.kids[j]!;
          const a = Math.atan2(at.y, at.x);
          way.set(k, u.members.length > 1 && u !== root ? (Math.abs(now - was) < 1e-6 ? a : -a) : a + now - was);
        });
      }
    }
  }

  const pos = new Map<string, Point>();
  const owner = new Map<string, string>();
  const middle = new Map<Unit, Point>([[root, { x: 0, y: 0 }]]);
  for (const u of order) {
    const here = middle.get(u)!;
    listed.get(u)!.forEach((k, j) => {
      const by = fans.get(u)!.kids[j]!;
      const at = { x: here.x + by.x, y: here.y + by.y };
      middle.set(k, at);
      membersAt(k, at.x, at.y, foot, (id, p) => pos.set(id, { x: Math.round(p.x), y: Math.round(p.y) }));
      for (const m of k.members) owner.set(m, u.id);
    });
  }
  return { pos, owner };
}

export function hubLayout(scope: HubScope): LayoutResult {
  const byId = new Map(scope.devices.map((d) => [d.id, d]));
  const foot = (id: string) => byId.get(id)!.foot;
  const stays = (id: string) => byId.get(id)!.fixed;
  const where = (id: string): Point => ({ x: byId.get(id)!.x, y: byId.get(id)!.y });
  const tiers = scopeTiers(scope.devices, scope.links);
  const result: LayoutResult = { positions: new Map(), unitOf: new Map(), owner: new Map(), blockOf: new Map(), tiers: new Set(tiers.values()).size };
  if (scope.devices.length === 0) return result;

  const ground = new Ground();
  for (const o of scope.obstacles) ground.add(o);
  for (const d of scope.devices) if (d.fixed) ground.add(footprintBox(d, d.foot));
  const at = (id: string): Point => (stays(id) ? where(id) : result.positions.get(id)!);
  const settle = (pos: ReadonlyMap<string, Point>, owner: ReadonlyMap<string, string>) => {
    for (const [id, p] of pos) {
      if (stays(id) || result.positions.has(id)) continue;
      result.positions.set(id, p);
      ground.add(footprintBox(p, foot(id)));
    }
    for (const [id, o] of owner) result.owner.set(id, o);
  };

  const drawn = mostlyDrawn(scope.links);
  const cache: FanCache = new Map();
  const rowsOfUnits: Row[] = [];
  /** What stands side by side, block by block, where nothing holds it. */
  const composite: { figures: Figure[]; pad?: { left: number; right: number; top: number; bottom: number } }[] = [];

  scope.blocks.forEach((block, index) => {
    for (const id of block.ids) result.blockOf.set(id, index);
    const s = structureOf(block.ids.map((id) => byId.get(id)!), scope.links, { tiers, root: scope.root, twins: true });
    for (const [id, u] of s.unitOf) result.unitOf.set(id, u.id);
    for (const u of s.units) if (u.members.length > 1) rowsOfUnits.push({ members: u.members, adj: s.adj });
    const held = (u: Unit) => u.members.some(stays);
    const links = new Map<Unit, Map<Unit, number>>(s.units.map((u) => [u, new Map()]));
    for (const u of s.units) {
      for (const m of u.members) {
        for (const o of s.adj.get(m)!) {
          const v = s.unitOf.get(o)!;
          if (v !== u) links.get(u)!.set(v, (links.get(u)!.get(v) ?? 0) + 1);
        }
      }
    }
    const byName = (a: Unit, b: Unit) => natural(s.unitName(a), s.unitName(b));
    // The parts of the block that are linked together, largest first.
    const seen = new Set<Unit>();
    const parts: Unit[][] = [];
    const loose: Unit[] = [];
    for (const start of [...s.units].sort(byName)) {
      if (seen.has(start)) continue;
      seen.add(start);
      const comp = [start];
      for (let i = 0; i < comp.length; i += 1) {
        for (const v of links.get(comp[i]!)!.keys()) {
          if (!seen.has(v)) {
            seen.add(v);
            comp.push(v);
          }
        }
      }
      if (comp.length === 1) loose.push(start);
      else parts.push(comp);
    }
    const sizeOf = (comp: readonly Unit[]) => comp.reduce((n, u) => n + u.members.length, 0);
    parts.sort((a, b) => sizeOf(b) - sizeOf(a) || byName(a[0]!, b[0]!));
    const figures: Figure[] = [];

    /** The unit a part of the network is drawn round. */
    const hubOf = (comp: readonly Unit[]): Unit => {
      const clouds = comp.filter((u) => !u.members.every((m) => CLOUDS.has(byId.get(m)!.deviceType)));
      const all = clouds.length ? clouds : comp;
      // What a unit branches to: neighbours with something further on them.
      // A switch with twenty cameras is the end of one branch, not the
      // middle of the network; where nothing is further on, all it has.
      const further = new Map(all.map((u) => [u, [...links.get(u)!.keys()].filter((v) => links.get(v)!.size > 1).length]));
      let most = 0;
      for (const n of further.values()) most = Math.max(most, n);
      const count = (u: Unit) => (most >= 2 ? further.get(u)! : links.get(u)!.size);
      let top = 0;
      for (const u of all) top = Math.max(top, count(u));
      const tierOf = (u: Unit) => s.tier.get(u.members[0]!)!;
      // A firewall or a router is on the way to the middle of a network and
      // not the middle, where a switch has more branches than it has.
      let switched = 0;
      const edge = (u: Unit) => u.members.every((m) => EDGE.has(byId.get(m)!.deviceType));
      for (const u of all) if (!edge(u)) switched = Math.max(switched, count(u));
      // And a switch over the one with the most, that parts to others too, is
      // nearer the middle than that one, however many its branches are: a core
      // over a building of twenty switches with access points of their own.
      const over = (u: Unit) => !edge(u) && count(u) >= 2 && [...links.get(u)!.keys()].some((v) => count(v) === top && tierOf(v) > tierOf(u));
      const candidates = all.filter((u) => (count(u) * 2 >= top || over(u)) && !(edge(u) && switched > count(u))).sort((a, b) => tierOf(a) - tierOf(b) || count(b) - count(a) || byName(a, b));
      const first = candidates[0]!;
      const equal = candidates.filter((u) => tierOf(u) === tierOf(first) && count(u) === count(first)).slice(0, HOPS_MOST);
      if (equal.length === 1) return first;
      const far = (u: Unit) => {
        const d = new Map<Unit, number>([[u, 0]]);
        const q = [u];
        for (let i = 0; i < q.length; i += 1) {
          for (const v of links.get(q[i]!)!.keys()) {
            if (d.has(v)) continue;
            d.set(v, d.get(q[i]!)! + 1);
            q.push(v);
          }
        }
        return d.get(q[q.length - 1]!)!;
      };
      let best = first;
      let least = Infinity;
      for (const u of equal) {
        const hops = far(u);
        if (hops < least) {
          least = hops;
          best = u;
        }
      }
      return best;
    };

    /**
     * What stands round a hub: the branch the way out is on, which goes at
     * twelve, and the others clockwise from it, the ones cabled to each
     * other side by side where such cables are few.
     */
    const aroundOf = (hub: Unit, kids: ReadonlyMap<Unit, readonly Unit[]>): { wayOut: Unit | null; branches: Unit[] } => {
      const own = [...kids.get(hub)!];
      const branchOf = new Map<Unit, Unit>();
      const highest = new Map<Unit, number>();
      for (const b of own) {
        const walk = [b];
        let key = Infinity;
        for (let i = 0; i < walk.length; i += 1) {
          branchOf.set(walk[i]!, b);
          key = Math.min(key, walk[i]!.key);
          walk.push(...kids.get(walk[i]!)!);
        }
        highest.set(b, key);
      }
      let wayOut: Unit | null = null;
      for (const b of own) if (highest.get(b)! < hub.key && (!wayOut || highest.get(b)! < highest.get(wayOut)!)) wayOut = b;
      const deep = own.filter((b) => b !== wayOut && kids.get(b)!.length > 0);
      const between = new Map<string, number>();
      for (const [u, b] of branchOf) {
        for (const v of links.get(u)!.keys()) {
          const c = branchOf.get(v);
          if (!c || c === b || own.indexOf(b) > own.indexOf(c)) continue;
          const key = `${own.indexOf(b)} ${own.indexOf(c)}`;
          between.set(key, (between.get(key) ?? 0) + 1);
        }
      }
      if (between.size === 0 || deep.length < 3 || deep.length > ORDER_MOST || between.size > ORDER_LINKS * own.length) return { wayOut, branches: own };
      const pairs = [...between].map(([key, n]) => {
        const [a, b] = key.split(' ').map(Number) as [number, number];
        return { a: own[a]!, b: own[b]!, n };
      });
      // How far round the circle the cables between branches reach: one
      // from side to side, through the middle, counts far more than two
      // that each pass one branch.
      const round = wayOut ? [wayOut, ...deep] : [...deep];
      const cost = (order: readonly Unit[]) => {
        const at = new Map(order.map((u, i) => [u, i]));
        let sum = 0;
        for (const p of pairs) {
          const a = at.get(p.a);
          const b = at.get(p.b);
          if (a === undefined || b === undefined) continue;
          const d = Math.abs(a - b);
          sum += (Math.min(d, order.length - d) - 1) ** 2 * p.n;
        }
        return sum;
      };
      const from = wayOut ? 1 : 0;
      let order = round;
      let least = cost(order);
      const consider = (tried: Unit[]): boolean => {
        const c = cost(tried);
        if (c >= least) return false;
        least = c;
        order = tried;
        return true;
      };
      if (deep.length <= ORDER_ALL) {
        // Few enough to try every order, that of the names first.
        const walk = (head: readonly Unit[], rest: readonly Unit[]) => {
          if (least === 0) return;
          if (rest.length === 0) consider([...head]);
          rest.forEach((u, i) => walk([...head, u], rest.filter((_, k) => k !== i)));
        };
        walk(round.slice(0, from), deep);
      } else {
        // One branch at a time is taken out and put where that shortens
        // them, and a run of them turned round, from the order of the
        // names, until nothing helps.
        for (let pass = 0, better = true; better && pass < order.length && least > 0; pass += 1) {
          better = false;
          for (let i = from; i < order.length; i += 1) {
            for (let k = from; k < order.length; k += 1) {
              if (k === i) continue;
              const rest = order.filter((_, n) => n !== i);
              if (consider([...rest.slice(0, k), order[i]!, ...rest.slice(k)])) better = true;
              if (k > i && consider([...order.slice(0, i), ...order.slice(i, k + 1).reverse(), ...order.slice(k + 1)])) better = true;
            }
          }
        }
      }
      const placed = order.slice(from);
      return { wayOut, branches: [...own.filter((b) => !placed.includes(b)), ...placed] };
    };

    /**
     * A part of the network drawn as a ring, where most of what its hosts
     * plug into stands on one: null where it does not.
     */
    const ringOf = (comp: readonly Unit[], within: readonly string[]): Figure | null => {
      // Two switches half way round a ring from its way out feed the same
      // switch beyond them and are no pair: what counts for one here are
      // devices cabled to each other, or said to be a pair.
      const paired = (u: Unit) => u.members.length === 1 || u.members.every((m) => u.members.some((o) => o !== m && (s.adj.get(m)!.includes(o) || (byId.get(m)!.pair !== undefined && byId.get(m)!.pair === byId.get(o)!.pair))));
      const units = comp.flatMap((u) => (paired(u) ? [u] : u.members.map((m): Unit => ({ ...u, id: m, members: [m] })))).sort(byName);
      const at = new Map(units.flatMap((u) => u.members.map((m) => [m, u] as const)));
      const next = new Map(units.map((u) => [u, new Set(u.members.flatMap((m) => s.adj.get(m)!.map((o) => at.get(o)!)).filter((v) => v !== u))]));
      // What hangs off it, taken away from the ends inward.
      const left = new Map([...next].map(([u, set]) => [u, new Set(set)]));
      const queue = units.filter((u) => left.get(u)!.size <= 1);
      const out = new Set(queue);
      for (const u of queue) {
        for (const v of left.get(u)!) {
          left.get(v)!.delete(u);
          if (!out.has(v) && left.get(v)!.size <= 1) {
            out.add(v);
            queue.push(v);
          }
        }
      }
      const core = units.filter((u) => !out.has(u));
      // Most of the network, whatever its hosts come to, and not a small
      // ring on the way.
      const network = within.filter((id) => (TIER_OF_TYPE[byId.get(id)!.deviceType] ?? 0) <= ACCESS).length;
      const count = core.reduce((n, u) => n + u.members.length, 0);
      if (core.length < 4 || count * 2 <= network) return null;
      const known = new Map(core.map((u) => [u.id, u]));
      const found = ringThrough([...known.keys()], (id) => [...next.get(known.get(id)!)!].filter((v) => known.has(v.id)).map((v) => v.id), (id) => s.unitName(known.get(id)!));
      if (!found) return null;
      let cycle = found.map((id) => known.get(id)!);
      // A few devices with a cable across are two spines and their leaves, or
      // a core and what is cabled to both of it, as much as they are a ring.
      let cables = 0;
      for (const u of core) for (const v of next.get(u)!) if (known.has(v.id)) cables += 0.5;
      if (cycle.length < RING_WITH_CHORDS && cables > cycle.length) return null;
      const layer = cycle.map((u) => s.tier.get(u.members[0]!)!);
      // Nor is it a ring where every cable goes from one layer to another and
      // the way round is once down and once up: that is two ways from the top
      // to the bottom (the way out, two routers, the core under both), and
      // those half way stand side by side. Nor are two of one layer on the
      // same two of another. Between switches whose part nobody knows the
      // layers are only how far each is from the way out, and say nothing.
      const partKnown = (i: number) => byId.get(cycle[i]!.members[0]!)!.deviceType !== 'generic';
      const sides = cycle.map((_, i) => [(i + 1) % cycle.length, (i + cycle.length - 1) % cycle.length]);
      const layered = cycle.every((_, i) => sides[i]!.every((k) => layer[k] !== layer[i] && (partKnown(i) || partKnown(k))));
      const tops = layer.filter((l, i) => sides[i]!.every((k) => layer[k]! > l)).length;
      if (layered && (tops === 1 || cycle.length === 4)) return null;
      if (cycle.length === 4 && layer[0] === layer[2] && layer[1] === layer[3] && layer[0] !== layer[1]) return null;
      const meets = (m: string, u: Unit) => u.members.some((o) => s.adj.get(m)!.includes(o));
      // The two of a pair in the order the ring goes through them: the one
      // cabled to what comes before, then the one cabled to what comes after.
      const through = (u: Unit, i: number): string[] => {
        const pull = (m: string) => Number(meets(m, cycle[(i + 1) % cycle.length]!)) - Number(meets(m, cycle[(i + cycle.length - 1) % cycle.length]!));
        return [...u.members].sort((a, b) => pull(a) - pull(b));
      };
      // One of them is at the top, and stands there in the order of its names.
      const head = cycle.findIndex((u) => u.members.length > 1);
      if (head >= 0) {
        cycle = [...cycle.slice(head), ...cycle.slice(0, head)];
        if (through(cycle[0]!, 0)[0] !== cycle[0]!.members[0]) cycle = [cycle[0]!, ...cycle.slice(1).reverse()];
      }
      const members = cycle.map(through);
      // What was taken away hangs off what it was taken from.
      const hangs = new Map<Unit, Unit[]>(units.map((u) => [u, []]));
      const placed = new Set(core);
      const walk = [...core];
      for (const u of walk) {
        for (const v of [...next.get(u)!].sort(byName)) {
          if (placed.has(v)) continue;
          placed.add(v);
          hangs.get(u)!.push(v);
          walk.push(v);
        }
      }
      const fig = ringFigure(members, foot, (id) => (at.get(id)!.members[0] === id ? hangs.get(at.get(id)!)! : []), (u) => hangs.get(u)!);
      return { pos: fig.pos, owner: new Map() };
    };

    for (const comp of parts) {
      // A pair with one member that stays: the other beside it.
      for (const u of comp) settle(besideWhatStays(u.members, stays, where, foot, ground), new Map());
      const anyHeld = comp.some(held);
      const chosen = scope.centre !== undefined ? s.unitOf.get(scope.centre) : undefined;
      const centre = chosen && comp.includes(chosen) ? chosen : null;

      // A ring, with what hangs off it outside it.
      const ring = !anyHeld && !centre ? ringOf(comp, block.ids) : null;
      if (ring) {
        figures.push(ring);
        continue;
      }

      // The hub.
      const hub = centre ?? hubOf(comp);
      // Hops from the hub, and what each unit hangs off.
      const level = new Map<Unit, number>([[hub, 0]]);
      const order = [hub];
      for (let i = 0; i < order.length; i += 1) {
        for (const v of links.get(order[i]!)!.keys()) {
          if (!level.has(v)) {
            level.set(v, level.get(order[i]!)! + 1);
            order.push(v);
          }
        }
      }
      const parentOf = new Map<Unit, Unit>();
      const kidsAll = new Map<Unit, Unit[]>(comp.map((u) => [u, []]));
      for (const u of order) {
        if (u === hub) continue;
        let best: Unit | null = null;
        let most = 0;
        for (const [v, n] of links.get(u)!) {
          if (level.get(v) !== level.get(u)! - 1) continue;
          if (!best || n > most || (n === most && byName(v, best) < 0)) {
            best = v;
            most = n;
          }
        }
        parentOf.set(u, best!);
        kidsAll.get(best!)!.push(u);
      }
      for (const list of kidsAll.values()) list.sort(byName);
      const { wayOut, branches } = aroundOf(hub, kidsAll);
      kidsAll.set(hub, branches);
      // What holds the star in place: the unit that stays nearest the hub.
      const anchor = anyHeld
        ? [...comp].filter(held).sort((a, b) => level.get(a)! - level.get(b)! || byName(a, b))[0]!
        : null;
      const cut = (u: Unit) => held(u) && u !== anchor;
      const kidsOf = (u: Unit) => kidsAll.get(u)!.filter((k) => !cut(k));
      const middleOfUnit = (u: Unit): Point => {
        let x = 0;
        let y = 0;
        for (const m of u.members) {
          const p = at(m);
          x += (p.x + foot(m).width / 2) / u.members.length;
          y += (p.y + foot(m).height / 2) / u.members.length;
        }
        return { x, y };
      };

      const size = sizeOf(comp);
      /** What a drawing costs: how small it is shown, and the links that run
       *  through a symbol where the page draws them. */
      const seenAs = (fig: Figure): { cost: number; over: number } => {
        const devices = [...fig.pos].map(([id, p]) => ({ id, ...p, foot: foot(id) }));
        const here = scope.links.filter((l) => fig.pos.has(l.source) && fig.pos.has(l.target));
        const over = linksOver(devices, here, linesDrawn(devices, here, scope.nodeStyle ?? 'glyph')).symbols;
        const e = extentOf(fig.pos, foot);
        return { cost: Math.log(Math.max(e.w / SHOWN.w, e.h / SHOWN.h)) + (THROUGH_COUNTS * over) / Math.max(1, here.length), over };
      };
      /**
       * A star laid out until nothing in it stands on anything else: a
       * little larger each time something does. `shift` says where a star
       * that is held in place goes, and such a star is also kept off what
       * is on the page already.
       */
      const settled = (root: Unit, options: Omit<StarOptions, 'rootAt' | 'wayOut' | 'close'>, rootAt: () => Map<string, Point>, shift: ((fig: Figure) => Point) | null): Figure => {
        const turned = new Set<Unit>();
        /** What a figure comes to: placed, and how many of its links run
         *  through a device, one that stays among them. */
        const gaps = CLOSE_GAPS.slice(0, size <= EXACT_MOST ? 2 : 1);
        const made = (grown: number, gap = gaps[0]!): { fig: Figure; over: number; by: Set<Unit>; stands: boolean } => {
          const fig = star(s, root, kidsOf, foot, { ...options, wayOut, ...(comp.length > CLOSE_FROM ? { close: { drawn, gap } } : {}), rootAt: rootAt() }, GROW ** grown, turned, cache);
          if (options.full) membersAt(root, 0, 0, foot, (id, p) => fig.pos.set(id, { x: Math.round(p.x), y: Math.round(p.y) }));
          const by = shift ? shift(fig) : { x: 0, y: 0 };
          const moved: Figure = { pos: new Map(), owner: fig.owner };
          for (const [id, p] of fig.pos) if (!stays(id) && !result.positions.has(id)) moved.pos.set(id, { x: Math.round(p.x + by.x), y: Math.round(p.y + by.y) });
          const items = [...moved.pos].map(([id, p]) => ({ at: p, foot: foot(id) }));
          const stands = !anyOverlap(items) && !(shift && items.some((it) => ground.hits(footprintBox(it.at, it.foot))));
          const inTheWay = new Set<Unit>();
          let over = 0;
          if (stands && size <= REPAIR_MOST) {
            const all = [...moved.pos].map(([id, p]) => ({ id, x: p.x, y: p.y, foot: foot(id) }));
            for (const u of comp) for (const m of u.members) if (!moved.pos.has(m) && (stays(m) || result.positions.has(m))) all.push({ id: m, ...at(m), foot: foot(m) });
            const here = scope.links.filter((l) => s.unitOf.has(l.source) && s.unitOf.has(l.target));
            for (const way of ['straight', 'curved'] as const) over += linksThrough(all, here, (_a, _b, id) => {
              const parent = parentOf.get(s.unitOf.get(id)!);
              if (parent && parent !== hub) inTheWay.add(parent);
            }, way);
          }
          return { fig: moved, over, by: inTheWay, stands };
        };
        let best = made(0);
        for (let grown = 1; grown <= GROW_MOST && (!best.stands || (shift && size <= REPAIR_MOST && best.over > 0 && grown <= GROW_FOR_LINKS)); grown += 1) {
          const next = made(grown);
          if ((next.stands && !best.stands) || (next.stands === best.stands && (next.stands ? next.over < best.over : true))) best = next;
        }
        // On a page of many, how much is kept clear of a symbol decides both
        // how large the drawing is and how many links still clip one: of a few
        // such drawings the one that is read best.
        if (!shift && comp.length > CLOSE_FROM && gaps.length > 1) {
          let least = seenAs(best.fig);
          for (const gap of gaps.slice(1)) {
            if (least.over === 0) break;
            const next = made(0, gap);
            const cost = next.stands ? seenAs(next.fig) : null;
            if (!cost || cost.cost >= least.cost) continue;
            least = cost;
            best = next;
          }
        }
        // A link between two branches that runs through what hangs off one of
        // them: that fan the other way round.
        if (!shift && best.stands && best.over > 0) {
          for (let grown = 0; grown < REPAIR_SIZES && best.over > 0; grown += 1) {
            for (const u of [...best.by].slice(0, REPAIRS)) {
              if (turned.has(u)) turned.delete(u);
              else turned.add(u);
              const next = made(grown);
              if (next.stands && next.over < best.over) best = next;
              else if (turned.has(u)) turned.delete(u);
              else turned.add(u);
              if (best.over === 0) break;
            }
          }
        }
        return best.fig;
      };

      const hubAt = () => {
        const m = new Map<string, Point>();
        membersAt(hub, 0, 0, foot, (id, p) => m.set(id, { x: p.x + foot(id).width / 2, y: p.y + foot(id).height / 2 }));
        return m;
      };
      const round = { middle: -Math.PI / 2, half: Math.PI, full: true };
      if (!anchor) {
        figures.push(settled(hub, round, hubAt, null));
        continue;
      }
      // Held in place: the star is put so that what holds it is where it
      // stands.
      const main = settled(hub, round, hubAt, (fig) => {
        let x = 0;
        let y = 0;
        for (const m of anchor.members) {
          const p = fig.pos.get(m)!;
          x += (p.x + foot(m).width / 2) / anchor.members.length;
          y += (p.y + foot(m).height / 2) / anchor.members.length;
        }
        const stands = middleOfUnit(anchor);
        return { x: stands.x - x, y: stands.y - y };
      });
      settle(main.pos, main.owner);
      // What hangs off anything else that stays is fanned out from it, away
      // from what it hangs off itself.
      for (const h of order) {
        if (!cut(h) || kidsOf(h).length === 0) continue;
        const here = middleOfUnit(h);
        const parent = parentOf.get(h);
        const from = parent && parent.members.every((m) => stays(m) || result.positions.has(m)) ? middleOfUnit(parent) : { x: here.x, y: here.y + 1 };
        const away = Math.atan2(here.y - from.y, here.x - from.x);
        const rootAt = () => {
          const m = new Map<string, Point>();
          for (const id of h.members) {
            const p = at(id);
            m.set(id, { x: p.x + foot(id).width / 2 - here.x, y: p.y + foot(id).height / 2 - here.y });
          }
          return m;
        };
        const fan = settled(h, { middle: away, half: FAN_HALF, full: false }, rootAt, () => here);
        settle(fan.pos, fan.owner);
      }
      // What stays still belongs to the fan it would stand in.
      for (const u of comp) {
        const parent = parentOf.get(u);
        if (parent && held(u) && kidsAll.get(u)!.length === 0) for (const m of u.members) result.owner.set(m, parent.id);
      }
    }

    // Devices with no link at all, in a grid.
    const cells = loose.filter((u) => !held(u));
    for (const u of loose) if (held(u)) settle(besideWhatStays(u.members, stays, where, foot, ground), new Map());
    if (cells.length) {
      const cols = cells.length === 1 ? 1 : Math.max(2, Math.min(10, Math.ceil(Math.sqrt(cells.length * 1.4))));
      let pitch = 0;
      let tall = 0;
      for (const u of cells) {
        let w = 0;
        for (const m of u.members) {
          w += foot(m).slotW;
          tall = Math.max(tall, foot(m).slotH);
        }
        pitch = Math.max(pitch, w);
      }
      const pos = new Map<string, Point>();
      cells.forEach((u, i) => {
        const cx = (i % cols) * pitch + pitch / 2;
        const top = Math.floor(i / cols) * tall;
        let h = 0;
        for (const m of u.members) h = Math.max(h, foot(m).height);
        membersAt(u, cx, top + h / 2, foot, (id, p) => pos.set(id, { x: Math.round(p.x), y: Math.round(p.y) }));
      });
      figures.push({ pos, owner: new Map() });
    }
    if (figures.length) composite.push({ figures, pad: block.pad });
  });

  // What nothing holds in place: side by side from where the drawing starts.
  if (composite.length) {
    const owner = new Map<string, string>();
    // Each block by itself first: its stars side by side.
    let pieces = composite.map((block) => {
      const mine = new Map<string, Point>();
      let x = 0;
      block.figures.forEach((fig, j) => {
        const e = extentOf(fig.pos, foot);
        for (const [id, p] of fig.pos) mine.set(id, { x: p.x - e.x + x, y: p.y - e.y });
        for (const [id, o] of fig.owner) owner.set(id, o);
        x += e.w + (j < block.figures.length - 1 ? STAR_GAP : 0);
      });
      const e = extentOf(mine, foot);
      const pad = block.pad ?? { left: 0, top: 0, right: 0, bottom: 0 };
      return { mine, pad: block.pad, w: x + pad.left + pad.right, h: e.h + pad.top + pad.bottom, left: pad.left, top: pad.top - e.y };
    });
    const between = (i: number) => Math.max(BLOCK_GAP, (pieces[i]!.pad?.right ?? 0) + (pieces[i + 1]!.pad?.left ?? 0) + 48) - (pieces[i]!.pad?.right ?? 0) - (pieces[i + 1]!.pad?.left ?? 0);
    // In one row while that is no wider than three to one; past that, in
    // as many rows as come nearest a sheet of paper, each filled in order.
    const rowsFor = (limit: number): number[][] => {
      const rows: number[][] = [[]];
      let w = 0;
      pieces.forEach((piece, i) => {
        const row = rows[rows.length - 1]!;
        const add = row.length ? between(i - 1) + piece.w : piece.w;
        if (row.length && w + add > limit) {
          rows.push([i]);
          w = piece.w;
        } else {
          row.push(i);
          w += add;
        }
      });
      return rows;
    };
    const sizeOf = (rows: readonly number[][]) => {
      let w = 0;
      let h = 0;
      const widths = rows.map((row) => row.reduce((sum, i, k) => sum + pieces[i]!.w + (k ? between(i - 1) : 0), 0));
      rows.forEach((row, r) => {
        w = Math.max(w, widths[r]!);
        h += Math.max(...row.map((i) => pieces[i]!.h)) + (r ? BLOCK_ROW_GAP : 0);
      });
      return { w, h, widths };
    };
    let rows = rowsFor(Infinity);
    const one = sizeOf(rows);
    if (pieces.length > 1 && one.w / one.h > ROW_WIDEST) {
      let best = Infinity;
      const consider = (tried: number[][]) => {
        const size = sizeOf(tried);
        const score = Math.abs(Math.log(size.w / size.h / SHEET));
        if (score < best - 1e-9) {
          best = score;
          rows = tried;
        }
        return size;
      };
      if (pieces.length <= ROWS_EVERY_LIMIT) {
        // Few blocks: every width a run of them comes to is tried.
        const limits = new Set<number>();
        for (let from = 0; from < pieces.length; from += 1) {
          let w = 0;
          for (let i = from; i < pieces.length; i += 1) {
            w += pieces[i]!.w + (i > from ? between(i - 1) : 0);
            limits.add(w);
          }
        }
        for (const limit of [...limits].sort((p, q) => p - q)) consider(rowsFor(limit));
      } else {
        // Many: for each number of rows, the narrowest that many come to,
        // found by halving a fixed number of times, until the rows are
        // taller than a sheet.
        let widest = 0;
        for (const piece of pieces) widest = Math.max(widest, piece.w);
        const most = Math.min(pieces.length, ROWS_MOST);
        for (let count = 2; count <= most; count += 1) {
          let low = widest;
          let high = one.w;
          for (let i = 0; i < ROW_HALVINGS && high - low > 1; i += 1) {
            const mid = (low + high) / 2;
            if (rowsFor(mid).length <= count) high = mid;
            else low = mid;
          }
          const size = consider(rowsFor(high));
          if (size.w / size.h < SHEET) break;
        }
      }
    }
    /** The pieces on their rows, some let down, and the frames of sections. */
    const laid = (down: readonly number[]): { pos: Map<string, Point>; frames: Rect[] } => {
      const size = sizeOf(rows);
      const pos = new Map<string, Point>();
      const frames: Rect[] = [];
      let y = 0;
      rows.forEach((row, r) => {
        let x = (size.w - size.widths[r]!) / 2;
        const tall = Math.max(...row.map((i) => pieces[i]!.h + (down[i] ?? 0)));
        row.forEach((i, k) => {
          const piece = pieces[i]!;
          const top = y + (down[i] ?? 0);
          if (k) x += between(i - 1);
          for (const [id, p] of piece.mine) pos.set(id, { x: p.x + x + piece.left, y: p.y + top + piece.top });
          if (piece.pad) frames.push({ x, y: top, w: piece.w, h: piece.h });
          x += piece.w;
        });
        y += tall + BLOCK_ROW_GAP;
      });
      return { pos, frames };
    };
    let best = laid([]);
    // The cables from a section to the rest may run through what stands
    // between them: another order of the two, one of them turned left for
    // right or let down, whichever lets the most of them pass.
    if (rows.length === 1 && pieces.length > 1 && pieces.length <= PASS_PIECES && pieces.some((p) => p.pad) && best.pos.size <= PASS_DEVICES) {
      const seen = (at: { pos: Map<string, Point> }) => {
        const devices = [...at.pos].map(([id, p]) => ({ id, ...p, foot: foot(id) }));
        const over = linksOver(devices, scope.links, linesDrawn(devices, scope.links, scope.nodeStyle ?? 'glyph'));
        const e = extentOf(at.pos, foot);
        return { over: over.symbols + over.names, cost: Math.log(Math.max(e.w / SHOWN.w, e.h / SHOWN.h)) + (THROUGH_COUNTS * (over.symbols + over.names)) / Math.max(1, scope.links.length) };
      };
      const turned = (p: (typeof pieces)[number]): typeof p => {
        const e = extentOf(p.mine, foot);
        return { ...p, mine: new Map([...p.mine].map(([id, q]) => [id, { x: 2 * e.x + e.w - q.x - foot(id).width, y: q.y }])) };
      };
      const given = pieces;
      let least = seen(best);
      let kept = given;
      const moves = (at: number, to: number): number[] => {
        const order = given.map((_, k) => k).filter((k) => k !== at);
        order.splice(to, 0, at);
        return order;
      };
      // From the order of their names, and where that does not end well from
      // each that has one block in another place.
      const starts = [given.map((_, k) => k), ...given.flatMap((_, i) => given.map((__, to) => to).filter((to) => to > i || to < i - 1).map((to) => moves(i, to)))];
      for (const start of starts.slice(0, PASS_STARTS)) {
        if (least.over === 0) break;
        let from = start.map((k) => given[k]!);
        let down: number[] = from.map(() => 0);
        pieces = from;
        let got = seen(laid(down));
        for (let round = 0; round < PASS_ROUNDS && got.over > 0; round += 1) {
          const tallest = Math.max(...from.map((p) => p.h));
          type Way = { pieces: typeof pieces; down: number[] };
          const lets = from.map((p) => PASS_DOWN.map((part) => Math.round((tallest - p.h) * Math.min(1, part) + (part > 1 ? (p.h * (part - 1)) / 2 : 0))));
          const lower = (at: readonly number[], i: number, by: number) => at.map((d, k) => (k === i ? by : d));
          const one = from.flatMap((_, i): Way[] => [
            { pieces: from.map((q, k) => (k === i ? turned(q) : q)), down },
            ...lets[i]!.filter((by) => by !== down[i]).map((by) => ({ pieces: from, down: lower(down, i, by) })),
          ]);
          // Two at once where no one by itself is better, on a page of few.
          const two = (): Way[] => (best.pos.size > PASS_FEW ? [] : from.flatMap((_, i) => from.flatMap((__, k) => (k <= i ? [] : lets[i]!.flatMap((x) => lets[k]!.map((y): Way => ({ pieces: from, down: lower(lower(down, i, x), k, y) })))))));
          let found: Way | null = null;
          for (const ways of [() => one, two]) {
            for (const way of ways()) {
              pieces = way.pieces;
              const now = seen(laid(way.down));
              if (now.cost >= got.cost - 1e-9) continue;
              got = now;
              found = way;
            }
            if (found) break;
          }
          if (!found) break;
          from = found.pieces;
          down = found.down;
        }
        if (got.cost >= least.cost - 1e-9) continue;
        least = got;
        kept = from;
        pieces = from;
        best = laid(down);
      }
      pieces = kept;
    }
    const { frames } = best;
    const overIn = new Map<ReadonlyMap<string, Point>, number>();
    const over = (at: ReadonlyMap<string, Point>): number => {
      let n = overIn.get(at);
      if (n === undefined) {
        const devices = [...at].map(([id, p]) => ({ id, ...p, foot: foot(id) }));
        const { symbols, names } = linksOver(devices, scope.links, linesDrawn(devices, scope.links, scope.nodeStyle ?? 'glyph'));
        overIn.set(at, (n = symbols + names));
      }
      return n;
    };
    const pos = uncrossed(best.pos, rowsOfUnits, foot, (now, then) => over(then) <= over(now));
    const e = extentOf(pos, foot);
    const origin = originOf(scope, pos.keys(), where);
    const dx = origin.x - e.x;
    const dy = origin.y - e.y;
    const boxes: Rect[] = frames.map((f) => ({ x: f.x + dx, y: f.y + dy, w: f.w, h: f.h }));
    for (const [id, p] of pos) boxes.push(footprintBox({ x: p.x + dx, y: p.y + dy }, foot(id)));
    const move = clearOf(boxes, ground);
    for (const [id, p] of pos) result.positions.set(id, { x: Math.round(p.x + dx + move.x), y: Math.round(p.y + dy + move.y) });
    for (const [id, o] of owner) result.owner.set(id, o);
  }
  return result;
}
