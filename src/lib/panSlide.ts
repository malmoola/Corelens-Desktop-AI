/**
 * Panning in WebKit: the picture of the diagram is slid, not painted again.
 *
 * While the diagram is dragged about nothing in it changes but its place.
 * Painted again at each step, a page of 150 devices cost 60 to 100 ms a
 * step in the application's window; slid as a layer it costs next to
 * nothing. Chromium gives that for a word in the stylesheet, a layer made
 * of the drawing for as long as the drag lasts, of which it keeps the part
 * near the window. In WebKit the same word made a layer of the whole
 * drawing, however little of it was in sight: 300 MB by the engine's own
 * count on a page of 640 devices. And that layer is painted at 100 % and
 * enlarged, so names are blurred above it.
 *
 * So here the layer is the pane and not the drawing: the pane grown by some
 * room on every side and cut off there. The drawing stands still in it, at
 * the zoom it is looked at with, and the pane is moved. When the drag has
 * used up the room the pane goes back over the window, the drawing is moved
 * in it by as much, and that one step paints again. What the layer can cost
 * is known before it is made, from the pane's size and the screen's pixel
 * ratio alone: the same whatever is drawn and however large the sheet
 * (`slideBytes`).
 *
 * React Flow keeps two more things in the pane beside the drawing, both
 * placed from the pane's corner. The frame a selection box leaves round what
 * it caught stands still with the drawing (`--slide-frame`): moved at every
 * step it would have what is under it painted again. The box itself, while
 * it is drawn, is the pointer's, and there is no slide under it.
 *
 * Not for a page large enough that elements are kept only for what is in
 * sight (lib/flowCull.ts): what it holds changes at every step, each change
 * paints the layer again, and that was measured slower than no layer.
 *
 * The stylesheet does the rest: `.react-flow[data-slid]`.
 */
import { getNodesBounds, type ReactFlowState } from '@xyflow/react';

/** What the layer may take, at four bytes a pixel of the screen. */
export const SLIDE_BYTES = 96 * 1024 * 1024;
/** What it may take where the pane alone is a large part of that, as in a
 *  window over the whole of a 5K screen (56 MB): twice the pane, which is a
 *  fifth of it on each side. */
export const SLIDE_PANES = 2;
/** And never more than this, whatever the pane: enough for that fifth on a
 *  6K screen (78 MB). */
export const SLIDE_BYTES_MOST = 192 * 1024 * 1024;
/** The most room a side, as a share of the pane: a drag from one edge of the
 *  pane to the other. More of it cost more to paint and saved little. */
export const SLIDE_ROOM = 1;
/** With less room than this there is no layer. At a fifth of the pane a
 *  start paints twice what a step without the layer does, and is due once
 *  in many steps: a fifth of a pane that large is some hundreds of pixels. */
export const SLIDE_ROOM_LEAST = 0.2;
/** A wheel or a trackpad scrolls in bursts, and one of a step or two is over
 *  before a layer has paid for itself: it is made for a burst that goes on. */
export const WHEEL_STEPS = 6;

export interface SlideRoom {
  x: number;
  y: number;
}

/** The most the layer may take for a pane that alone takes this much. */
export function slideBytes(pane: number): number {
  return Math.min(SLIDE_BYTES_MOST, Math.max(SLIDE_BYTES, SLIDE_PANES * pane));
}

/** The room round a pane of this size, in CSS pixels, or null where there is
 *  to be no layer. `ratio` is the screen's pixels to a CSS pixel. */
export function slideRoom(width: number, height: number, ratio: number): SlideRoom | null {
  const pane = width * height * ratio * ratio * 4;
  if (!(pane > 0)) return null;
  const share = Math.min(SLIDE_ROOM, (Math.sqrt(slideBytes(pane) / pane) - 1) / 2);
  if (share < SLIDE_ROOM_LEAST) return null;
  return { x: Math.floor(width * share), y: Math.floor(height * share) };
}

type Transform = ReactFlowState['transform'];

/** Where the drawing stands still in the pane, and the room it has. */
export interface SlideAnchor {
  at: Transform;
  room: SlideRoom;
}

/** How far the pane is moved for the view to be at `to`, or null when the
 *  room does not reach that far. On the screen's own pixels: a layer placed
 *  between two of them is blurred. */
