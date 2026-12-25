/**
 * Fitting a diagram onto paper.
 *
 * An export sized to its own contents is the right default — nobody wants a
 * screenshot with margins — but it is the wrong thing to drop into a document.
 * A page has a size, and a diagram that arrives at 2,431 by 870 pixels gets
 * scaled by whoever pastes it, badly, once per document.
 *
 * Sizes are in CSS pixels at 96 dpi, which is what an SVG width means and what
 * a browser prints at.
 */
import { PAGE_SIZES, PRINT_ACTUAL_ZOOM, type Orientation } from './pageSize';

export type { Orientation };

export interface PaperSize {
  id: string;
  name: string;
  /** Portrait dimensions, in CSS pixels at 96 dpi. */
  width: number;
  height: number;
}

/**
 * The papers a file can be sized to: "fit", which is the diagram's own
 * size, and every size a page can be given on the canvas. There is one list
 * of sizes, `PAGE_SIZES`, in the canvas's units of 1/144 inch; this is the
 * same list in CSS pixels, so a size added there is offered here.
 */
export const PAPERS: PaperSize[] = [
  // Named by whoever shows it, in the interface's own words.
  { id: 'fit', name: '', width: 0, height: 0 },
  ...PAGE_SIZES.map((s) => ({ id: s.id, name: s.name, width: Math.round(s.w * PRINT_ACTUAL_ZOOM), height: Math.round(s.h * PRINT_ACTUAL_ZOOM) })),
];

export function paperById(id: string | undefined): PaperSize {
  return PAPERS.find((p) => p.id === id) ?? PAPERS[0]!;
}

/**
 * The paper a page's files and its print are sized to.
 *
 * A page given a size on the canvas is that size wherever it goes: its
 * picture, its PDF, its sheets and its print. Only a page with no size of
 * its own takes what was chosen for the export, which is "fit" unless a
 * size was picked. The files and the print once read two settings, so a
 * page drawn as A3 printed on A3 and exported sized to the diagram.
 */
export function paperFor(
  own: { id: string; orientation: Orientation } | undefined,
  chosen: { paper: string | undefined; orientation: Orientation },
): { paper: PaperSize; orientation: Orientation; own: boolean } {
  const mine = own ? PAPERS.find((p) => p.id === own.id && p.width > 0) : undefined;
  if (own && mine) return { paper: mine, orientation: own.orientation === 'portrait' ? 'portrait' : 'landscape', own: true };
  return { paper: paperById(chosen.paper), orientation: chosen.orientation, own: false };
}

/** The sheet's dimensions once the orientation is applied. */
export function sheetSize(paper: PaperSize, orientation: Orientation): { w: number; h: number } {
  if (paper.width === 0) return { w: 0, h: 0 };
  return orientation === 'landscape'
    ? { w: paper.height, h: paper.width }
    : { w: paper.width, h: paper.height };
}

export interface Placement {
  /** Sheet dimensions. */
  width: number;
  height: number;
  /** What the content is multiplied by. */
  scale: number;
  /** Where the content's top-left goes on the sheet. */
  x: number;
  y: number;
}

export interface SheetBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** What is put on the sheet beside the drawing, each at its own size. */
export interface SheetBlocks {
  /** The height of a block run across the top, the margins' width. */
  header?: number;
  /** The height of a block run across the foot, the margins' width. */
  footer?: number;
  /** The legend's size when it may be at most this wide; 0 asks for it in
   *  one column. */
  legend?: (maxWidth: number) => { w: number; h: number };
}

export interface SheetLayout extends Placement {
  /** What the blocks are multiplied by: 1 unless the sheet is too small to
   *  hold them at their own size. */
  blockScale: number;
  /** The room the drawing was fitted into. */
  area: SheetBox;
  header: SheetBox | null;
  footer: SheetBox | null;
  legend: SheetBox | null;
}

/** The space between a block and the drawing. */
const BLOCK_GAP = 12;
/** The most of the sheet's height the blocks may take before they are
 *  shrunk with it. */
const BLOCK_SHARE = 0.4;

/**
 * The title block, the legend and the drawing on one sheet, all inside the
 * margins and none over another.
 *
 * The blocks keep their own size, so a title block or a legend is as
 * readable on A4 as on A3, and the drawing is fitted to the room they leave
 * (never enlarged: a small diagram blown up to fill A3 is a diagram with
 * enormous text and four devices on it). With no blocks it is the drawing
 * alone, centred inside the margins. A header runs across the top and a
 * footer across the foot; the legend sits in the bottom-right corner of
 * what is left, below the drawing or beside it, whichever leaves the drawing
 * larger. Only a sheet too small to hold the blocks at their size shrinks
 * them.
 */
