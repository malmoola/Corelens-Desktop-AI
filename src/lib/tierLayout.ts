/**
 * Arrange by layer: the tiered drawing. The way out on top, then routers,
 * firewalls, the core, distribution, access, and what plugs into access,
 * with every link between tiers running down.
 *
 * What stands above what comes from `layoutUnits`; how a block of devices
 * is placed under one plan, from `tierPlan`. Of the plans a page could be
 * drawn by (longer or shorter rows, one band of branches or several) this
 * chooses the one that measures best: by how large Fit shows it in a window
 * of 1440 by 900, how many links run through a device that is not one of
 * their ends, and whether it is much wider than it is high. On a page of
 * more than some 120 devices, whose names are not read while all of it is
 * seen, a link behind a name counts next to nothing; through a symbol it
 * counts on any page.
 *
 * - A redundant pair stands side by side and is one head. What hangs off a
 *   head stands on the shelf under it, one group for each kind of device,
 *   on one row, or on two set half a place apart, or in bands of whole
 *   branches; and dozens on one head on several rows in close lanes.
 * - A unit that shares the children of a head without being their head (a
 *   firewall pair on a stick; edge routers with their provider over them)
 *   stands beside that head, level with it.
 * - A ring is drawn as a circle. Devices with no link at all go in a group
 *   at the end.
 * - A section of the page, and each site where devices carry two or more
 *   site names, is a block of its own; the blocks stand side by side with
 *   the same tier level across them, the block the others are cabled to
 *   in the middle, and in rows of blocks where that shows them larger.
 * - A section of the page is put where the links between it and the rest
 *   pass between devices: on the other side, let down, or with a block turned
 *   left for right.
 * - A device that stays (locked, or placed by hand) cuts the drawing: what
 *   hangs off it is laid out by itself and put under where it is, and
 *   every such piece is kept clear of everything that stays, in the
 *   nearest place that is. A selection is laid out where it stands, in a
 *   shape that has room there where there is one.
 *
 * Nothing here reads a clock or where a free device stood: the same page
 * gives the same drawing every time.
 */
import { RANK_GAP, TIER_OF_TYPE } from './hierarchyLayout';
import { footprintBox, type Footprint } from './layoutFootprint';
import {
  Ground, TIER_STEP, besideWhatStays, clearOf, originOf, ringFigure,
  type LayoutResult, type LayoutScope, type Point, type Rect,
} from './layoutPieces';
import { inBand, placesOnRing, scopeTiers, structureOf, type Structure, type Unit, type UnitLink } from './layoutUnits';
import { countCrossings } from './linkCrossings';
import { linesDrawn } from './linesDrawn';
import { linksOver, mostlyDrawn, type ThroughDevice } from './linksThrough';
import { uncrossed } from './uncross';
import { GRID_DROP, TWO_ROWS_MOST, clearance, planner, type Piece, type Planned, type Policy, type Top } from './tierPlan';

/** The longest rows tried for the groups of a page, longest first. */
const ROWS: readonly number[] = [32, 24, 16, 12, 8];
/** The ways a group too large for two rows may be set: as it is, in blocks
 *  of up to so many, and in lanes; and the rows tried beside those. */
type Shape = Pick<Policy, 'block' | 'lanes' | 'deep' | 'close' | 'packed'>;
const PLAIN: Shape = {};
const BLOCKS: readonly number[] = [16, 12, 24];
const LANES: readonly Shape[] = [{ lanes: 2, deep: 1 }, { lanes: 3, deep: 2 }];
/** In lanes from symbol to symbol, on so many rows: the smallest drawing
 *  there is of what hangs off one head in dozens. */
const CLOSE: readonly Shape[] = [5, 7, 3].flatMap((lanes) => [0.7, 0.9, 0.5].map((deep) => ({ lanes, deep, close: true })));
const ROWS_IN_BLOCKS = 8;
const ROWS_ASIDE: readonly number[] = [24, 12];
/** How far a branch may be moved aside for the links that pass it, and
 *  whether for those as the page draws them alone. */
const ASIDES: readonly Pick<Policy, 'aside' | 'own'>[] = [{ aside: Infinity }, { aside: Infinity, own: true }, { aside: 900 }];
/** How far under a head its row may be, for the links to the end of it. */
const DROPS: readonly number[] = [1300, 640, 440];
/** On a page of more devices than this, fewer plans are tried. */
const MANY = 400;
/** And on one of more than this, what is tried on a large one as well; and
 *  the fewest of all past so many, or so many one under another. */
const FEW = 120;
const HUGE = 2500;
const DEEP_CHAIN = 150;
const OF_MANY: readonly Pick<Policy, 'across' | 'drop' | 'lanes' | 'deep' | 'close' | 'packed'>[] = [
  { across: TWO_ROWS_MOST, drop: 900, lanes: 5, deep: 0.7, close: true, packed: true },
  { across: TWO_ROWS_MOST, drop: 900, lanes: 7, deep: 0.7, close: true, packed: true },
  { across: TWO_ROWS_MOST, drop: 2200 },
  { across: TWO_ROWS_MOST, drop: 700 },
];
/** The widths tried on a large page, as a part of the side of a square as
 *  large; and how far a branch may go aside in each. */
const SHARES_OF_MANY: readonly (readonly [part: number, aside: number])[] = [[1, 300], [1.3, 300], [1.15, 300], [1.45, 300], [0.85, 300], [0.7, 300], [1, 1200]];
/** How many plans are made of a page of up to `MANY`: so much work over the
 *  devices and links of it, and no fewer or more than so many; fewer the
 *  deeper it is, since a plan is worked out level by level. */
