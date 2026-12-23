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

/** A chip's width from its text: the mono face at 10 px, plus the padding.
 *  Enlarged by `k`, only the text grows: the padding is set in pixels. */
export function chipWidthOf(text: string, k = 1): number {
  return text.length * 6.4 * k + 12;
}

/** The gap between a port chip and the line it labels. */
const CHIP_GAP = 6;

/** How far a chip's middle is from the line `along` from its end: its own
 *  extent across the line and the gap, and outside the centre label where
 *  it is level with it. (18: half a chip and half a label, with a hair
 *  between them.) */
function chipOff(c: ChipInput, along: number): number {
  const h = c.chipH ?? CHIP_H;
  const half = c.normal ? Math.abs(c.normal.x) * (c.chipW / 2) + Math.abs(c.normal.y) * (h / 2) : c.chipW / 2;
  const level = c.centreW > 0 && Math.abs(along - c.len / 2) < 18;
  return (level ? c.centreW / 2 : 0) + half + CHIP_GAP;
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
  /** The places further along its own link the chip may be moved to, in
   *  order, each beside the line as its resting place is. A chip with a
   *  track is moved only along it, and is hidden where no place on it is
   *  free, rather than being put somewhere off its link. */
  readonly track?: readonly { x: number; y: number }[];
  /** What the track was worked out from, when it is worked out on being
   *  read: two chips from one of these have the same track, which is then
   *  told without reading either. */
  from?: object;
}

/** Where a chip went: its place, and whether it found no free place on its
 *  link and is not drawn. */
export interface ChipAt {
  x: number;
  y: number;
  hidden?: true;
}

/** How far a chip may be pushed, and in what steps. */
const PUSH_STEP = 6;
const PUSH_STEPS = 16;
const PUSH_GAP = 2;
const CELL = 96;
/** Cells either side of the origin that a cell's number tells apart: far
 *  more than any page is wide. */
const CELL_SPAN = 1 << 20;

/**
 * Pushes overlapping port chips apart, in one greedy pass.
 *
 * Ranking parallel cables keeps the chips of links leaving the same point
 * apart, but two links leaving one device from neighbouring ports, or a
 * chip of one device reaching the chip of the next, still landed on each
 * other. Each chip in turn — the ones placed by hand first, then by key, so
 * every link works out the same answer — is slid along its own link, away
 * from its device, until it clears the chips already placed. Bounded: a chip
 * that cannot be cleared within a short distance stays at the last place
 * tried rather than wandering off to the far end. A chip on a device is
 * slid off it the same way.
 */