export function slideTo(anchor: SlideAnchor, to: Transform, ratio: number): { x: number; y: number } | null {
  const x = to[0] - anchor.at[0];
  const y = to[1] - anchor.at[1];
  if (Math.abs(x) > anchor.room.x || Math.abs(y) > anchor.room.y) return null;
  return { x: Math.round(x * ratio) / ratio, y: Math.round(y * ratio) / ratio };
}

type Heard = Pick<ReactFlowState, 'transform' | 'nodes' | 'userSelectionActive'>;
interface FlowStore {
  getState: () => Heard & Pick<ReactFlowState, 'width' | 'height' | 'domNode' | 'nodeLookup'>;
  subscribe: (listener: (state: Heard, was: Heard) => void) => () => void;
}

/** The marks on the flow that say the view is being moved by hand: by a
 *  drag or the wheel (CanvasFlow), or by the hand held with space (Canvas). */
const HELD = ['data-moving', 'data-hand'] as const;

/**
 * Slides the pane for as long as the view is moved by hand without zooming.
 * Returns what puts everything back and stops.
 */
export function slidePans(store: FlowStore, ratio: () => number = () => window.devicePixelRatio || 1): () => void {
  const flow = store.getState().domNode;
  const pane = flow?.querySelector<HTMLElement>('.react-flow__pane');
  const drawing = pane?.querySelector<HTMLElement>('.react-flow__viewport');
  if (!flow || !pane || !drawing) return () => {};
  let anchor: SlideAnchor | null = null;
  let steps = 0;

  const stop = () => {
    steps = 0;
    if (!anchor) return;
    anchor = null;
    flow.removeAttribute('data-slid');
    pane.style.transform = '';
    for (const el of [pane, drawing]) for (const name of ['--slide-x', '--slide-y', '--slide-at', '--slide-frame']) el.style.removeProperty(name);
  };

  /** Where the drawing stands in the grown pane. */
  const stands = ({ at, room }: SlideAnchor) => `translate(${at[0] + room.x}px, ${at[1] + room.y}px) scale(${at[2]})`;

  /** The frame round what a box caught, where React Flow has it on the
   *  drawing. Said on the pane, from which the frame takes it: the frame
   *  may come and go while the pane is slid. */
  const placeFrame = (on: SlideAnchor) => {
    const { nodeLookup } = store.getState();
    const caught = [...nodeLookup.values()].filter((n) => n.selected);
    if (caught.length === 0) {
      pane.style.removeProperty('--slide-frame');
      return;
    }
    const { x, y } = getNodesBounds(caught, { nodeLookup });
    pane.style.setProperty('--slide-frame', `${stands(on)} translate(${x}px, ${y}px)`);
  };

  /** The pane over the window again, the drawing in it where the view is. */
  const start = (at: Transform): boolean => {
    const { width, height } = store.getState();
    const room = slideRoom(width, height, ratio());
    if (!room) return false;
    anchor = { at, room };
    // Said on both: the stylesheet has them not inherited, or every device
    // and link would be styled again for them.
    for (const el of [pane, drawing]) {
      el.style.setProperty('--slide-x', `${room.x}px`);
      el.style.setProperty('--slide-y', `${room.y}px`);
    }
    drawing.style.setProperty('--slide-at', stands(anchor));
    placeFrame(anchor);
    pane.style.transform = 'translate(0px, 0px)';
    flow.setAttribute('data-slid', '');
    return true;
  };

  const unsubscribe = store.subscribe(({ transform, nodes, userSelectionActive }, { transform: was, nodes: before }) => {
    // The end of a scroll is told a moment late, and a selection box may
    // have been begun by then.
    if (userSelectionActive) {
      stop();
      return;
    }
    if (anchor && nodes !== before) placeFrame(anchor);
    if (transform === was || (transform[0] === was[0] && transform[1] === was[1] && transform[2] === was[2])) return;
    if (!HELD.some((mark) => flow.hasAttribute(mark))) return;
    if (transform[2] !== was[2]) {
      stop();
      return;
    }
    steps++;
    if (!anchor) {
      if (flow.getAttribute('data-moving') !== 'wheel' || steps >= WHEEL_STEPS) start(transform);
      return;
    }
    const by = slideTo(anchor, transform, ratio());
    if (by) pane.style.transform = `translate(${by.x}px, ${by.y}px)`;
    else if (!start(transform)) stop();
  });
  const watch = new MutationObserver(() => {
    if (!HELD.some((mark) => flow.hasAttribute(mark))) stop();
  });
  watch.observe(flow, { attributes: true, attributeFilter: [...HELD] });
  return () => {
    unsubscribe();
    watch.disconnect();
    stop();
  };
}
