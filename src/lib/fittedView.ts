/**
 * What becomes of the view when the canvas changes size or another page
 * comes in front.
 *
 * React Flow holds the drawing by the canvas's top left corner. A page
 * fitted beside a wide panel stayed small in one half of the canvas when
 * the panel closed, one fitted to the whole canvas went under the panel
 * that opened, and every page was shown at the last page's zoom and place.
 * So the view knows whether it is still the one a fit gave: then it is
 * fitted again for the new size. One a person has moved is theirs, and
 * keeps the middle of what it shows.
 */
import type { View } from './farView';

export interface Size {
  width: number;
  height: number;
}

/** Works a fitted view out for the canvas and the page as they are now;
 *  null where there is nothing to fit. */
export type Fit = () => View | null;

let last: { view: View; fit: Fit } | null = null;

/** Two views no eye could tell apart: a glide lands within a rounding of
 *  where it was sent. */
export function sameView(a: View, b: View): boolean {
  return Math.abs(a.x - b.x) < 0.5 && Math.abs(a.y - b.y) < 0.5 && Math.abs(a.zoom / b.zoom - 1) < 0.001;
}

/** Says which fit gave the view now shown. */
export function fittedBy(fit: Fit, view: View): void {
  last = { view, fit };
}

/** The view just fitted stays as it is, and is given by another fit when
 *  the canvas changes size: where a limit held for that once. */
export function fittedInstead(fit: Fit): void {
  if (last) last = { view: last.view, fit };
}

/** Shows what a fit gives and remembers it, so the page can be fitted again
 *  while nobody has moved it. Null where there was nothing to fit. */
export function showFit(rf: { setViewport: (v: View, o?: { duration: number }) => unknown }, fit: Fit, duration?: number): View | null {
  const view = fit();
  if (!view) return null;
  fittedBy(fit, view);
  void rf.setViewport(view, duration ? { duration } : undefined);
  return view;
}

/** The fit this view is still that of; null once it has been moved. */
export function fitOf(now: View): Fit | null {
  return last && sameView(last.view, now) ? last.fit : null;
}

/** A view that keeps the middle of what it shows as the canvas changes size. */
export function keepMiddle(v: View, from: Size, to: Size): View {
  return { x: v.x + (to.width - from.width) / 2, y: v.y + (to.height - from.height) / 2, zoom: v.zoom };
}

/** Whether any of the boxes is, at least in part, in sight. */
export function anyInSight(boxes: readonly { x: number; y: number; w: number; h: number }[], v: View, size: Size): boolean {
  return boxes.some((b) => {
    const x = b.x * v.zoom + v.x;
    const y = b.y * v.zoom + v.y;
    return x < size.width && y < size.height && x + b.w * v.zoom > 0 && y + b.h * v.zoom > 0;
  });
}
