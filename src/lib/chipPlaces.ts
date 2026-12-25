/**
 * Where the chips over folded fans stand so that each can be read.
 *
 * A chip keeps its size on screen while the devices under it draw together
 * as the view goes out, so far out the chips of a row of switches lay over
 * each other, and what one said was behind the next. Each stands under its
 * device where there is room, and otherwise at the nearest free place, the
 * ones that say something is down first. Where there is none near, as under
 * a hundred switches in a row, a chip is drawn as a dot under its device
 * until the view comes closer: moved further it would be read as another
 * device's, and all of them together would hide the drawing.
 */
import type { HealthStatus } from '../types/domain';

export interface ChipBox {
  id: string;
  /** The middle of the chip's top edge where it would stand by itself, in
   *  pixels. */
  x: number;
  y: number;
  w: number;
  worst: HealthStatus;
}

export interface ChipShift {
  dx: number;
  dy: number;
}

/** How far apart two chips stay. */
const GAP = 3;
/** How many rows a chip is tried in, its own the first. Never above: there
 *  it would lie over its device and the ones beside it. */
const ROWS = 5;
/** How far from its own place a chip still reads as its device's. */
const FAR = 140;

const FIRST: Partial<Record<HealthStatus, number>> = { down: 0, warning: 1 };

/** Where the chips go: how far each is moved from its own place, for those
 *  that do not stay, and the ones there is no room for. No two of the rest
 *  overlap. */
export function placeChips(chips: readonly ChipBox[], height: number): { shifts: Map<string, ChipShift>; tight: Set<string> } {
  const order = [...chips].sort((a, b) => (FIRST[a.worst] ?? 2) - (FIRST[b.worst] ?? 2) || a.y - b.y || a.x - b.x || (a.id < b.id ? -1 : 1));
  const placed: { l: number; r: number; t: number }[] = [];
  const shifts = new Map<string, ChipShift>();
  const tight = new Set<string>();
  const step = height + GAP;
  for (const c of order) {
    let best: ChipShift | null = null;
    let least = FAR;
    for (let k = 0; k < ROWS; k += 1) {
      const dy = k * step;
      if (dy >= least) break;
      const dx = nearestFree(c.x, c.w, placed.filter((p) => Math.abs(p.t - (c.y + dy)) < step));
      const way = Math.hypot(dx, dy);
      if (way < least) {
        least = way;
        best = { dx, dy };
      }
    }
    if (!best) {
      tight.add(c.id);
      continue;
    }
    placed.push({ l: c.x + best.dx - c.w / 2, r: c.x + best.dx + c.w / 2, t: c.y + best.dy });
    if (best.dx !== 0 || best.dy !== 0) shifts.set(c.id, best);
  }
  return { shifts, tight };
}

/** The least way sideways to where a chip clears everything in its row. */
function nearestFree(x: number, w: number, row: readonly { l: number; r: number }[]): number {
  const clear = (at: number) => row.every((p) => at + w / 2 + GAP <= p.l + 1e-6 || at - w / 2 - GAP >= p.r - 1e-6);
  if (clear(x)) return 0;
  // Free places begin where one of the row ends.
  let best = Infinity;
  for (const p of row) {
    for (const at of [p.l - GAP - w / 2, p.r + GAP + w / 2]) {
      if (Math.abs(at - x) < Math.abs(best) && clear(at)) best = at - x;
    }
  }
  return best;
}
