/**
 * Whether what a layout placed can still be seen.
 *
 * A layout of the whole page is shown whole when it is done. One of a
 * selection, or one that only straightens what is there, leaves the view
 * where it is while its result is still inside it: the person was looking
 * at those devices, and a view that jumps away from them is worse than one
 * that stays.
 */

export interface ViewBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The part of the drawing a window shows: `viewport` is where the drawing
 *  is moved to and how far it is zoomed, `size` the window's size on screen. */
export function shownPart(viewport: { x: number; y: number; zoom: number }, size: { width: number; height: number }): ViewBox {
  const zoom = viewport.zoom || 1;
  return { x: -viewport.x / zoom, y: -viewport.y / zoom, width: size.width / zoom, height: size.height / zoom };
}

/** Whether any of the boxes is not wholly inside what is shown. */
export function leftTheView(boxes: readonly ViewBox[], shown: ViewBox): boolean {
  if (shown.width <= 0 || shown.height <= 0) return false;
  return boxes.some((b) => b.x < shown.x || b.y < shown.y || b.x + b.width > shown.x + shown.width || b.y + b.height > shown.y + shown.height);
}
