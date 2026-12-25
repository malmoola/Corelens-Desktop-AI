/**
 * The Ask AI window's size and its button's place: how a drag on an edge
 * resizes the window, how the arrow keys do the same, and where the button
 * may be put. Pure, so the arithmetic is tested without a browser; the
 * component measures and remembers.
 *
 * The window is held to the bottom right of the screen, so its free edges
 * are the left and the top, and its grip is the top-left corner: a drag to
 * the left or up makes it larger.
 */

export interface Size {
  w: number;
  h: number;
}

export interface Point {
  x: number;
  y: number;
}

/** The smallest the window is still usable at. */
export const CHAT_MIN: Size = { w: 320, h: 240 };

/**
 * What the rest of the window keeps beside a docked chat, as its root font
 * size and as pixels, whichever is more. Down to this the top bar holds one
 * row, the strip above the diagram fits and the diagram has a column; below
 * 820 px the window's layout is a single column with nothing beside it.
 */
const BESIDE_REM = 72;
const BESIDE_PX = 840;

/**
 * The widest a chat docked to the right may be in a window this wide, or 0
 * where the window has no room for one beside the work: it floats there.
 */
export function dockRoom(view: { w: number; rem: number }): number {
  const room = Math.floor(view.w - Math.max(BESIDE_PX, BESIDE_REM * view.rem));
  return room >= CHAT_MIN.w ? room : 0;
}

/** The room kept between the window and the screen's edge. */
export const MARGIN = 16;

/** How far one arrow key resizes the window. */
const STEP = 24;

/** How far a press may move and still be a click. */
const DRAG_PX = 4;

export type Edge = 'left' | 'top' | 'corner';

/** A size fitted between the smallest usable and the window's room. */
export function clampSize(s: Size, view: Size): Size {
  const maxW = Math.max(CHAT_MIN.w, view.w - 2 * MARGIN);
  const maxH = Math.max(CHAT_MIN.h, view.h - 2 * MARGIN);
  return {
    w: Math.round(Math.min(maxW, Math.max(CHAT_MIN.w, s.w))),
    h: Math.round(Math.min(maxH, Math.max(CHAT_MIN.h, s.h))),
  };
}

/** The size after a drag of `dx`, `dy` on one of the free edges. */
export function resizeFrom(start: Size, edge: Edge, dx: number, dy: number, view: Size): Size {
  return clampSize(
    {
      w: edge === 'top' ? start.w : start.w - dx,
      h: edge === 'left' ? start.h : start.h - dy,
    },
    view,
  );
}

/** The size after an arrow key on the grip, or null for any other key. */
export function nudgeSize(s: Size, key: string, view: Size): Size | null {
  const d: Record<string, [number, number]> = {
    ArrowLeft: [-STEP, 0],
    ArrowRight: [STEP, 0],
    ArrowUp: [0, -STEP],
    ArrowDown: [0, STEP],
  };
  const move = d[key];
  return move ? resizeFrom(s, 'corner', move[0], move[1], view) : null;
}

/** Where the button may be: wholly inside the window, a little off its edge. */
export function clampButton(p: Point, button: Size, view: Size): Point {
  const edge = MARGIN / 2;
  const maxX = Math.max(edge, view.w - button.w - edge);
  const maxY = Math.max(edge, view.h - button.h - edge);
  return {
    x: Math.round(Math.min(maxX, Math.max(edge, p.x))),
    y: Math.round(Math.min(maxY, Math.max(edge, p.y))),
  };
}

/**
 * Where the button sits until it is dragged somewhere else: the window's
 * bottom right corner, this far from its right and bottom edges.
 */
export const CORNER = { right: 8, bottom: 3 };

/**
 * The room the corner keeps for a button of this size: the button and the
 * same margin on both of its sides. Whatever reaches the corner (the strip
 * along the dock's bottom, the folded dock, the foot under a full screen)
 * is at least this tall and keeps this much of its right end clear, so the
 * button lies over nothing that can be pressed.
 */
export function cornerRoom(button: Size): Size {
  return { w: Math.ceil(button.w + 2 * CORNER.right), h: Math.ceil(button.h + 2 * CORNER.bottom) };
}

/**
 * Whether a button put at `p` would reach into the corner's room. It is
 * then the corner's: half in the room it would lie over the end of a strip
 * that had kept clear only of the corner itself.
 */
export function inCorner(p: Point, button: Size, view: Size): boolean {
  const room = cornerRoom(button);
  return p.x + button.w > view.w - room.w && p.y + button.h > view.h - room.h;
}

/** Whether a press has moved far enough to be a drag rather than a click. */
export function isDrag(dx: number, dy: number): boolean {
  return Math.hypot(dx, dy) > DRAG_PX;
}

function parse(raw: string | null): Record<string, unknown> | null {
  if (!raw) return null;
  try {
    const v: unknown = JSON.parse(raw);
    return typeof v === 'object' && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

const finite = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);

/** A size as it was kept, or null when what was kept is not one. */
export function readSize(raw: string | null): Size | null {
  const o = parse(raw);
  if (!o || !finite(o.w) || !finite(o.h) || o.w <= 0 || o.h <= 0) return null;
  return { w: o.w, h: o.h };
}

/** A place as it was kept, or null when what was kept is not one. */
export function readPoint(raw: string | null): Point | null {
  const o = parse(raw);
  if (!o || !finite(o.x) || !finite(o.y)) return null;
  return { x: o.x, y: o.y };
}
