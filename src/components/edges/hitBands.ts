/**
 * The bands links are pressed by: how wide each is, and which of several
 * under the pointer is meant. The layer they are drawn in is
 * edgeHitLayer.tsx.
 */
import { measurePath, nearestFraction, pointAtLength } from '../../lib/pathMeasure';

/** How wide a link's band is to press on, on screen. */
const BAND = 12;
/** And at most on the page: not half a device, which a link running behind
 *  it leaves the rest of. */
const BAND_MOST = 36;

/** The width of the links' bands on the page at a zoom. */
export function hitBandWidth(zoom: number): number {
  return Math.min(BAND / Math.max(0.01, zoom), BAND_MOST);
}

/** Of several lines, the index of the one nearest a point of the page; the
 *  last of them, which is drawn over the others, where they are as near,
 *  give or take `alike`. -1 where none has a length. */
export function nearestBand(paths: readonly string[], x: number, y: number, alike = 0.5): number {
  const gaps = paths.map((d) => {
    const f = nearestFraction(d, x, y);
    if (f === null) return Infinity;
    const m = measurePath(d);
    const p = pointAtLength(m, m.total * f)!;
    return Math.hypot(p.x - x, p.y - y);
  });
  const least = Math.min(...gaps);
  return least === Infinity ? -1 : gaps.reduce((last, g, i) => (g <= least + alike ? i : last), -1);
}