export function pushChips(
  chips: readonly ChipBox[],
  /** What chips keep off besides each other: the devices, by their middle
   *  and size, as the chips are given. */
  obstacles: readonly { x: number; y: number; w: number; h: number }[] = [],
): Map<string, ChipAt> {
  const order = [...chips].sort((a, b) => (a.fixed === b.fixed ? (a.key < b.key ? -1 : a.key > b.key ? 1 : 0) : a.fixed ? -1 : 1));
  // The boxes placed so far, by the cells of a coarse grid each lies over.
  // A cell is named by one number: a place is tried for every chip in the
  // way of another, and a name made of text for each try was most of the
  // pass.
  type Placed = { x: number; y: number; w: number; h: number };
  const grid = new Map<number, Placed[]>();
  const cellAt = (cx: number, cy: number) => (cx + CELL_SPAN) * (2 * CELL_SPAN) + cy + CELL_SPAN;
  const hits = (x: number, y: number, w: number, h: number) => {
    const x2 = Math.floor((x + w / 2) / CELL);
    const y1 = Math.floor((y - h / 2) / CELL);
    const y2 = Math.floor((y + h / 2) / CELL);
    for (let cx = Math.floor((x - w / 2) / CELL); cx <= x2; cx += 1) {
      for (let cy = y1; cy <= y2; cy += 1) {
        const list = grid.get(cellAt(cx, cy));
        if (!list) continue;
        for (const o of list) {
          if (Math.abs(o.x - x) * 2 < o.w + w + PUSH_GAP * 2 && Math.abs(o.y - y) * 2 < o.h + h + PUSH_GAP * 2) return true;
        }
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
  for (const o of obstacles) place(o);
  const out = new Map<string, ChipAt>();
  for (const c of order) {
    let { x, y } = c;
    // A chip that is clear where it rests stays there, and its track is
    // never read: a track is worked out when it is first asked for.
    if (!c.fixed && hits(x, y, c.w, c.h)) {
      const track = c.track;
      if (track) {
        const free = track.find((p) => !hits(p.x, p.y, c.w, c.h));
        if (!free) {
          out.set(c.key, { x, y, hidden: true });
          continue;
        }
        ({ x, y } = free);
      } else {
        for (let i = 0; i < PUSH_STEPS && hits(x, y, c.w, c.h); i += 1) {
          x += c.ux * PUSH_STEP;
          y += c.uy * PUSH_STEP;
        }
      }
    }
    place({ x, y, w: c.w, h: c.h });
    out.set(c.key, { x, y });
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
  readonly track: { x: number; y: number }[];
}

/** How far along its link, as a share of the length, a chip may be pushed:
 *  short of the middle, so it is never nearer the other device than its own. */
const TRACK_REACH = 0.45;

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
 * further along the path, up to short of the middle, so a chip moved to
 * clear another follows the line round its corners rather than leaving it.
 */
export function portAnchors(
  edgePath: string,
  rank: number,
  ends: { source: { nameBottom: number | null; chipW: number }; target: { nameBottom: number | null; chipW: number }; centreW: number; chipH: number },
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
  const place = (end: 'source' | 'target'): PortAnchor => {
    const leaving = end === 'source' ? unit(at(0), at(4)) : unit(at(len), at(len - 4));
    const endY = end === 'source' ? at(0).y : at(len).y;
    const input: ChipInput = { len, rank, endY, dirY: leaving.y, nameBottom: ends[end].nameBottom, centreW: ends.centreW, chipW: ends[end].chipW, chipH: ends.chipH };
    // The direction of travel away from this end; the chip goes to its left.
    const u = end === 'source' ? chord : { x: -chord.x, y: -chord.y };
    // Square to the run the chip is actually on, on the chord's side: on a
    // link that drops out of a device and then runs a long way across,
    // square to the chord is mostly *up*, back onto the device's name.
    const beside = (along: number, otherSide = false) => {
      const l = end === 'source' ? along : len - along;
      const here = end === 'source' ? unit(at(l - 6), at(l + 6)) : unit(at(l + 6), at(l - 6));
      let nx = -here.y;
      let ny = here.x;
      if (nx * -u.y + ny * u.x < 0 !== otherSide) {
        nx = -nx;
        ny = -ny;
      }
      const off = chipOff({ ...input, normal: { x: nx, y: ny } }, along);
      const pt = at(l);
      return { x: pt.x + nx * off, y: pt.y + ny * off, ux: here.x, uy: here.y };
    };
    // Only on a straight run: square to a corner is a diagonal, and a chip
    // set off that way stands off both runs.
    const straight = (along: number) => {
      const l = end === 'source' ? along : len - along;
      const a = unit(at(l - 6), at(l));
      const b = unit(at(l), at(l + 6));
      return a.x * b.x + a.y * b.y > 0.99;
    };
    // Resting on a corner, it rests a step or two further on instead.
    let rest = placePortChip(input).along;
    for (let i = 0; i < 3 && !straight(rest) && rest + PUSH_STEP <= len / 2; i += 1) rest += PUSH_STEP;
    // Pushed, a chip tries the other side of its line at the same distance
    // before going further along: the nearer its own end, the better, and
    // where links fan out of one device the space between two of them is
    // often taken while the far side of the last is free.
    const along = (): { x: number; y: number }[] => {
      const track: { x: number; y: number }[] = [];
      for (let a = rest; a <= Math.max(rest, len * TRACK_REACH); a += PUSH_STEP) {
        if (!straight(a) && a !== rest) continue;
        for (const other of a === rest ? [true] : [false, true]) {
          const p = beside(a, other);
          track.push({ x: p.x, y: p.y });
        }
      }
      return track;
    };
    let track: { x: number; y: number }[] | null = null;
    return { ...beside(rest), get track() { return (track ??= along()); } };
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
    source: { nameBottom: l.source.nameBottom, chipW: chipWidthOf(l.source.text ?? '', k) },
    target: { nameBottom: l.target.nameBottom, chipW: chipWidthOf(l.target.text ?? '', k) },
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
  if (at === undefined) return { key, x: anchor.x, y: anchor.y, w, h, ux: anchor.ux, uy: anchor.uy, from: anchor, get track() { return anchor.track; } };
  const p = pointAtFraction(path, at);
  return p ? { key, x: p.x, y: p.y, w, h, ux: 0, uy: 0, fixed: true } : null;
}

/** What port chips keep off: each device's box (a glyph's with the ring
 *  round it) and, under a glyph, its name block, as wide as its text at
 *  12 px up to the 190 it wraps at. A zone is a backdrop and is not kept
 *  off. */
export function chipObstacles(
  shapes: readonly { x: number; y: number; w: number; h: number; round: boolean; zone?: boolean; nameH?: number; label?: string }[],
): { x: number; y: number; w: number; h: number }[] {
  return shapes
    .filter((b) => !b.zone)
    .flatMap((b) => {
      const ring = b.round ? 12 : 0;
      const box = { x: b.x + b.w / 2, y: b.y + b.h / 2, w: b.w + ring, h: b.h + ring };
      if (!b.round || !b.nameH) return [box];
      const w = Math.min(190, Math.max(b.w, (b.label ?? '').length * 7.2 + 4));
      return [box, { x: b.x + b.w / 2, y: b.y + b.h + b.nameH / 2, w, h: b.nameH }];
    });
}

/** A placed port label: its middle and size, or hidden where its link had
 *  no free place for it. */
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
 * other chips and of the devices and their names, and hidden where no place
 * on its link is free. The same steps the canvas takes link by link through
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
  for (const [key, at] of pushChips(boxes, obstacles)) {
    const b = size.get(key)!;
    out.set(key, { x: at.x, y: at.y, w: b.w, h: b.h, ...(at.hidden ? { hidden: true as const } : {}) });
  }
  return out;
}