const PLANS_WORK = 24_000;
const PLANS_DEEP = 800;
const PLANS_LEAST = 12;
const PLANS_MOST = 160;
/** Each band limit tried is this much of the one before. */
const NARROWER = 0.82;
const LIMITS_MOST = 14;
/** A plan this much taller than it is wide is not made narrower still. */
const TALL = 1.5;
/** What a drawing is judged in: the canvas of a window of 1440 by 900 as
 *  Fit uses it; the sheet it leaves round the devices; and the smallest
 *  sheet there is, which shows no larger for less on it. */
const WINDOW = { w: 774, h: 694 };
const ROUND = { w: 300, h: 300 };
const SHEET = { w: 1584, h: 1224 };
/** Wider than this for its height a drawing is counted against. */
const WIDE = 2.2;
/** What every link through a device counts, as a part of all links: the
 *  drawing would have to be shown this many times larger to make up for
 *  every link running through something (as a logarithm). On a page of few,
 *  which has the room, twice as much: on one of many a size that can be
 *  read comes before the last few. */
const THROUGH_COUNTS = 12;
const FEW_LINKS = 250;
const throughWeight = (links: number) => THROUGH_COUNTS * (links <= FEW_LINKS ? 2 : 1);
/** What a link behind the name under a device counts, of one through its
 *  symbol: as much on a page that can be read whole, and next to nothing on
 *  one of more devices, whose names are not read where all of it is seen. */
const NAME_COUNTS = 0.04;
const nameWeight = (devices: number) => (devices <= FEW ? 1 : NAME_COUNTS);
/** What a link that would run through a device drawn straight counts, of one
 *  that does as it is drawn: twice as much on a page of few. */
const STRAIGHT_COUNTS = 0.1;
const straightCounts = (devices: number) => (devices <= FEW ? 2 : 1) * STRAIGHT_COUNTS;
/** A crossing of two links that are not a pair's own, as so many of those. */
const CROSSING_COUNTS = 2;
const WIDE_COUNTS = 3;
/** What the links between blocks count by themselves where every one of
 *  them runs through something. */
const TRUNK_COUNTS = 1.6;
/** What a head off the middle of what hangs under it counts, for all of
 *  the drawing's width. */
const LEAN_COUNTS = 1.5;
/** What the drawing's area counts beside how large it can be shown: of two
 *  that show as large, the one with less empty room in it. */
const SIZE_COUNTS = 0.35;
/** What each band after the first counts: one band is read at a glance. */
const BAND_COUNTS = 0.1;
/** The shapes of window each block's plan is chosen for, where there are
 *  several blocks, and the most devices the trunks between them are
 *  measured on. */
const WINDOW_SHAPES: readonly number[] = [1.6, 0.6, 1, 2.4];
const TRUNKS_MOST = 3000;
/** Of the plans that come out best, so many are measured again with every
 *  link where the canvas draws it; fewer the more links there are, and not
 *  at all past so many. */
const EXACT_MOST = 10;
const EXACT_LINKS = 3000;
/** How many pairs are tried the other way round, and how many more links may
 *  cross for it. */
const TURNS_MOST = 12;
const TURN_CROSSES = 6;
/** How often something is moved so that the links between a section and the
 *  rest pass, in how many tries at the most, and fewer the more there is to
 *  measure; how far down a section is let; and what a block turned round or
 *  let down counts. */
const PASS_ROUNDS = 4;
const PASS_TRIES = 60;
const PASS_WORK = 12_000;
const PASS_DOWN: readonly number[] = [0, TIER_STEP / 2, TIER_STEP, 2 * TIER_STEP];
const PASS_COUNTS = 0.08;
/** The most rows of blocks tried. */
const BLOCK_ROWS_MOST = 5;
/** Up to so many blocks, four sections and what they are cabled to, stand
 *  on one row while it is no wider than this. */
const ONE_ROW = 5;
const ONE_ROW_WIDTH = 8200;
/** Between one row of blocks and the next. */
const BLOCK_ROW_GAP = 200;
/** Between the parts of a drawing. */
const PART_GAP = 48;
/** From a head's foot to its shelf, at the least. */
const HEAD_DROP = RANK_GAP;
/** The width a piece under a device that stays is laid out in, at most. */
const PIECE_WIDTH = 1720;
/** A piece pushed this far aside from under what it hangs off counts as
 *  much as one drawn half as large again. */
const PUSHED = 240;
/** How much a larger drawing counts against a clear place for a piece:
 *  half the distance, so that a piece keeps its level before the page
 *  keeps its width. */
const LARGER = 0.5;

interface Tried {
  plan: Planned;
  through: number;
  links: number;
}

/** How many links cross where nothing need: each unit drawn as one point,
 *  so that what a pair's two links do to each other is not counted. */
function unitCrossings(devices: readonly ThroughDevice[], links: readonly UnitLink[], unitOf: (id: string) => string): number {
  const sum = new Map<string, { x: number; y: number; n: number }>();
  for (const d of devices) {
    const at = sum.get(unitOf(d.id)) ?? { x: 0, y: 0, n: 0 };
    at.x += d.x + d.foot.width / 2;
    at.y += d.y + d.foot.height / 2;
    at.n += 1;
    sum.set(unitOf(d.id), at);
  }
  return countCrossings(
    [...sum].map(([id, a]) => ({ id, x: a.x / a.n, y: a.y / a.n, width: 0, height: 0 })),
    links.map((l) => ({ source: unitOf(l.source), target: unitOf(l.target) })),
  );
}

/** How many links run through a device, as the page draws each of them; and
 *  drawn straight, which any page may be turned to, for less. Of a large
 *  page, as it draws them alone. */
function ranOver(devices: readonly ThroughDevice[], links: readonly UnitLink[]): number {
  const weigh = ({ symbols, names }: { symbols: number; names: number }) => symbols + nameWeight(devices.length) * names;
  if (devices.length > MANY) return weigh(linksOver(devices, links, 'asDrawn'));
  const straight = straightCounts(devices.length);
  return (straight * weigh(linksOver(devices, links)) + weigh(linksOver(devices, links, 'asDrawn'))) / (1 + straight);
}

