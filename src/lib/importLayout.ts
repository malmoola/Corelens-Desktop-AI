/**
 * Where a list of imported devices is put down.
 *
 * A sheet has no positions, so its rows go down in a grid under whatever is
 * already on the page. Rows that share a site are kept together — each site
 * a block of its own, in the order the sheet first names it — so a
 * multi-site inventory arrives as its sites rather than as one long grid
 * with the sites interleaved.
 */

export interface SiteBlock {
  site: string;
  /** Positions in the list that was passed in. */
  indexes: number[];
}

/** The fewest columns a block is given: what every import had, whatever its size. */
export const IMPORT_COLUMNS = 6;
export const IMPORT_STEP_X = 230;
export const IMPORT_STEP_Y = 140;
/** Between one site's block and the next: room for a frame round each. */
export const IMPORT_SITE_GAP = 180;
/** How much wider than tall what is put down should come out: about a page's shape. */
const PAGE_SHAPE = 1.5;
/** The room left between two blocks, across and down, beyond a row's own step. */
const BETWEEN_BLOCKS = IMPORT_SITE_GAP - IMPORT_STEP_Y + 100;

/**
 * The columns a block of so many devices is given: six, as ever, until six
 * columns would make it taller than a page is wide, then as many as bring
 * it to about a page's shape. Six whatever the count put 640 devices down
 * in a strip 107 rows long, which no window shows.
 */
export function importColumns(count: number): number {
  return Math.max(IMPORT_COLUMNS, Math.ceil(Math.sqrt((count * IMPORT_STEP_Y * PAGE_SHAPE) / IMPORT_STEP_X)));
}

export function placeBySite(
  rows: readonly { site?: string }[],
  origin: { x: number; y: number },
): { positions: { x: number; y: number }[]; blocks: SiteBlock[] } {
  const order: string[] = [];
  const members = new Map<string, number[]>();
  rows.forEach((r, i) => {
    const site = r.site?.trim() ?? '';
    if (!members.has(site)) {
      members.set(site, []);
      order.push(site);
    }
    members.get(site)!.push(i);
  });
  const positions: { x: number; y: number }[] = rows.map(() => ({ x: origin.x, y: origin.y }));
  const several = order.length > 1;
  // Each site's block, sized by its own count.
  const sized = order.map((site) => {
    const indexes = members.get(site)!;
    const columns = Math.min(importColumns(indexes.length), Math.max(1, indexes.length));
    return {
      indexes,
      columns,
      width: columns * IMPORT_STEP_X + (several ? BETWEEN_BLOCKS : 0),
      height: Math.ceil(indexes.length / columns) * IMPORT_STEP_Y + (several ? BETWEEN_BLOCKS : 0),
    };
  });
  // The blocks go down in the sheet's order, left to right in rows no wider
  // than brings the whole to about a page's shape: one under another for a
  // few sites, as it always was, and rows of them for many, which one under
  // another made the same strip.
  const area = sized.reduce((sum, b) => sum + b.width * b.height, 0);
  const widest = Math.max(0, ...sized.map((b) => b.width));
  const across = Math.max(widest, Math.sqrt(area * PAGE_SHAPE));
  let x = 0;
  let y = origin.y;
  let rowHeight = 0;
  for (const block of sized) {
    if (x > 0 && x + block.width > across) {
      x = 0;
      y += rowHeight;
      rowHeight = 0;
    }
    block.indexes.forEach((at, i) => {
      positions[at] = { x: origin.x + x + (i % block.columns) * IMPORT_STEP_X, y: y + Math.floor(i / block.columns) * IMPORT_STEP_Y };
    });
    x += block.width;
    rowHeight = Math.max(rowHeight, block.height);
  }
  return { positions, blocks: order.filter((s) => s !== '').map((site) => ({ site, indexes: members.get(site)! })) };
}
