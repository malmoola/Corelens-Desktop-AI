/**
 * Where a port label sits on its link.
 *
 * Beside the line, not on it, a fixed distance from the end it belongs to —
 * how ports are labelled on a drawn diagram — and past the device's own
 * name when the link leaves downward through it: on a tiered diagram a
 * glyph's name hangs below it, straight across the path of every link to
 * the tier beneath, and a label a third of the way along landed on top of
 * it. Parallel cables out of one end are ranked and each rank goes a
 * chip-length further along, so two chips never share a spot.
 * Shared by the canvas and the export so both place them the same.
 */
import { measurePath, pointAtFraction, pointAtLength } from './pathMeasure';
import { shortInterface } from './shortInterface';

/** When port labels are drawn: always, only for the link or device being
 *  pointed at or selected, or never. */
export type PortLabelMode = 'always' | 'hover' | 'hidden';
export const PORT_LABEL_MODES: readonly PortLabelMode[] = ['always', 'hover', 'hidden'];

/** A port chip's height at its own size: the 10 px mono line and padding. */
export const CHIP_H = 18;

/** The smallest a port label's text may look on the screen, in pixels, and
 *  the size it is set at on the canvas. */
const PORT_MIN_SCREEN = 9;
const PORT_TEXT = 10;
/** How far a label may grow to stay readable; past the last step it gets
 *  no bigger, so a page zoomed right out is not buried in text. Half as large
 *  again at most: larger, the chips of a switch with several links no
 *  longer fit along their own links near it, and were pushed out into the
 *  space between the links. */
const PORT_SCALE_STEPS = [1, 1.25, 1.5];

/**
 * How much a port label is enlarged on the canvas at a zoom, so that its
 * text stays at least PORT_MIN_SCREEN pixels tall on the screen. In a few
 * steps, so a zoom redraws the labels only when it crosses one.
 */
export function portLabelScale(zoom: number): number {
  const need = PORT_MIN_SCREEN / (PORT_TEXT * Math.max(zoom, 0.001));
  return PORT_SCALE_STEPS.find((s) => s >= need) ?? PORT_SCALE_STEPS[PORT_SCALE_STEPS.length - 1]!;
}

/**
 * A port label as it is written on a link: every interface name in it in
 * its short form (GigabitEthernet1/0/1 is Gi1/0/1), the rest as it was. A
 * label may hold more than one name, a bundle and its members, so each
 * word that runs into a port number is shortened on its own.
 */
export function shortPortLabel(text: string): string {
  return text.replace(/[A-Za-z][A-Za-z-]*(?=\d)/g, (word) => shortInterface(word));
}

export interface ChipInput {
  /** The link's drawn length. */
  len: number;
  /** This link's rank among those leaving the same point, 0 first. */
  rank: number;
  /** The end's y and the unit direction the path leaves it in. */
  endY: number;
  dirY: number;
  /** Where the device's name block ends below the end, or null when the
   *  device has none in the way (a card, a shape, a link leaving sideways). */
  nameBottom: number | null;
  /** The centre label's width, 0 when there is none. */
  centreW: number;
  /** This chip's own width. */
  chipW: number;
  /** This chip's own height, CHIP_H unless it is drawn larger. */
  chipH?: number;
  /** The unit normal of the line where the chip sits, when known. The chip
   *  is set off the line by its own extent in that direction: half its
   *  width beside an upright run, half its height beside a level one. */
  normal?: { x: number; y: number };
}

export interface ChipPlace {
  /** Distance along the path from this end. */
  along: number;
  /** Perpendicular offset of the chip's centre from the line. */
  off: number;
}

/** A glyph's name block height, in flow units, from what it shows: the name,
 *  then the address and the status when details are on, and a maintenance
 *  line. The canvas sets them at 12 and 10 px with line-height 1.35. */
export function nameBlockHeight(d: { showDetails?: boolean; maintenance?: boolean; addresses?: readonly { address?: string }[]; label?: string }): number {
  let h = 6 + 16; // the gap under the glyph, then the name line
  if (d.showDetails) {
    if (d.addresses?.some((a) => a.address && a.address !== d.label)) h += 14;
    h += 14; // the status line
    if (d.maintenance) h += 14;
  }
  return h;
}

/** How much of that is kept for the status line, which is only there while a
 *  check has something to say: a time, or what is wrong. */
export function statusRoom(d: { showDetails?: boolean }): number {
  return d.showDetails ? 14 : 0;
}
/** The status line is that wide at the most: `Not answering`, or a time. */
const STATUS_W = 44;

/** A chip's width from its text: the mono face at 10 px, plus the padding.
 *  Enlarged by `k`, only the text grows: the padding is set in pixels. */
export function chipWidthOf(text: string, k = 1): number {
  return text.length * 6.4 * k + 12;
}

/** The gap between a port chip and the line it labels. */
const CHIP_GAP = 6;
/** And where there is no room for that: the padding round the letters keeps
 *  them off the line still. */
const CHIP_GAP_CLOSE = 1;

