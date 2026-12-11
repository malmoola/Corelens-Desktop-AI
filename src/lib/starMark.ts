/**
 * The star on a starred device, and how it keeps a size that can be seen.
 *
 * A device is starred to be found again, so a star that shrinks with the
 * drawing into a yellow speck has stopped doing its one job. It is drawn
 * at `STAR_SIZE` at full size, and zoomed out it is enlarged against the
 * zoom so that it never falls below `STAR_MIN_SCREEN` on screen. The
 * enlargement goes in a few steps, so that a turn of the wheel does not
 * restyle every star on the page on every frame.
 */

/** Across, in diagram pixels, at full size. */
export const STAR_SIZE = 22;

/** The least it is across on screen, in pixels. */
export const STAR_MIN_SCREEN = 14;

/** The enlargements it takes, smallest first. */
const STEPS = [1, 1.5, 2, 3, 4, 6, 8, 12, 16];

/** What the star is multiplied by at this zoom: 1 at full size and closer,
 *  and the least step that keeps it `STAR_MIN_SCREEN` across. */
export function starScale(zoom: number): number {
  const z = Math.max(zoom, 0.001);
  const need = STAR_MIN_SCREEN / (STAR_SIZE * z);
  // Past the last step, doubling: still a step at a time.
  return STEPS.find((s) => s >= need) ?? 2 ** Math.ceil(Math.log2(need));
}