export function layoutSheet(
  content: { width: number; height: number },
  sheet: { w: number; h: number },
  margin: number,
  blocks: SheetBlocks,
): SheetLayout | null {
  if (sheet.w === 0 || sheet.h === 0) return null;
  const ux = margin;
  const uy = margin;
  const uw = Math.max(1, sheet.w - margin * 2);
  const uh = Math.max(1, sheet.h - margin * 2);
  const head = blocks.header ?? 0;
  const foot = blocks.footer ?? 0;
  const strip = blocks.legend?.(uw) ?? null;
  const reserved = (head ? head + BLOCK_GAP : 0) + (foot ? foot + BLOCK_GAP : 0) + (strip ? strip.h + BLOCK_GAP : 0);
  const k = Math.min(1, reserved > 0 ? (uh * BLOCK_SHARE) / reserved : 1, strip ? uw / strip.w : 1);
  const gap = BLOCK_GAP * k;

  const header = head ? { x: ux, y: uy, w: uw, h: head * k } : null;
  const footer = foot ? { x: ux, y: uy + uh - foot * k, w: uw, h: foot * k } : null;
  const top = uy + (header ? header.h + gap : 0);
  const bottom = uy + uh - (footer ? footer.h + gap : 0);
  const free = { x: ux, y: top, w: uw, h: Math.max(1, bottom - top) };
  const fits = (a: SheetBox) => Math.min(1, a.w / content.width, a.h / content.height);

  let area: SheetBox = free;
  let legend: SheetBox | null = null;
  if (blocks.legend) {
    // Laid out again at the width it has once shrunk: never taller.
    const s = blocks.legend(uw / k);
    const sw = Math.min(uw, s.w * k);
    const sh = s.h * k;
    const below = { x: ux, y: top, w: uw, h: Math.max(1, free.h - sh - gap) };
    const c = blocks.legend(0);
    const cw = c.w * k;
    const ch = c.h * k;
    const beside = cw + gap < uw && ch <= free.h ? { x: ux, y: top, w: uw - cw - gap, h: free.h } : null;
    if (beside && fits(beside) > fits(below)) {
      area = beside;
      legend = { x: ux + uw - cw, y: bottom - ch, w: cw, h: ch };
    } else {
      area = below;
      legend = { x: ux + uw - sw, y: bottom - sh, w: sw, h: sh };
    }
  }
  const scale = fits(area);
  return {
    width: sheet.w,
    height: sheet.h,
    scale,
    x: area.x + (area.w - content.width * scale) / 2,
    y: area.y + (area.h - content.height * scale) / 2,
    blockScale: k,
    area,
    header,
    footer,
    legend,
  };
}

/**
 * How many sheets a drawing covers at its own size.
 *
 * For the case the fit does not serve: a rack elevation or a campus map that
 * is meant to be printed across several pages and taped together, rather than
 * shrunk until the port labels cannot be read.
 */
export function sheetsFor(
  content: { width: number; height: number },
  sheet: { w: number; h: number },
  margin = 36,
): { across: number; down: number; total: number } {
  if (sheet.w === 0 || sheet.h === 0) return { across: 1, down: 1, total: 1 };
  const usableW = Math.max(1, sheet.w - margin * 2);
  const usableH = Math.max(1, sheet.h - margin * 2);
  const across = Math.max(1, Math.ceil(content.width / usableW));
  const down = Math.max(1, Math.ceil(content.height / usableH));
  return { across, down, total: across * down };
}

/** The diagram-space rectangle each sheet covers, at full size.
 *  Row-major from the top-left. The paper's printable area (sheet minus
 *  margins) sets the tile size, so a tile prints at 1:1. */
export function tileRects(
  content: { x: number; y: number; width: number; height: number },
  sheet: { w: number; h: number },
  margin = 36,
): { x: number; y: number; w: number; h: number; row: number; col: number }[] {
  if (sheet.w === 0 || sheet.h === 0) {
    return [{ x: content.x, y: content.y, w: content.width, h: content.height, row: 0, col: 0 }];
  }
  const usableW = Math.max(1, sheet.w - margin * 2);
  const usableH = Math.max(1, sheet.h - margin * 2);
  const across = Math.max(1, Math.ceil(content.width / usableW));
  const down = Math.max(1, Math.ceil(content.height / usableH));
  const tiles: { x: number; y: number; w: number; h: number; row: number; col: number }[] = [];
  for (let row = 0; row < down; row += 1) {
    for (let col = 0; col < across; col += 1) {
      tiles.push({
        x: content.x + col * usableW,
        y: content.y + row * usableH,
        w: usableW,
        h: usableH,
        row,
        col,
      });
    }
  }
  return tiles;
}