/** How far a chip's middle is from the line `along` from its end: its own
 *  extent across the line and the gap, and outside the centre label where
 *  it is level with it. (18: half a chip and half a label, with a hair
 *  between them.) */
function chipOff(c: ChipInput, along: number, gap = CHIP_GAP): number {
  const h = c.chipH ?? CHIP_H;
  const half = c.normal ? Math.abs(c.normal.x) * (c.chipW / 2) + Math.abs(c.normal.y) * (h / 2) : c.chipW / 2;
  const level = c.centreW > 0 && Math.abs(along - c.len / 2) < 18;
  return (level ? c.centreW / 2 : 0) + half + gap;
}

export function placePortChip(c: ChipInput): ChipPlace {
  // A chip-length per rank, or neighbouring chips still overlap; capped so a
  // short link's chip stays on its own half.
  // A link ends on its device's ring now, already clear of the drawing, so
  // the first chip sits closer to the end than it did when links ran on to
  // the artwork (it was 46) — or on a link between two tiers both chips and
  // the centre label were left fighting over the middle.
  let along = Math.min(32 + c.rank * 66, c.len * (0.4 - 0.08 * Math.min(c.rank, 3)));
  // Leaving downward through the name: past it, with a little air, but never
  // beyond the middle, where it would be the other end's.
  if (c.nameBottom !== null && c.dirY > 0.5) {
    const clear = (c.nameBottom + (c.chipH ?? CHIP_H) / 2 - 1 - c.endY) / c.dirY;
    along = Math.max(along, Math.min(clear, c.len * 0.5));
  }
  // Beside the line; level with the centre label, outside it rather than
  // under it.
  return { along, off: chipOff(c, along) };
}

/**
 * Where the centre label goes when nothing has moved it: the middle, unless
 * the middle of a short link down from a glyph is inside that glyph's name
 * block — two tiers a hand apart put the cable tag straight over the name
 * above it. Then it slides down past the name, never beyond three quarters,
 * where it would be the other end's business. A fraction of the length.
 */
export function centreLabelFraction(c: { len: number; endY: number; dirY: number; nameBottom: number | null }): number {
  if (c.nameBottom === null || c.dirY <= 0.5 || c.len <= 0) return 0.5;
  const clear = (c.nameBottom + 10 - c.endY) / c.dirY;
  const f = clear / c.len;
  return f > 0.5 ? Math.min(0.75, f) : 0.5;
}

/** A placed chip, for pushing apart. `ux`/`uy` is the way along its link
 *  away from its own device: the one direction it may move without leaving
 *  the line it labels. */
export interface ChipBox {
  key: string;
  x: number;
  y: number;
  w: number;
  h: number;
  ux: number;
  uy: number;
  /** Put there by hand: it stays, and the others move round it. */
  fixed?: boolean;
  /** The link it labels. The two chips of a link are drawn or hidden
   *  together: one alone is read as the port at the far end. */
  link?: string;
  /** How far along its link from its own end it rests, and how long the
   *  link is: what keeps the two chips of a short link in their own order. */
  at?: number;
  len?: number;
  /** On a link whose ends face each other, the way it leaves the chip's own
   *  device, a unit vector: the chip nearer each device is its own. */
  away?: { x: number; y: number };
  /** The places along its own link the chip may be moved to, in order, each
   *  beside the line as its resting place is, or on it. A chip with a
   *  track is moved only along it, and is hidden where no place on it is
   *  free, rather than being put somewhere off its link. */
  readonly track?: readonly TrackPlace[];
  /** Where the chip may be drawn when it has no free place and its link is
   *  selected all the same: beside its line, and further off it. */
  readonly aside?: readonly TrackPlace[];
  /** What the track was worked out from, when it is worked out on being
   *  read: two chips from one of these have the same track, which is then
   *  told without reading either. */
  from?: object;
}

/** A place on a link a chip may be moved to: how far along the link from the
 *  chip's own end it is, and how far off the line (`CHIP_GAP` unless it
 *  says), or that it is on it. */
export interface TrackPlace {
  x: number;
  y: number;
  at?: number;
  gap?: number;
  on?: true;
}

/** Where a chip went: its place, and whether it found no free place on its
 *  link and is not drawn. Its place is then where it goes while its link is
 *  selected, which shows it for as long as that lasts. */
export interface ChipAt {
  x: number;
  y: number;
  hidden?: true;
}

/** How far a chip may be pushed, and in what steps. */
const PUSH_STEP = 6;
const PUSH_STEPS = 16;
const PUSH_GAP = 2;
/** How many further places the first chip of a link is tried at when the
 *  second finds none. */
const PAIR_TRIES = 10;
const CELL = 96;
/** Cells either side of the origin that a cell's number tells apart: far
 *  more than any page is wide. */
const CELL_SPAN = 1 << 20;

/** A drawn link's line, for the chips of the others to keep off. */
export interface ChipLine {
  id: string;
  path: string;
}

/** A chip beside its line is a gap off it (`CHIP_GAP`), and at least as far
 *  from every other line, or it would read as that one's. On its
 *  own line it has only to leave the letters clear: the padding round them
 *  is not counted. */
