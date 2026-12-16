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
 *  no bigger, so a page zoomed right out is not buried in text. */
const PORT_SCALE_STEPS = [1, 1.25, 1.5, 2, 2.5];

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

/** A chip's width from its text: the mono face at 10 px, plus the padding. */
export function chipWidthOf(text: string): number {
  return text.length * 6.4 + 12;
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
  let off = c.chipW / 2 + 6;
  // Level with the centre label, step outside it rather than under it.
  // (18: half a chip and half a label, with a hair between them.)
  if (c.centreW > 0 && Math.abs(along - c.len / 2) < 18) off = c.centreW / 2 + c.chipW / 2 + 6;
  return { along, off };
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
}

/** How far a chip may be pushed, and in what steps. */
const PUSH_STEP = 6;
const PUSH_STEPS = 16;
const CHIP_GAP = 2;
const CELL = 96;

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
): Map<string, { x: number; y: number }> {
  const order = [...chips].sort((a, b) => (a.fixed === b.fixed ? (a.key < b.key ? -1 : a.key > b.key ? 1 : 0) : a.fixed ? -1 : 1));
  const grid = new Map<string, { x: number; y: number; w: number; h: number }[]>();
  const cellsOf = (x: number, y: number, w: number, h: number) => {
    const out: string[] = [];
    for (let cx = Math.floor((x - w / 2) / CELL); cx <= Math.floor((x + w / 2) / CELL); cx += 1) {
      for (let cy = Math.floor((y - h / 2) / CELL); cy <= Math.floor((y + h / 2) / CELL); cy += 1) out.push(`${cx},${cy}`);
    }
    return out;
  };
  const hits = (x: number, y: number, w: number, h: number) => {
    for (const cell of cellsOf(x, y, w, h)) {
      for (const o of grid.get(cell) ?? []) {
        if (Math.abs(o.x - x) * 2 < o.w + w + CHIP_GAP * 2 && Math.abs(o.y - y) * 2 < o.h + h + CHIP_GAP * 2) return true;
      }
    }
    return false;
  };
  for (const o of obstacles) {
    for (const cell of cellsOf(o.x, o.y, o.w, o.h)) {
      const list = grid.get(cell);
      if (list) list.push(o);
      else grid.set(cell, [o]);
    }
  }
  const out = new Map<string, { x: number; y: number }>();
  for (const c of order) {
    let { x, y } = c;
    if (!c.fixed) {
      for (let i = 0; i < PUSH_STEPS && hits(x, y, c.w, c.h); i += 1) {
        x += c.ux * PUSH_STEP;
        y += c.uy * PUSH_STEP;
      }
    }
    const placed = { x, y, w: c.w, h: c.h };
    for (const cell of cellsOf(x, y, c.w, c.h)) {
      const list = grid.get(cell);
      if (list) list.push(placed);
      else grid.set(cell, [placed]);
    }
    out.set(c.key, { x, y });
  }
  return out;
}