/** What a drawing costs: the links that run through a device, how small it
 *  must be shown to be seen whole, and how far it is from a page's shape. */
function costOf(through: number, links: number, w: number, h: number, bands: number, window = WINDOW): number {
  const zoom = Math.min(window.w / Math.max(SHEET.w, w + ROUND.w), window.h / Math.max(SHEET.h, h + ROUND.h), 1);
  const shape = w / Math.max(1, h);
  const size = Math.log(((w + ROUND.w) * (h + ROUND.h)) / (window.w * window.h));
  return (throughWeight(links) * through) / Math.max(1, links) - Math.log(zoom) + SIZE_COUNTS * Math.max(0, size) + (shape > WIDE ? WIDE_COUNTS * Math.log(shape / WIDE) : 0) + BAND_COUNTS * bands;
}

/** The first of the cheapest. */
function cheapest<T extends object>(list: readonly T[], cost: (t: T) => number): T {
  let best = list[0]!;
  let least = Infinity;
  for (const t of list) {
    const c = cost(t);
    if (c < least - 1e-9) {
      least = c;
      best = t;
    }
  }
  return best;
}

interface Extent {
  w: number;
  h: number;
  x: number;
  y: number;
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

export function tierLayout(scope: LayoutScope): LayoutResult {
  const byId = new Map(scope.devices.map((d) => [d.id, d]));
  const foot = (id: string) => byId.get(id)!.foot;
  const stays = (id: string) => byId.get(id)!.fixed;
  const where = (id: string): Point => ({ x: byId.get(id)!.x, y: byId.get(id)!.y });
  const tiers = scopeTiers(scope.devices, scope.links);
  const result: LayoutResult = { positions: new Map(), unitOf: new Map(), owner: new Map(), blockOf: new Map(), tiers: new Set(tiers.values()).size };
  if (scope.devices.length === 0) return result;

  scope.blocks.forEach((b, i) => {
    for (const id of b.ids) result.blockOf.set(id, i);
  });
  // What a device of another block feeds from above: the switch of a
  // section, cabled to the firewalls outside it.
  const fed = new Set<string>();
  for (const l of inBand(scope.links)) {
    const a = result.blockOf.get(l.source);
    const b = result.blockOf.get(l.target);
    if (a === undefined || b === undefined || a === b) continue;
    const ta = tiers.get(l.source) ?? 0;
    const tb = tiers.get(l.target) ?? 0;
    if (ta < tb) fed.add(l.target);
    else if (tb < ta) fed.add(l.source);
  }
  const drawn = mostlyDrawn(scope.links);
  const plans = scope.blocks.map((b) => {
    const plan = planner(structureOf(b.ids.map((id) => byId.get(id)!), scope.links, { tiers, root: scope.root, twins: 'named', fed }), (id) => TIER_OF_TYPE[byId.get(id)!.deviceType] ?? Infinity, foot, stays, where, drawn);
    for (const [id, u] of plan.structure.unitOf) result.unitOf.set(id, u.id);
    // A device that stays still belongs to the head it hangs off.
    for (const u of plan.structure.units) {
      if (u.parent && u.members.some(stays) && u.children.every((c) => c.children.length === 0)) for (const m of u.members) result.owner.set(m, u.parent.id);
    }
    return plan;
  });

  // What must not be stood on: what is outside the scope, and what stays.
  const ground = new Ground();
  for (const o of scope.obstacles) ground.add(o);
  for (const d of scope.devices) if (d.fixed) ground.add(footprintBox(d, d.foot));
  const at = (id: string): Point => (stays(id) ? where(id) : result.positions.get(id)!);
  const commit = (pos: ReadonlyMap<string, Point>, dx: number, dy: number, owner?: ReadonlyMap<string, string>, frames: readonly Rect[] = []) => {
    const boxes: Rect[] = frames.map((f) => ({ x: f.x + dx, y: f.y + dy, w: f.w, h: f.h }));
    for (const [id, p] of pos) boxes.push(footprintBox({ x: p.x + dx, y: p.y + dy }, foot(id)));
    const move = clearOf(boxes, ground, LARGER);
    for (const [id, p] of pos) {
      const placed = { x: Math.round(p.x + dx + move.x), y: Math.round(p.y + dy + move.y) };
      result.positions.set(id, placed);
      ground.add(footprintBox(placed, foot(id)));
    }
    // A section's frame is ground too: nothing else is put inside it.
    for (const f of frames) ground.add({ x: f.x + dx + move.x, y: f.y + dy + move.y, w: f.w, h: f.h });
    if (owner) for (const [id, o] of owner) result.owner.set(id, o);
  };

  // A pair with one member that stays: the other beside it.
  for (const plan of plans) {
    for (const u of plan.mixed) for (const [id, p] of besideWhatStays(u.members, stays, where, foot, ground)) result.positions.set(id, p);
  }

  /** The middle, top and size of a unit as it stands. */
  const standingHead = (u: Unit) => {
    let cx = 0;
    let top = Infinity;
    let w = 0;
    let h = 0;
    let slotH = 0;
    for (const m of u.members) {
      const p = at(m);
      const f = foot(m);
      cx += (p.x + f.width / 2) / u.members.length;
      top = Math.min(top, p.y);
      w += f.slotW;
      h = Math.max(h, f.height);
      slotH = Math.max(slotH, f.slotH);
    }
    return { cx, top, w, h, slotH };
  };
  /** How far under a head that stays its piece starts. */
  const dropFor = (head: { cx: number; w: number; h: number; slotH: number }, p: Planned, members: number) => {
    const heads: Top[] = [];
    const slot = head.w / Math.max(1, members);
    for (let i = 0; i < members; i += 1) heads.push({ id: '', x: p.mid - head.w / 2 + slot * (i + 0.5), half: 38, halfH: head.h / 2, foot: head.slotH - head.h / 2 });
    let low = 0;
    for (const t of p.tops) low = Math.max(low, t.halfH);
    return Math.max(head.h + HEAD_DROP, head.slotH + PART_GAP, Math.round(Math.max(clearance(heads, p.tops, () => true), p.several ? GRID_DROP : 0) + head.h / 2 - low));
  };

  const linksCache = new Map<Structure, UnitLink[]>();
  /** The links inside a block. */
  const linksOf = (s: Structure): UnitLink[] => {
    let own = linksCache.get(s);
    if (!own) {
      own = scope.links.filter((l) => l.source !== l.target && s.unitOf.has(l.source) && s.unitOf.has(l.target));
      linksCache.set(s, own);
    }
    return own;
  };
  /** The plans a piece could be drawn by, each once, and how many links of
   *  it run through a device. `head` is what a piece hangs off that stays:
   *  it is measured where the piece would put it. */
  const plansOf = (piece: Piece, s: Structure, head: Unit | null, alone = false): Tried[] => {
    const out: Tried[] = [];
    let least = Infinity;
    const known = new Set<string>();
    const add = (policy: Policy): { w: number; h: number; deepest: number; fullest: number; fresh: boolean } => {
      const plan = piece.plan(policy);
      const key = `${Math.round(plan.w)} ${Math.round(plan.h)} ${plan.wrapped}`;
      if (known.has(key)) return { w: plan.w, h: plan.h, deepest: plan.deepest, fullest: plan.fullest, fresh: false };
      known.add(key);
      // Where the plan is chosen by its cost alone, one that would lose with
      // no link through anything is not measured.
      const bare = plan.lean * LEAN_COUNTS + costOf(0, 1, plan.w, plan.h, plan.wrapped);
      if (alone && bare >= least) return { w: plan.w, h: plan.h, deepest: plan.deepest, fullest: plan.fullest, fresh: true };
      const devices = [...plan.pos].map(([id, p]) => ({ id, x: p.x, y: p.y, foot: foot(id) }));
      if (head) {
        let w = 0;
        let h = 0;
        for (const m of head.members) {
          w += foot(m).slotW;
          h = Math.max(h, foot(m).height);
        }
        let x = plan.mid - w / 2;
        for (const m of head.members) {
          const f = foot(m);
          devices.push({ id: m, x: x + (f.slotW - f.width) / 2, y: -h - HEAD_DROP, foot: f });
          x += f.slotW;
        }
      }
      const links = linksOf(s);
      const crossed = devices.length <= MANY ? unitCrossings(devices, links, (id) => s.unitOf.get(id)?.id ?? id) : 0;
      out.push({ plan, through: ranOver(devices, links) + (devices.length > FEW ? 1 : CROSSING_COUNTS) * crossed, links: links.length });
      const last = out[out.length - 1]!;
      least = Math.min(least, bare + costOf(last.through, last.links, 1, 1, 0));
      return { w: plan.w, h: plan.h, deepest: plan.deepest, fullest: plan.fullest, fresh: true };
    };
    let deepest = 1;
    for (const u of s.units) deepest = Math.max(deepest, u.rank);
    const fewest = linksOf(s).length > EXACT_LINKS ? PLANS_LEAST / 4 : PLANS_LEAST;
    if (piece.devices <= MANY) {
      const shapes: Shape[] = [...BLOCKS.map((block): Shape => ({ block })), ...LANES];
      /** One run of plans, each narrower than the last, and each at less of a
       *  drop where it uses more: a step for each plan made. */
      const run = function* run(shape: Shape, across: number, pass: number): Generator<void, void> {
        const whole = add({ across, drop: DROPS[0]!, aside: Infinity, limit: Infinity, ...shape });
        if (!whole.fresh && pass === 0) return;
        yield;
        let limit = Infinity;
        let was = whole;
        for (let i = 0; i <= LIMITS_MOST && limit > 200; i += 1) {
          let last = whole;
          if (i > 0) {
            last = add({ across, drop: DROPS[0]!, limit, ...ASIDES[pass]!, ...shape });
            yield;
          }
          const tall = last.h > TALL * last.w;
          // Let have less than the furthest it uses, and not before.
          for (const drop of shape === PLAIN ? DROPS.slice(1) : []) {
            if (last.deepest <= drop) continue;
            last = add({ across, drop, limit, ...ASIDES[pass]!, ...shape });
            yield;
          }
          if (tall || (i > 1 && last.w === was.w && last.h === was.h)) break;
          was = last;
          limit = Math.min((i === 0 ? whole.w : limit) * (shape === PLAIN ? NARROWER : NARROWER ** 2), last.fullest - 1);
        }
      };
      let runs = [
        ...ROWS.map((across) => run(PLAIN, across, 0)),
        ...CLOSE.map((shape) => run({ ...shape, packed: scope.devices.length > FEW }, 12, 1)),
        ...shapes.flatMap((shape) => [run(shape, ROWS_IN_BLOCKS, 0), run(shape, ROWS_IN_BLOCKS, 1)]),
        ...ROWS.map((across) => run(PLAIN, across, 1)),
        ...ROWS_ASIDE.map((across) => run(PLAIN, across, 2)),
      ];
      // A step of each in turn, for as many as there is time for: fewer the
      // more there is to measure.
      let left = Math.min(Math.ceil(PLANS_DEEP / deepest), Math.max(fewest, Math.min(PLANS_MOST, Math.round(PLANS_WORK / (piece.devices + linksOf(s).length)))));
      while (runs.length && left > 0) {
        runs = runs.filter((r) => {
          if (left <= 0) return false;
          left -= 1;
          return !r.next().done;
        });
      }
      if (piece.devices <= FEW) return out;
    }
    // On a large page, bands of the width that brings them all nearest a
    // page's shape, and a little either side of it.
    const few = piece.devices > HUGE || deepest > DEEP_CHAIN;
    const each = Math.ceil(Math.max(fewest / 2, (2 * PLANS_WORK) / (piece.devices + linksOf(s).length)) / OF_MANY.length);
    for (const base of few ? OF_MANY.slice(-1) : OF_MANY) {
      const plan = add({ ...base, aside: 0, limit: Infinity });
      const square = Math.sqrt(plan.w * plan.h * (WINDOW.w / WINDOW.h));
      for (const [part, aside] of few ? [[1, 0] as const] : SHARES_OF_MANY.slice(0, each)) {
        if (square * part < plan.w) add({ ...base, aside, limit: square * part });
      }
    }
    return out;
  };
  /** The best plan of a piece held in place, narrow where there is one; and
   *  sooner one that stands where it is asked for, `at`, than one that what
   *  stays there would push aside from under its head. */
  const narrow = (piece: Piece, s: Structure, head: Unit | null, at?: (p: Planned) => Point): Planned => {
    const all = plansOf(piece, s, head);
    const thin = all.filter((t) => t.plan.w <= PIECE_WIDTH);
    const pushed = (p: Planned): number => {
      if (!at) return 0;
      const to = at(p);
      const move = clearOf([...p.pos].map(([id, q]) => footprintBox({ x: q.x + to.x, y: q.y + to.y }, foot(id))), ground, LARGER);
      return (Math.abs(move.x) + move.y) / PUSHED;
    };
    return cheapest(thin.length ? thin : all, (t) => t.plan.lean * LEAN_COUNTS + costOf(t.through, t.links, t.plan.w, t.plan.h, t.plan.wrapped) + pushed(t.plan)).plan;
  };

  /** Where a piece would have to go aside for something that stays, only so
   *  much of the foot of it as is in the way: its heads stay where they are,
   *  under what they hang off. */
  const aside = (p: Planned, to: Point, links: readonly UnitLink[]): ReadonlyMap<string, Point> => {
    const boxesOf = (pos: ReadonlyMap<string, Point>) => [...pos].map(([id, q]) => footprintBox({ x: q.x + to.x, y: q.y + to.y }, foot(id)));
    const move = clearOf(boxesOf(p.pos), ground, LARGER);
    if (move.x === 0 || move.y !== 0) return p.pos;
    const over = (pos: ReadonlyMap<string, Point>) => ranOver([...pos].map(([id, q]) => ({ id, x: q.x, y: q.y, foot: foot(id) })), links);
    const least = over(p.pos);
    const levels = [...new Set([...p.pos.values()].map((q) => q.y))].sort((a, b) => b - a);
    for (const level of levels.slice(0, -1)) {
      const pos = new Map([...p.pos].map(([id, q]) => [id, q.y >= level ? { x: q.x + move.x, y: q.y } : q]));
      const still = clearOf(boxesOf(pos), ground, LARGER);
      if (still.x === 0 && still.y === 0 && over(pos) <= least) return pos;
    }
    return p.pos;
  };

  // The pieces held in place by something that stays, top to bottom.
  interface Anchored {
    at: Point;
    order: number;
    place: () => void;
  }
  const anchored: Anchored[] = [];
  let order = 0;
  const tierOf = (u: Unit, s: Structure) => s.tier.get(u.members[0]!)!;
  let frame: { y: number; tier: number; devices: number; at: Point } | null = null;
  plans.forEach((plan) => {
    const s = plan.structure;
    for (const { head, piece } of plan.under) {
      const corner = { x: Math.min(...head.members.filter(stays).map((m) => where(m).x)), y: Math.min(...head.members.filter(stays).map((m) => where(m).y)) };
      if (!frame || piece.devices > frame.devices || (piece.devices === frame.devices && (corner.y < frame.at.y || (corner.y === frame.at.y && corner.x < frame.at.x)))) {
        frame = { y: corner.y, tier: tierOf(head, s), devices: piece.devices, at: corner };
      }
      anchored.push({
        at: corner,
        order: (order += 1),
        place() {
          const h = standingHead(head);
          const at = (p: Planned) => ({ x: h.cx - p.mid, y: h.top + dropFor(h, p, head.members.length) });
          const p = narrow(piece, plan.structure, head, at);
          commit(aside(p, at(p), linksOf(plan.structure)), at(p).x, at(p).y, p.owner);
        },
      });
    }
    // A ring with a member that stays is drawn where that member is.
    s.rings.forEach((cycle) => {
      const kept = cycle.find(stays);
      if (kept === undefined) return;
      const corner = where(kept);
      anchored.push({
        at: corner,
        order: (order += 1),
        place() {
          const held = (u: Unit) => u.members.some(stays);
          const kids = (u: Unit) => u.children.filter((c) => !held(c));
          const fig = ringFigure(placesOnRing(s, cycle), foot, (id) => kids(s.unitOf.get(id)!), kids);
          const from = fig.pos.get(kept)!;
          const pos = new Map([...fig.pos].filter(([id]) => !stays(id)));
          commit(pos, corner.x - from.x, corner.y - from.y);
        },
      });
    });
    if (plan.over && plan.forest) {
      const { parent, child } = plan.over;
      const forest = plan.forest;
      const corner = { x: Math.min(...child.members.filter(stays).map((m) => where(m).x)), y: Math.min(...child.members.filter(stays).map((m) => where(m).y)) };
      anchored.push({
        at: corner,
        order: (order += 1),
        place() {
          const p = narrow(forest, plan.structure, null);
          const below = standingHead(child);
          let cx = 0;
          let top = Infinity;
          let h = 0;
          for (const m of parent.members) {
            const q = p.pos.get(m)!;
            const f = foot(m);
            cx += (q.x + f.width / 2) / parent.members.length;
            top = Math.min(top, q.y);
            h = Math.max(h, f.height);
          }
          commit(p.pos, below.cx - cx, below.top - (h + HEAD_DROP) - top, p.owner);
        },
      });
    }
  });
  anchored.sort((a, b) => a.at.y - b.at.y || a.at.x - b.at.x || a.order - b.order);
  for (const a of anchored) a.place();

  // The rest, as blocks side by side, in the width nearest a page's shape;
  // and where one row of blocks is no page, in rows.
  const rest = plans
    .map((plan, i) => ({ plan, block: scope.blocks[i]! }))
    .filter(({ plan }) => plan.forest && !plan.over);
  if (rest.length) {
    const pieces = rest.map((r) => r.plan.forest!);
    const framed = frame as { y: number; tier: number } | null;
    let scopeTop = Infinity;
    for (const t of tiers.values()) scopeTop = Math.min(scopeTop, t);
    const first = framed ? scopeTop : Math.min(...rest.map((r) => r.plan.structure.minTier));
    // The block the others are cabled to stands in the middle of them.
    const between = new Map(rest.map((r, i) => [scope.blocks.indexOf(r.block), i]));
    const linked = rest.map(() => new Set<number>());
    const trunks: UnitLink[] = [];
    for (const l of scope.links) {
      const a = between.get(result.blockOf.get(l.source) ?? -1);
      const b = between.get(result.blockOf.get(l.target) ?? -1);
      if (a === undefined || b === undefined || a === b) continue;
      linked[a]!.add(b);
      linked[b]!.add(a);
      trunks.push(l);
    }
    const hub = (() => {
      if (rest.length < 3) return -1;
      let best = -1;
      let tie = false;
      linked.forEach((set, i) => {
        if (set.size < 2) return;
        if (best < 0 || set.size > linked[best]!.size) {
          best = i;
          tie = false;
        } else if (set.size === linked[best]!.size) tie = true;
      });
      return tie ? -1 : best;
    })();
    const sequence = (bands: number): number[] => {
      const seq = rest.map((_, i) => i);
      if (hub < 0) return seq;
      seq.splice(hub, 1);
      seq.splice(Math.floor((Math.ceil(rest.length / bands) - 1) / 2), 0, hub);
      return seq;
    };
    const apart = (a: number, b: number) => Math.max(160, (rest[a]!.block.pad?.right ?? 0) + (rest[b]!.block.pad?.left ?? 0) + PART_GAP);
    interface Candidate {
      /** The frames of the sections among the blocks. */
      frames: Rect[];
      pos: Map<string, Point>;
      owner: Map<string, string>;
      extent: Extent;
      cost: number;
      /** What it was made of. */
      made: { chosen: readonly Tried[]; bands: number };
      /** What the cost counts for links through a device, inside the blocks
       *  and between them. */
      through: number;
      trunks: number;
    }
    const inner = rest.map((r) => linksOf(r.plan.structure).length).reduce((a, b) => a + b, 0) + trunks.length;
    /** A plan the other way round, left for right: what is named first of a
     *  row then stands at the right of it. */
    const flipped = (plan: Planned): Planned => ({ ...plan, pos: new Map([...plan.pos].map(([id, p]) => [id, { x: plan.w - p.x - foot(id).width, y: p.y }])) });
    /** The blocks, each as one of its plans, on so many rows; in another
     *  order, some further down, or some the other way round, where that
     *  lets the links between them pass. */
    const compose = (chosen: readonly Tried[], bands: number, how: { seq?: readonly number[]; down?: ReadonlyMap<number, number>; flip?: ReadonlySet<number> } = {}): Candidate => {
      const planned = chosen.map((c, i) => (how.flip?.has(i) ? flipped(c.plan) : c.plan));
      const pos = new Map<string, Point>();
      const owner = new Map<string, string>();
      const frames: Rect[] = [];
      const seq = how.seq ?? sequence(bands);
      // The rows of blocks, as even in width as they can be made.
      const fill = (limit: number): number[][] => {
        const rows: number[][] = [];
        let cur: number[] = [];
        let used = 0;
        for (const i of seq) {
          const gap = cur.length ? apart(cur[cur.length - 1]!, i) : 0;
          if (cur.length && used + gap + planned[i]!.w > limit) {
            rows.push(cur);
            cur = [];
            used = 0;
          }
          used += planned[i]!.w + (cur.length ? gap : 0);
          cur.push(i);
        }
        if (cur.length) rows.push(cur);
        return rows;
      };
      let rows = fill(Infinity);
      if (bands > 1) {
        let low = 0;
        let high = 0;
        for (const q of planned) {
          low = Math.max(low, q.w);
          high += q.w + 160;
        }
        for (let i = 0; i < 16 && high - low > 8; i += 1) {
          const mid = (low + high) / 2;
          if (fill(mid).length <= bands) high = mid;
          else low = mid;
        }
        rows = fill(high);
      }
      const rowW = rows.map((row) => row.reduce((sum, i, k) => sum + planned[i]!.w + (k ? apart(row[k - 1]!, i) : 0), 0));
      const widest = Math.max(...rowW);
      let y = 0;
      rows.forEach((row, r) => {
        const top = rows.length === 1 ? first : Math.min(...row.map((i) => rest[i]!.plan.structure.minTier));
        const above = Math.max(0, ...row.map((i) => rest[i]!.block.pad?.top ?? 0));
        if (r > 0) y += above;
        let x = (widest - rowW[r]!) / 2;
        let tall = 0;
        row.forEach((i, k) => {
          const q = planned[i]!;
          if (k) x += apart(row[k - 1]!, i);
          const dy = y + Math.round(rest[i]!.plan.structure.minTier - top) * TIER_STEP + (how.down?.get(i) ?? 0);
          for (const [id, at] of q.pos) pos.set(id, { x: at.x + x, y: at.y + dy });
          for (const [id, o] of q.owner) owner.set(id, o);
          const pad = rest[i]!.block.pad;
          if (pad) {
            const e = extentOf(q.pos, foot);
            frames.push({ x: e.x + x - pad.left, y: e.y + dy - pad.top, w: e.w + pad.left + pad.right, h: e.h + pad.top + pad.bottom });
          }
          tall = Math.max(tall, dy - y + q.h + (pad?.bottom ?? 0));
          x += q.w;
        });
        y += tall + BLOCK_ROW_GAP;
      });
      const extent = extentOf(pos, foot);
      let through = 0;
      let bandsMost = 0;
      let cost = 0;
      let across = 0;
      for (const c of chosen) {
        cost += (c.plan.lean * LEAN_COUNTS) / chosen.length;
        through += c.through;
        bandsMost = Math.max(bandsMost, c.plan.wrapped);
      }
      if (trunks.length && pos.size <= TRUNKS_MOST) {
        const devices = [...pos].map(([id, p]) => ({ id, x: p.x, y: p.y, foot: foot(id) }));
        // With every link, since it is the trunks that cross the others.
        const crossed = pos.size <= MANY ? unitCrossings(devices, scope.links, (id) => result.unitOf.get(id) ?? id) : 0;
        across = ranOver(devices, trunks);
        cost += (TRUNK_COUNTS * (across + crossed)) / trunks.length;
      }
      return { frames, pos, owner, extent, made: { chosen, bands }, through, trunks: across, cost: cost + costOf(through, inner, extent.w, extent.h, bandsMost + rows.length - 1) };
    };
    const tried = rest.map((r, i) => plansOf(pieces[i]!, r.plan.structure, null, rest.length === 1 && scope.origin !== 'inPlace'));
    const pool: Candidate[] = [];
    if (rest.length === 1) for (const t of tried[0]!) pool.push(compose([t], 1));
    else {
      // Each block in the plan that is best for a window of one shape, for
      // several shapes: a tall block goes side by side with others, and a
      // wide one over them.
      const seen = new Set<string>();
      const shapes: Tried[][] = [];
      const most = Math.min(rest.length, BLOCK_ROWS_MOST);
      const consider = (chosen: Tried[]) => {
        const key = chosen.map((c, i) => tried[i]!.indexOf(c)).join(' ');
        if (seen.has(key)) return;
        seen.add(key);
        shapes.push(chosen);
        pool.push(compose(chosen, 1));
      };
      const costIn = (shape: number) => (t: Tried) => t.plan.lean * LEAN_COUNTS + costOf(t.through, t.links, t.plan.w, t.plan.h, t.plan.wrapped, { w: WINDOW.h * shape, h: WINDOW.h });
      for (const shape of WINDOW_SHAPES) consider(tried.map((plans) => cheapest(plans, costIn(shape))));
      // And each no wider than its share of one row of them.
      if (rest.length <= ONE_ROW) {
        const share = ONE_ROW_WIDTH / rest.length - 200;
        const slim = tried.map((plans) => plans.filter((t) => t.plan.w <= share));
        if (slim.every((plans) => plans.length)) consider(slim.map((plans) => cheapest(plans, costIn(1))));
      }
      // A few stay side by side, where every cable between them runs level or
      // down past none of them, while that can be seen at all.
      const abreast = pool.filter((c) => c.extent.w <= ONE_ROW_WIDTH);
      if (rest.length <= ONE_ROW && abreast.length) pool.splice(0, pool.length, ...abreast);
      else for (const chosen of shapes) for (let bands = 2; bands <= most; bands += 1) pool.push(compose(chosen, bands));
    }
    // A selection arranged where it stands: a width that is clear of the
    // rest of the page at the selection's own corner, where there is one,
    // so that it is not carried off to the nearest room for a wider one.
    const corner = originOf(scope, pool[0]!.pos.keys(), where);
    const fitsHere = (c: Candidate): boolean => {
      const boxes: Rect[] = c.frames.map((f) => ({ x: f.x + corner.x - c.extent.x, y: f.y + corner.y - c.extent.y, w: f.w, h: f.h }));
      for (const [id, p] of c.pos) boxes.push(footprintBox({ x: p.x + corner.x - c.extent.x, y: p.y + corner.y - c.extent.y }, foot(id)));
      const move = clearOf(boxes, ground, LARGER);
      return move.x === 0 && move.y === 0;
    };
    const here = scope.origin === 'inPlace' && !framed && ground.count > 0 ? pool.filter(fitsHere) : [];
    /** The cost with the links counted where the canvas would draw them. */
    const exactly = (c: Candidate): number => {
      const devices = [...c.pos].map(([id, p]) => ({ id, x: p.x, y: p.y, foot: foot(id) }));
      const own = scope.links.filter((l) => l.source !== l.target && c.pos.has(l.source) && c.pos.has(l.target));
      const lines = linesDrawn(devices, own, scope.nodeStyle ?? 'glyph');
      let within = 0;
      let between = 0;
      const count = (share: number) => (a: string, b: string, _over: string, symbol: boolean) => {
        const by = symbol ? share : share * nameWeight(devices.length);
        if (result.blockOf.get(a) === result.blockOf.get(b)) within += by;
        else between += by;
      };
      const straight = straightCounts(devices.length);
      linksOver(devices, own, lines, count(1 / (1 + straight)));
      linksOver(devices, own, 'straight', count(straight / (1 + straight)));
      return c.cost + (throughWeight(inner) * (within - c.through)) / Math.max(1, inner) + (trunks.length ? (TRUNK_COUNTS * (between - c.trunks)) / trunks.length : 0);
    };
    /** Where a cable from the inner of a pair to something level with it runs
     *  behind the outer, the pair the other way round, if that clears it. */
    const turnedPairs = (c: Candidate, cost: (c: Candidate) => number): Candidate => {
      if (c.pos.size > MANY || inner > EXACT_LINKS) return c;
      let best = c;
      let least = Infinity;
      let crossed = Infinity;
      let tries = 0;
      const crossings = (k: Candidate) => countCrossings([...k.pos].map(([id, p]) => ({ id, x: p.x, y: p.y, width: foot(id).width, height: foot(id).height })), scope.links);
      const done = new Set<Unit>();
      for (const l of scope.links) {
        for (const [a, b] of [[l.source, l.target], [l.target, l.source]] as const) {
          const u = plans[result.blockOf.get(a) ?? -1]?.structure.unitOf.get(a);
          if (!u || done.has(u) || u.members.length !== 2 || u.members.includes(b) || tries >= TURNS_MOST) continue;
          const [p, q] = [best.pos.get(a), best.pos.get(b)];
          const other = u.members.find((m) => m !== a)!;
          const r = best.pos.get(other);
          if (!p || !q || !r || Math.abs(p.y - q.y) > foot(a).height || Math.sign(r.x - p.x) !== Math.sign(q.x - r.x)) continue;
          done.add(u);
          tries += 1;
          if (least === Infinity) {
            least = cost(best);
            crossed = crossings(best);
          }
          const pos = new Map(best.pos);
          pos.set(a, r);
          pos.set(other, p);
          const next = { ...best, pos };
          const now = cost(next);
          if (now >= least - 1e-9 || crossings(next) > crossed + TURN_CROSSES) continue;
          best = next;
          least = now;
          crossed = crossings(next);
        }
      }
      return best;
    };
    let list = here.length ? here : pool;
    let costs = new Map(list.map((c) => [c, c.cost]));
    if (list.length > 1 && list[0]!.pos.size <= MANY && inner <= EXACT_LINKS) {
      list = [...list].sort((a, b) => a.cost - b.cost).slice(0, Math.max(3, Math.min(EXACT_MOST, Math.floor(EXACT_LINKS / Math.max(1, inner)))));
      costs = new Map(list.map((c) => [c, exactly(c)]));
    }
    /**
     * A cable from a section to the rest of the page may run through what
     * stands between the two. The sections among the blocks are then put in
     * another order, a block is turned left for right, or let down, whichever
     * of those lets the most of them pass; and again while one does.
     */
    const letPass = (c: Candidate): Candidate => {
      const sections = rest.map((r, i) => (r.block.pad ? i : -1)).filter((i) => i >= 0);
      if (!sections.length || rest.length < 2 || !trunks.length || c.pos.size > MANY || inner > EXACT_LINKS) return c;
      let best = c;
      let least = exactly(c);
      const over = (k: Candidate) => {
        const devices = [...k.pos].map(([id, p]) => ({ id, x: p.x, y: p.y, foot: foot(id) }));
        return linksOver(devices, trunks, linesDrawn(devices, trunks, scope.nodeStyle ?? 'glyph')).symbols;
      };
      let left = over(c);
      let how: Required<NonNullable<Parameters<typeof compose>[2]>> = { seq: sequence(c.made.bands), down: new Map(), flip: new Set() };
      let tries = Math.min(PASS_TRIES, Math.ceil(PASS_WORK / (c.pos.size + inner)));
      for (let round = 0; round < PASS_ROUNDS && left > 0 && tries > 0; round += 1) {
        const next: typeof how[] = [];
        for (const i of sections) {
          const others = how.seq.filter((k) => k !== i);
          for (let at = 0; at <= others.length; at += 1) {
            const seq = [...others.slice(0, at), i, ...others.slice(at)];
            if (seq.join() !== how.seq.join()) next.push({ ...how, seq });
          }
        }
        for (let i = 0; i < rest.length; i += 1) {
          const flip = new Set(how.flip);
          if (!flip.delete(i)) flip.add(i);
          next.push({ ...how, flip });
        }
        for (const i of sections) for (const by of PASS_DOWN) if (by !== (how.down.get(i) ?? 0)) next.push({ ...how, down: new Map([...how.down, [i, by]]) });
        let better: { c: Candidate; how: typeof how } | null = null;
        for (const h of next) {
          if (tries-- <= 0) break;
          const tried = compose(c.made.chosen, c.made.bands, h);
          const cost = exactly(tried) + (PASS_COUNTS * (h.flip.size + [...h.down.values()].filter(Boolean).length)) / PASS_ROUNDS;
          if (cost >= least - 1e-9) continue;
          least = cost;
          better = { c: tried, how: h };
        }
        if (!better) break;
        best = better.c;
        how = better.how;
        left = over(best);
      }
      return best;
    };
    const picked = turnedPairs(letPass(cheapest(list, (c) => costs.get(c)!)), exactly);
    const costOfPlaces = new Map<ReadonlyMap<string, Point>, number>();
    const costAt = (pos: ReadonlyMap<string, Point>): number => {
      let cost = costOfPlaces.get(pos);
      if (cost === undefined) costOfPlaces.set(pos, (cost = exactly({ ...picked, pos: new Map(pos) })));
      return cost;
    };
    const untangled = uncrossed(picked.pos, plans.flatMap(({ structure: s }) => s.units.map((u) => ({ members: u.members, adj: s.adj }))), foot, (now, then) => costAt(then) <= costAt(now) + 1e-9);
    const chosen = { ...picked, pos: untangled };
    const origin = originOf(scope, chosen.pos.keys(), where);
    const top = framed ? framed.y - (framed.tier - scopeTop) * TIER_STEP : origin.y - chosen.extent.y;
    commit(chosen.pos, origin.x - chosen.extent.x, top, chosen.owner, chosen.frames);
  }
  return result;
}