const ON_LINE_X = -3;
const ON_LINE_Y = -2;
/** The longest piece of a line filed as one: a long slanting run filed whole
 *  would be in every cell of the box round it. */
const LINE_PIECE = CELL * 2;

/** Whether the run from (x0, y0) to (x1, y1) enters the box about (x, y),
 *  `hw` and `hh` either side. */
function runEnters(x0: number, y0: number, x1: number, y1: number, x: number, y: number, hw: number, hh: number): boolean {
  let t0 = 0;
  let t1 = 1;
  const dx = x1 - x0;
  const dy = y1 - y0;
  for (let i = 0; i < 4; i += 1) {
    const p = i === 0 ? -dx : i === 1 ? dx : i === 2 ? -dy : dy;
    const q = i === 0 ? x0 - (x - hw) : i === 1 ? x + hw - x0 : i === 2 ? y0 - (y - hh) : y + hh - y0;
    if (p === 0) {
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
  return true;
}

/**
 * Pushes overlapping port chips apart, in one greedy pass.
 *
 * Ranking parallel cables keeps the chips of links leaving the same point
 * apart, but two links leaving one device from neighbouring ports, or a
 * chip of one device reaching the chip of the next, still landed on each
 * other, and a chip beside its own link could stand on the next one's line
 * and be read as that one's port. Each link in turn, the chips placed by
 * hand first, then by key, so every link works out the same answer, has its
 * chips slid along it, away from their devices, until each clears the chips
 * already placed, the devices and the lines of the other links. A link one
 * of whose two chips finds no place has neither drawn, and leaves its room
 * to the next; but where one was put by hand the other is drawn too, on its
 * own line if nowhere else, since the one that stays would be read alone. Bounded: a chip that cannot be cleared within a short
 * distance stays at the last place tried, or is hidden where its places are
 * given (`track`), rather than wandering off to the far end.
 */
export function pushChips(
  chips: readonly ChipBox[],
  /** What chips keep off besides each other: the devices, by their middle
   *  and size, as the chips are given. */
  obstacles: readonly { x: number; y: number; w: number; h: number }[] = [],
  /** The links' lines, which every link's chips but its own keep off. */
  lines: Iterable<ChipLine> = [],
): Map<string, ChipAt> {
  const order = [...chips].sort((a, b) => (a.fixed === b.fixed ? (a.key < b.key ? -1 : a.key > b.key ? 1 : 0) : a.fixed ? -1 : 1));
  // The boxes placed so far, by the cells of a coarse grid each lies over.
  // A cell is named by one number: a place is tried for every chip in the
  // way of another, and a name made of text for each try was most of the
  // pass.
  type Placed = { x: number; y: number; w: number; h: number };
  /** A chip put somewhere, and how far along its link that is. */
  type Put = { box: Placed; at: number | undefined };
  const grid = new Map<number, Placed[]>();
  const cellAt = (cx: number, cy: number) => (cx + CELL_SPAN) * (2 * CELL_SPAN) + cy + CELL_SPAN;
  const meets = (o: Placed, x: number, y: number, w: number, h: number) =>
    Math.abs(o.x - x) * 2 < o.w + w + PUSH_GAP * 2 && Math.abs(o.y - y) * 2 < o.h + h + PUSH_GAP * 2;
  const hits = (x: number, y: number, w: number, h: number) => {
    const x2 = Math.floor((x + w / 2) / CELL);
    const y1 = Math.floor((y - h / 2) / CELL);
    const y2 = Math.floor((y + h / 2) / CELL);
    for (let cx = Math.floor((x - w / 2) / CELL); cx <= x2; cx += 1) {
      for (let cy = y1; cy <= y2; cy += 1) {
        const list = grid.get(cellAt(cx, cy));
        if (!list) continue;
        for (const o of list) if (meets(o, x, y, w, h)) return true;
      }
    }
    return false;
  };
  const place = (o: Placed) => {
    const x2 = Math.floor((o.x + o.w / 2) / CELL);
    const y1 = Math.floor((o.y - o.h / 2) / CELL);
    const y2 = Math.floor((o.y + o.h / 2) / CELL);
    for (let cx = Math.floor((o.x - o.w / 2) / CELL); cx <= x2; cx += 1) {
      for (let cy = y1; cy <= y2; cy += 1) {
        const cell = cellAt(cx, cy);
        const list = grid.get(cell);
        if (list) list.push(o);
        else grid.set(cell, [o]);
      }
    }
  };
  // The lines' runs, by the same cells: four numbers a run, and whose it is.
  const runs = new Map<number, { of: string[]; at: number[] }>();
  const fileRun = (id: string, x0: number, y0: number, x1: number, y1: number) => {
    const pieces = Math.max(1, Math.ceil(Math.max(Math.abs(x1 - x0), Math.abs(y1 - y0)) / LINE_PIECE));
    for (let i = 0; i < pieces; i += 1) {
      const ax = x0 + ((x1 - x0) * i) / pieces;
      const ay = y0 + ((y1 - y0) * i) / pieces;
      const bx = x0 + ((x1 - x0) * (i + 1)) / pieces;
      const by = y0 + ((y1 - y0) * (i + 1)) / pieces;
      const cx2 = Math.floor((Math.max(ax, bx) + CHIP_GAP) / CELL);
      const cy1 = Math.floor((Math.min(ay, by) - CHIP_GAP) / CELL);
      const cy2 = Math.floor((Math.max(ay, by) + CHIP_GAP) / CELL);
      for (let cx = Math.floor((Math.min(ax, bx) - CHIP_GAP) / CELL); cx <= cx2; cx += 1) {
        for (let cy = cy1; cy <= cy2; cy += 1) {
          const cell = cellAt(cx, cy);
          let list = runs.get(cell);
          if (!list) runs.set(cell, (list = { of: [], at: [] }));
          list.of.push(id);
          list.at.push(ax, ay, bx, by);
        }
      }
    }
  };
  for (const l of lines) {
    const pts = measurePath(l.path).pts;
    const count = pts.length / 2;
    // A curve is cut finer than a chip needs: every other point of it.
    const step = count > 12 ? 2 : 1;
    for (let i = 0; i + 1 < count; i += step) {
      const n = Math.min(count - 1, i + step);
      fileRun(l.id, pts[i * 2]!, pts[i * 2 + 1]!, pts[n * 2]!, pts[n * 2 + 1]!);
    }
  }
  /** Whether a chip of `link` there stands on another link's line, or
   *  nearer it than its own. */
  const onLine = (link: string | undefined, x: number, y: number, w: number, h: number, gap: number | null) => {
    if (link === undefined || runs.size === 0) return false;
    const hw = w / 2 + (gap ?? ON_LINE_X);
    const hh = h / 2 + (gap ?? ON_LINE_Y);
    const x2 = Math.floor((x + w / 2) / CELL);
    const y1 = Math.floor((y - h / 2) / CELL);
    const y2 = Math.floor((y + h / 2) / CELL);
    for (let cx = Math.floor((x - w / 2) / CELL); cx <= x2; cx += 1) {
      for (let cy = y1; cy <= y2; cy += 1) {
        const list = runs.get(cellAt(cx, cy));
        if (!list) continue;
        for (let i = 0; i < list.of.length; i += 1) {
          if (list.of[i] !== link && runEnters(list.at[i * 4]!, list.at[i * 4 + 1]!, list.at[i * 4 + 2]!, list.at[i * 4 + 3]!, x, y, hw, hh)) return true;
        }
      }
    }
    return false;
  };
  for (const o of obstacles) place(o);

  const clear = (c: ChipBox, x: number, y: number, gap: number | null) => !hits(x, y, c.w, c.h) && !onLine(c.link, x, y, c.w, c.h, gap);
  /** The places a chip may have, in the order it is tried at them, each
   *  found when it is asked for: a chip that is clear where it rests stays
   *  there, and its track, worked out when it is first read, never is. */
  const placesOf = (c: ChipBox): ((n: number) => Put | null) => {
    const put = (x: number, y: number, at: number | undefined): Put => ({ box: { x, y, w: c.w, h: c.h }, at });
    if (c.fixed) return (n) => (n === 0 ? put(c.x, c.y, c.at) : null);
    const found: Put[] = [];
    // -1 is where it rests.
    let next = -1;
    let track: readonly TrackPlace[] | undefined;
    return (n) => {
      while (found.length <= n) {
        if (next === -1) {
          next = 0;
          if (clear(c, c.x, c.y, CHIP_GAP)) {
            found.push(put(c.x, c.y, c.at));
            continue;
          }
          if (!(track = c.track)) {
            let { x, y } = c;
            for (let i = 0; i < PUSH_STEPS && !clear(c, x, y, CHIP_GAP); i += 1) {
              x += c.ux * PUSH_STEP;
              y += c.uy * PUSH_STEP;
            }
            found.push(put(x, y, undefined));
          }
          continue;
        }
        // Asked for more than where it rests.
        track ??= c.track;
        const p = track?.[next];
        if (!p) return null;
        next += 1;
        if (clear(c, p.x, p.y, p.on ? null : (p.gap ?? CHIP_GAP))) found.push(put(p.x, p.y, p.at));
      }
      return found[n]!;
    };
  };
  /** Whether a link's two chips may stand at these two places: off each
   *  other, neither past the other or level with it, and on a link whose
   *  ends face each other in the order of the devices. A curve between two
   *  tiers runs level in the middle, and the port of the lower device above
   *  it, that of the upper one below, is each read as the other's. */
  const inOrder = (c: ChipBox, a: Put, b: Put): boolean => {
    if (meets(a.box, b.box.x, b.box.y, b.box.w, b.box.h)) return false;
    if (a.at !== undefined && b.at !== undefined && c.len !== undefined && a.at + b.at > c.len - CHIP_GAP) return false;
    return !c.away || (b.box.x - a.box.x) * c.away.x + (b.box.y - a.box.y) * c.away.y >= CHIP_GAP;
  };

  const out = new Map<string, ChipAt>();
  const keep = (c: ChipBox, got: { box: Placed }) => {
    place(got.box);
    out.set(c.key, { x: got.box.x, y: got.box.y });
  };
  const hide = (c: ChipBox, at: { x: number; y: number } = c) => out.set(c.key, { x: at.x, y: at.y, hidden: true });
  /** Two chips that found no room, for as long as their link is selected:
   *  near their own ends and on no other link's line, whatever else is
   *  there, and off each other. */
  const hidePair = (c: ChipBox, d: ChipBox) => {
    const off = (k: ChipBox) => [{ x: k.x, y: k.y, gap: CHIP_GAP } as TrackPlace, ...(k.aside ?? [])].filter((p) => !onLine(k.link, p.x, p.y, k.w, k.h, null));
    const theirs = off(d);
    // Each nearer its own device, as on any other link, where that can be.
    for (const ordered of c.away ? [true, false] : [false]) {
      for (const p of off(c)) {
        const q = theirs.find((t) => !meets({ x: p.x, y: p.y, w: c.w, h: c.h }, t.x, t.y, d.w, d.h) && (!ordered || (t.x - p.x) * c.away!.x + (t.y - p.y) * c.away!.y >= CHIP_GAP));
        if (!q) continue;
        hide(c, p);
        hide(d, q);
        return;
      }
    }
    hide(c);
    hide(d);
  };
  /** The chips put by hand, by their link: they come first in the order. */
  const held = new Map<string, Put>();
  /** The place of a chip whose link's other one was put by hand and stays:
   *  the first free one that leaves the two in order; else on its own line
   *  as near its end as clears the other, whatever else is there. */
  const besideHeld = (c: ChipBox, other: Put): Put => {
    const places = placesOf(c);
    for (let n = 0; ; n += 1) {
      const p = places(n);
      if (!p) break;
      if (inOrder(c, p, other)) return p;
    }
    const at = (p: { x: number; y: number; at?: number }): Put => ({ box: { x: p.x, y: p.y, w: c.w, h: c.h }, at: p.at });
    const track = c.track ?? [];
    const own = [...track.filter((p) => p.on), ...track.filter((p) => !p.on)].map(at);
    // Put past the middle, the other one leaves no place that is in order:
    // then only off it.
    return own.find((p) => inOrder(c, p, other)) ?? places(0) ?? own.find((p) => !meets(p.box, other.box.x, other.box.y, other.box.w, other.box.h)) ?? at(c);
  };
  for (let i = 0; i < order.length; i += 1) {
    const c = order[i]!;
    const next = order[i + 1];
    if (c.fixed || c.link === undefined || !next || next.link !== c.link || next.fixed) {
      const other = c.fixed || c.link === undefined ? undefined : held.get(c.link);
      const got = other ? besideHeld(c, other) : placesOf(c)(0);
      if (got) keep(c, got);
      else hide(c);
      if (c.fixed && c.link !== undefined && got) held.set(c.link, got);
      continue;
    }
    // Both chips of a link: placed together, or neither is drawn. The first
    // takes its place and the second goes round it; where that leaves the
    // second none, the first takes the next of its own, a few times over. On
    // a short link the first place of the one is often the only one the
    // other could have.
    i += 1;
    const ours = placesOf(c);
    const theirs = placesOf(next);
    let a: Put | null = null;
    let b: Put | null = null;
    for (let k = 0; k <= PAIR_TRIES && !b; k += 1) {
      a = ours(k);
      if (!a) break;
      for (let n = 0; !b; n += 1) {
        const p = theirs(n);
        if (!p) break;
        if (inOrder(c, a, p)) b = p;
      }
      // The other has no place at all, whatever this one does.
      if (!theirs(0)) break;
    }
    if (a && b) {
      keep(c, a);
      keep(next, b);
    } else hidePair(c, next);
  }
  return out;
}

/** A chip's resting place beside its link, the way along the link away from
 *  its device there, and the further places along the link it may be
 *  pushed to. The track is worked out when it is first read: it is most of
 *  what an anchor costs, and only a chip that has to move needs it, so a
 *  link moving under a drag pays for its two resting places and no more. */
export interface PortAnchor {
  x: number;
  y: number;
  ux: number;
  uy: number;
  /** How far along the link from this end it rests, and the link's length. */
  at: number;
  len: number;
  /** The way the link leaves this end, where its two ends face each other. */
  away?: { x: number; y: number };
  readonly track: TrackPlace[];
  readonly aside: TrackPlace[];
}

/** How far along its link, as a share of the length, a chip may be pushed:
 *  short of the middle, so it is never nearer the other device than its own. */
const TRACK_REACH = 0.45;
/** The most steps along its link a chip is tried from where it rests: a port's
 *  name further from its device than this is not near it any more. */
const TRACK_STEPS = 40;
/** How many of those are tried beside the line before the places on it are:
 *  a chip is on its line where the room beside it, near its own end, is
 *  other links'. */
const BESIDE_STEPS = 8;

/**
 * Where along the drawn path the two port labels sit, and where each may be
 * pushed to.
 *
 * A fixed distance from each end, on the drawn path rather than the straight
 * chord between the ends: two parallel cables share the chord, and their
 * chips stacked on it, where on the drawn path the lanes have separated.
 * Each chip is set off the line by its own extent across the line under it,
 * on the side the chord gives, which puts the two ends' chips on opposite
 * sides. Its track is the same placement taken a push-step at a time
 * along the path, up to short of the middle and, on a short link, nearer
 * its end, so a chip moved to clear another follows the line round its
 * corners rather than leaving it; and then on the line itself. The middle is
 * that of the part of the link in sight: what runs behind a device's name is
 * not there to be labelled.
 */
export function portAnchors(
  edgePath: string,
  rank: number,
  ends: { source: { nameBottom: number | null; spare?: number; chipW: number }; target: { nameBottom: number | null; spare?: number; chipW: number }; centreW: number; chipH: number },
): { s: PortAnchor; t: PortAnchor } | null {
  const measured = measurePath(edgePath);
  const len = measured.total;
  if (!len || !Number.isFinite(len)) return null;
  const at = (l: number) => pointAtLength(measured, Math.min(len, Math.max(0, l)))!;
  const unit = (a: { x: number; y: number }, b: { x: number; y: number }) => {
    const d = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    return { x: (b.x - a.x) / d, y: (b.y - a.y) / d };
  };
  // The chord from end to end gives the side: a local tangent read in the
  // jog of a nearly straight step path points anywhere.
  const chord = unit(at(0), at(len));
  // Whether the link leaves each device toward the other, down the page or
  // across it: a curve that sets off on a slant between two tiers is read
  // from the upper to the lower all the same.
  const from = unit(at(0), at(4));
  const back = unit(at(len), at(len - 4));
  const along = Math.abs(from.y) >= Math.abs(from.x) ? { x: 0, y: Math.sign(from.y) } : { x: Math.sign(from.x), y: 0 };
  const facing = from.x * back.x + from.y * back.y < -0.5 && along.x * chord.x + along.y * chord.y > 0.3;
  const away = { source: along, target: { x: -along.x, y: -along.y } };
  // How much of each end runs behind its own device's name.
  const behindName = (end: 'source' | 'target') => {
    const { nameBottom } = ends[end];
    if (nameBottom === null) return 0;
    const dirY = (end === 'source' ? from : back).y;
    // The line kept for a status is empty most of the time: on a short link
    // it is half the room there is.
    return dirY > 0.5 ? Math.min(len * 0.8, Math.max(0, (nameBottom - (ends[end].spare ?? 0) - at(end === 'source' ? 0 : len).y) / dirY)) : 0;
  };
  const behind = { source: behindName('source'), target: behindName('target') };
  const place = (end: 'source' | 'target'): PortAnchor => {
    const leaving = end === 'source' ? from : back;
    const endY = end === 'source' ? at(0).y : at(len).y;
    const input: ChipInput = { len, rank, endY, dirY: leaving.y, nameBottom: ends[end].nameBottom, centreW: ends.centreW, chipW: ends[end].chipW, chipH: ends.chipH };
    // The direction of travel away from this end; the chip goes to its left.
    const u = end === 'source' ? chord : { x: -chord.x, y: -chord.y };
    // Square to the run the chip is actually on, on the chord's side: on a
    // link that drops out of a device and then runs a long way across,
    // square to the chord is mostly *up*, back onto the device's name.
    const beside = (along: number, otherSide = false, gap = CHIP_GAP) => {
      const l = end === 'source' ? along : len - along;
      // As even a stretch either side as there is: at the very end of a
      // short curve the line is upright, not on the slant it takes further in.
      const reach = Math.min(6, Math.max(1, Math.min(l, len - l)));
      const here = end === 'source' ? unit(at(l - reach), at(l + reach)) : unit(at(l + reach), at(l - reach));
      let nx = -here.y;
      let ny = here.x;
      if (nx * -u.y + ny * u.x < 0 !== otherSide) {
        nx = -nx;
        ny = -ny;
      }
      const off = chipOff({ ...input, normal: { x: nx, y: ny } }, along, gap);
      const pt = at(l);
      return { x: pt.x + nx * off, y: pt.y + ny * off, ux: here.x, uy: here.y };
    };
    // Only on a straight run: square to a corner is a diagonal, and a chip
    // set off that way stands off both runs.
    const straight = (along: number, least = 0.99) => {
      const l = end === 'source' ? along : len - along;
      const reached = Math.min(6, l, len - l);
      // At the very end there is no corner to stand on.
      if (reached < 1) return true;
      const a = unit(at(l - reached), at(l));
      const b = unit(at(l), at(l + reached));
      return a.x * b.x + a.y * b.y > least;
    };
    // Resting on a corner, it rests a step or two further on instead.
    let rest = placePortChip(input).along;
    // As far as a chip goes along the link: short of the middle of what is
    // in sight of it.
    const reach = behind.source || behind.target ? behind[end] + (len - behind.source - behind.target) * 0.5 : len * TRACK_REACH;
    if (behind[end]) rest = Math.max(rest, Math.min(reach, behind[end] + ends.chipH / 2 + CHIP_GAP));
    for (let i = 0; i < 3 && !straight(rest) && rest + PUSH_STEP <= len / 2; i += 1) rest += PUSH_STEP;
    // Pushed, a chip tries the other side of its line at the same distance
    // before going further along: the nearer its own end, the better, and
    // where links fan out of one device the space between two of them is
    // often taken while the far side of the last is free. On a short link it
    // is tried nearer its end as well.
    const nearest = behind[end];
    const nearestOn = Math.max(nearest, Math.abs(leaving.x) * (input.chipW / 2) + Math.abs(leaving.y) * (ends.chipH / 2) + PUSH_GAP);
    const besideAt = (a: number, gap = CHIP_GAP): TrackPlace[] => {
      // A curve that turns within a hand's width has no straight run; a
      // corner turns a good deal more than it does.
      if (a !== rest && !straight(a, 0.8)) return [];
      return (a === rest && gap === CHIP_GAP ? [true] : [false, true]).map((other) => {
        const p = beside(a, other, gap);
        return { x: p.x, y: p.y, at: a, gap };
      });
    };
    const onLineAt = (a: number): TrackPlace[] => {
      if (a < nearestOn) return [];
      const p = at(end === 'source' ? a : len - a);
      const mid = at(len / 2);
      // Not on the link's own centre label.
      if (ends.centreW > 0 && Math.abs(p.x - mid.x) * 2 < ends.centreW + input.chipW && Math.abs(p.y - mid.y) < ends.chipH) return [];
      return [{ x: p.x, y: p.y, at: a, on: true }];
    };
    const steps = (from: number, to: number) => {
      const out: number[] = [];
      for (let i = from; i <= to; i += from === 0 ? 1 : 2) {
        const further = rest + i * PUSH_STEP;
        // The last step nearer is what is left of one.
        const nearer = Math.max(nearest, rest - i * PUSH_STEP);
        if (i === 0 || further <= reach) out.push(further);
        if (i > 0 && nearer < rest - (i - 1) * PUSH_STEP) out.push(nearer);
      }
      return out;
    };
    const places = (): TrackPlace[] => {
      const near = steps(0, BESIDE_STEPS);
      const far = steps(BESIDE_STEPS + 1, TRACK_STEPS);
      return [
        near.flatMap((a) => besideAt(a)),
        near.flatMap((a) => besideAt(a, CHIP_GAP_CLOSE)),
        near.flatMap(onLineAt),
        far.flatMap((a) => besideAt(a)),
        far.flatMap(onLineAt),
        // Under a name with a status beneath it, beside that as well.
        ends.source.spare || ends.target.spare ? near.flatMap((a) => besideAt(a, STATUS_W / 2 + PUSH_GAP * 2)) : [],
      ].flat();
    };
    // A row of its own further off for each of the two, where the line is
    // too short for both side by side.
    const rows = (): TrackPlace[] => [CHIP_GAP, CHIP_GAP + ends.chipH + PUSH_GAP * 2, CHIP_GAP + 2 * (ends.chipH + PUSH_GAP * 2)].flatMap((gap) => steps(0, BESIDE_STEPS).flatMap((a) => besideAt(a, gap)));
    let track: TrackPlace[] | null = null;
    let aside: TrackPlace[] | null = null;
    return {
      ...beside(rest), at: rest, len, away: facing ? away[end] : undefined,
      get track() { return (track ??= places()); },
      get aside() { return (aside ??= rows()); },
    };
  };
  return { s: place('source'), t: place('target') };
}

/** The first stretch of a path, up to its first straight run — where
 *  parallel cables out of one handle coincide. */
export function pathStart(d: string): string {
  const l = d.indexOf('L');
  return d.slice(0, l > 0 ? l : 24);
}

/** Each link's rank among those leaving from exactly where it does: how
 *  many others start there with an id ordered before its own. */
export function ranksByStart(links: readonly { id: string; path: string }[]): Map<string, number> {
  const starts = new Map<string, string[]>();
  for (const l of links) {
    const key = pathStart(l.path);
    const list = starts.get(key);
    if (list) list.push(l.id);
    else starts.set(key, [l.id]);
  }
  const out = new Map<string, number>();
  for (const list of starts.values()) {
    list.sort();
    list.forEach((id, i) => out.set(id, i));
  }
  return out;
}

/** One end of a link, for its port label: the text as written (short
 *  form), where along the link it was put by hand as a fraction, and where
 *  its device's name block ends when the device has one. */
export interface PortLabelEnd {
  text?: string;
  at?: number;
  nameBottom: number | null;
  /** How much of the name block is kept for a line that need not be there
   *  (`statusRoom`). */
  spare?: number;
}

/** A link's port labels to be placed: its drawn path, its rank among the
 *  links leaving from where it does, its centre label's width, and how
 *  much the chips are enlarged (1 at their own size). */
export interface PortLabelLink {
  id: string;
  path: string;
  rank: number;
  centreW: number;
  k?: number;
  source: PortLabelEnd;
  target: PortLabelEnd;
}

/** Where a link's two chips rest and may be pushed to, at its chips' size. */
export function portLabelAnchors(l: PortLabelLink): { s: PortAnchor; t: PortAnchor } | null {
  const k = l.k ?? 1;
  return portAnchors(l.path, l.rank, {
    source: { nameBottom: l.source.nameBottom, spare: l.source.spare, chipW: chipWidthOf(l.source.text ?? '', k) },
    target: { nameBottom: l.target.nameBottom, spare: l.target.spare, chipW: chipWidthOf(l.target.text ?? '', k) },
    centreW: l.centreW,
    chipH: CHIP_H * k,
  });
}

/** One chip as the pushing pass takes it: at its resting place with its
 *  track, or, put along the link by hand, on the line there and fixed. */
export function portChipBox(
  key: string,
  anchor: PortAnchor | undefined,
  text: string | undefined,
  at: number | undefined,
  path: string,
  k = 1,
): ChipBox | null {
  if (!text || !anchor) return null;
  const w = chipWidthOf(text, k);
  const h = CHIP_H * k;
  // The chip's track is its anchor's, read when the chip has to move.
  const link = key.slice(0, key.lastIndexOf(':'));
  if (at === undefined) return { key, link, x: anchor.x, y: anchor.y, w, h, ux: anchor.ux, uy: anchor.uy, at: anchor.at, len: anchor.len, away: anchor.away, from: anchor, get track() { return anchor.track; }, get aside() { return anchor.aside; } };
  const p = pointAtFraction(path, at);
  const along = (key.endsWith(':t') ? 1 - at : at) * anchor.len;
  return p ? { key, link, x: p.x, y: p.y, w, h, ux: 0, uy: 0, at: along, len: anchor.len, fixed: true } : null;
}

/** How much of a glyph's square its drawing fills. The rest is as empty as
 *  the page: between two tiers a hand apart it is half the room there is. */
const GLYPH_DRAWN = 0.86;

/** What port chips keep off: each device's box (a glyph's drawing, not the
 *  empty square round it) and, under a glyph, its name block, as wide as its text at
 *  12 px up to the 190 it wraps at. A zone is a backdrop and is not kept
 *  off. */
export function chipObstacles(
  shapes: readonly { x: number; y: number; w: number; h: number; round: boolean; zone?: boolean; nameH?: number; nameK?: number; label?: string;
    /** How much of `nameH` is the status line, and whether one may be there
     *  now: it is a word or a time in the middle, and nothing else. */
    statusH?: number; status?: boolean }[],
): { x: number; y: number; w: number; h: number }[] {
  return shapes
    .filter((b) => !b.zone)
    .flatMap((b) => {
      const drawn = b.round ? GLYPH_DRAWN : 1;
      const box = { x: b.x + b.w / 2, y: b.y + b.h / 2, w: b.w * drawn, h: b.h * drawn };
      if (!b.round || !b.nameH) return [box];
      // A name drawn larger takes that much more, and its first line is taller.
      const k = b.nameK ?? 1;
      const w = Math.min(190 * k, Math.max(b.w, (b.label ?? '').length * 7.2 * k + 4));
      const nameH = b.nameH - (b.statusH ?? 0) + 16 * (k - 1);
      const name = { x: b.x + b.w / 2, y: b.y + b.h + nameH / 2, w, h: nameH };
      return b.statusH && b.status ? [box, name, { x: name.x, y: b.y + b.h + nameH + b.statusH / 2, w: STATUS_W, h: b.statusH }] : [box, name];
    });
}

/** A placed port label: its middle and size, or hidden where its link had
 *  no free place for it or for the one at its other end. */
export interface PlacedPortLabel {
  x: number;
  y: number;
  w: number;
  h: number;
  hidden?: true;
}

/**
 * Every port label on a page at once, away from the canvas: rested beside
 * its own link at its own end, then pushed along that link clear of the
 * other chips, of the devices and their names and of the other links' lines,
 * and hidden, with the one at the other end, where no place on its link is
 * free. The same steps the canvas takes link by link through
 * its register, for a drawing made off the screen. Keyed `<link id>:s` and
 * `<link id>:t`.
 */
export function layoutPortLabels(
  links: readonly PortLabelLink[],
  obstacles: readonly { x: number; y: number; w: number; h: number }[],
): Map<string, PlacedPortLabel> {
  const boxes: ChipBox[] = [];
  for (const l of links) {
    if (!l.source.text && !l.target.text) continue;
    const a = portLabelAnchors(l);
    if (!a) continue;
    const s = portChipBox(`${l.id}:s`, a.s, l.source.text, l.source.at, l.path, l.k);
    const t = portChipBox(`${l.id}:t`, a.t, l.target.text, l.target.at, l.path, l.k);
    if (s) boxes.push(s);
    if (t) boxes.push(t);
  }
  const size = new Map(boxes.map((b) => [b.key, b]));
  const out = new Map<string, PlacedPortLabel>();
  for (const [key, at] of pushChips(boxes, obstacles, links)) {
    const b = size.get(key)!;
    out.set(key, { x: at.x, y: at.y, w: b.w, h: b.h, ...(at.hidden ? { hidden: true as const } : {}) });
  }
  return out;
}
