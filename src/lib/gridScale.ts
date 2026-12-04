/**
 * A grid that follows the zoom.
 *
 * The grid is 12 units with a major line every fifth, and at 100 % that is a
 * readable spacing. Zoomed out to a quarter the minor lines are three
 * pixels apart and the page is a grey slab; zoomed in to four times they
 * are 48 apart and the page is mostly empty. So the gap doubles or halves
 * with the zoom to keep what is on screen between 8 and 16 pixels, the
 * major line stays every fifth, and snapping snaps to whatever is drawn —
 * the grid a person sees is the grid things land on.
 */

/** The grid at 100 %: minor, and a major every `MAJOR_EVERY` minors. */
export const BASE_MINOR = 12;
export const MAJOR_EVERY = 5;

/** The smallest spacing, on screen, before the gap doubles. */
const MIN_PX = 8;
/** The finest the grid goes: three halvings of the base gap. */
const FINEST_LEVEL = -3;

export type GridStyle = 'lines' | 'dots' | 'none';

export interface GridSpacing {
  /** The minor gap, in flow units. */
  minor: number;
  /** The major gap, in flow units: five minors. */
  major: number;
  /** How many doublings from the base: 0 at 100 %, 1 at half, −1 at twice. */
  level: number;
}

/** The grid spacing for a zoom: the base gap doubled until it is at least
 *  MIN_PX on screen, or halved while twice it still is. */
export function gridSpacing(zoom: number): GridSpacing {
  const z = Number.isFinite(zoom) && zoom > 0 ? zoom : 1;
  let level = 0;
  let minor = BASE_MINOR;
  while (minor * z < MIN_PX) { minor *= 2; level += 1; }
  while ((minor / 2) * z >= MIN_PX && level > FINEST_LEVEL) { minor /= 2; level -= 1; }
  return { minor, major: minor * MAJOR_EVERY, level };
}

/** The step snapping should use at this zoom: the visible minor gap. */
export function snapStep(zoom: number): number {
  return gridSpacing(zoom).minor;
}

/** How many steps the grid's own zoom takes across one band. */
export const GRID_ZOOM_STEPS = 4;

/** The zoom the grid is drawn at: the zoom held to a few steps per band of
 *  `gridSpacing`, each step's middle, so the pattern is drawn again only
 *  when its gap changes or a line or dot would be visibly thinner or
 *  thicker, and not on every tick of a wheel. Always in the same band as
 *  the zoom itself, so the gap it gives is the gap that is snapped to. */
export function gridZoom(zoom: number): number {
  if (!Number.isFinite(zoom) || zoom <= 0) return 1;
  const { level } = gridSpacing(zoom);
  // The band's lower edge, where the minor gap is exactly MIN_PX on screen.
  const low = MIN_PX / (BASE_MINOR * 2 ** level);
  let step = Math.max(0, Math.floor(Math.log2(zoom / low) * GRID_ZOOM_STEPS));
  // The finest band has no upper edge; every other ends a doubling up.
  if (level > FINEST_LEVEL) step = Math.min(GRID_ZOOM_STEPS - 1, step);
  return low * 2 ** ((step + 0.5) / GRID_ZOOM_STEPS);
}
