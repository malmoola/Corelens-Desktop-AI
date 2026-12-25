/**
 * Moving one end of a link: where it lands while it is dragged, what the
 * document learns when it is let go, and a way for the ring band of a
 * device to take hold of an end of a link that is not selected.
 *
 * Each drawn link registers the function that starts a drag of its ends;
 * the band calls it for the end under the pointer, so the end moves as it
 * does from its own handle, round its device. Only round its device: a
 * drag from a device's ring to another device is how a link is drawn, and
 * where a link already ends is where the next one is drawn from, so an end
 * taken through the ring and dragged away is given up for a new link
 * (`leaves`). Taken on to another device there, the link that was drawn
 * first was moved to it and no second one made. A link's own handles, shown
 * when it is selected, move its end to another device.
 */
import { create } from 'zustand';

import { useStore, type TopoNode } from '../../state/store';
import { activePage } from '../../lib/pages';
import { isZone } from '../../lib/zones';
import { type Pt, type Shape, outlineAnchor } from '../../lib/linkLayout';
import { bodyAt, endTargetAt, facingSides, inMiddle, isSectionNode, outlineDistance, portSideFor, sideMiddle, type EndTarget, type HitNode } from '../../lib/ringHit';
import type { LinkData } from '../../types/domain';

export type EndWhich = 'source' | 'target';
/** What a pointer press carries that a drag needs. */
export interface PressLike {
  button: number;
  clientX: number;
  clientY: number;
  stopPropagation(): void;
  preventDefault(): void;
}
/** How an end is taken hold of. */
export interface EndDragOptions {
  /** Taken through its device's ring and not by its own handle: the end is
   *  moved round that device and no further. Called once, with the drag
   *  given up and the end back where it was, when the pointer leaves the
   *  device. */
  leaves?: (ev: PointerEvent) => void;
}
type Starter = (which: EndWhich, e: PressLike, opts?: EndDragOptions) => void;

const starters = new Map<string, Starter>();

/** A link's drag starter, kept while it is drawn. Returns the release. */
export function registerEndDrag(edgeId: string, start: Starter): () => void {
  starters.set(edgeId, start);
  return () => {
    if (starters.get(edgeId) === start) starters.delete(edgeId);
  };
}

/** Starts dragging one end of a drawn link, as its own grip would. False when
 *  the link is not drawn. */
export function beginEndDrag(edgeId: string, which: EndWhich, e: PressLike, opts?: EndDragOptions): boolean {
  const start = starters.get(edgeId);
  if (!start) return false;
  start(which, e, opts);
  return true;
}

/** A link gesture under way: a new link being drawn or an end being moved.
 *  The ring bands follow the pointer while one is. */
export const useLinkGesture = create<{ active: boolean; set: (active: boolean) => void }>((set) => ({
  active: false,
  set: (active) => set({ active }),
}));

/** The object painted at a point of the window, by its id: a device's name
 *  and badges belong to it though they lie outside its outline, so an end
 *  let go on a name is let go on that device. */
export function drawnUnder(x: number, y: number): string | null {
  if (typeof document === 'undefined' || !document.elementsFromPoint) return null;
  for (const el of document.elementsFromPoint(x, y)) {
    const node = el.closest('.react-flow__node');
    if (node) return node.getAttribute('data-id');
  }
  return null;
}

/** What is written under a glyph: its name, and the lines below it. */
const WRITTEN = '.cv-glyph-label, .cv-node-links, .cv-glyph-addr, .cv-glyph-status, .cv-node-maint';

/** The device whose name, address or status is painted at a point of the
 *  window, by its id. They hang right under a device's ring, zoomed out all
 *  of them within reach of it, and are no point of it: an end let go on one
 *  is let go on the device. The lines under the name let the pointer through
 *  to what is behind them, except while a link is drawn or an end is moved
 *  (`data-linking`, in the stylesheet). */
export function nameUnder(x: number, y: number): string | null {
  if (typeof document === 'undefined' || !document.elementsFromPoint) return null;
  for (const el of document.elementsFromPoint(x, y)) {
    const node = el.closest('.react-flow__node');
    if (node) return el.closest(WRITTEN) ? node.getAttribute('data-id') : null;
  }
  return null;
}

/** Where a dragged end is, and what it has snapped to. */
export interface EndDragState {
  which: EndWhich;
  x: number;
  y: number;
  /** Where the pointer is: the end itself may be drawn elsewhere. */
  pointer?: Pt;
  side?: EndTarget['end']['side'];
  n?: Pt;
  /** The device the end is on. With no `anchor`, the end goes to that
   *  device and is left for the layout to place. */
  snapTo?: string;
  anchor?: { x: number; y: number };
  port?: { k: number; name: string };
  near?: string;
}

/**
 * The end of a link dragged to `f`: snapped to the port, ring or connection
 * point under it; on the middle of a device, its own as well as another, or
 * on another's name (`named`, or `under`, what is painted at the pointer),
 * shown where the layout will put it, on the side facing the link's other
 * end; or, off every device, free. The ports of another device answer on
 * the side facing the link's other end alone.
 */
export function endDragAt(opts: {
  which: EndWhich;
  ownId: string;
  /** The device at the link's other end. */
  otherId: string;
  f: Pt;
  zoom: number;
  shapeOf: (n: TopoNode) => Shape;
  under?: string | null;
  /** The device whose name is painted at the pointer. */
  named?: string | null;
  /** The ids drawn on the canvas: something not on show catches no end. */
  drawn?: ReadonlySet<string>;
}): EndDragState {
  const { which, ownId, otherId, f, zoom, shapeOf } = opts;
  const all = activePage(useStore.getState().doc).nodes;
  const nodes = opts.drawn ? all.filter((n) => opts.drawn!.has(n.id)) : all;
  const other = nodes.find((n) => n.id === otherId);
  // On another device's name: that device, and not the ring just over it.
  const byName = opts.named && opts.named !== ownId && opts.named !== otherId ? nodes.find((n) => n.id === opts.named) : undefined;
  const portSide = (n: HitNode) => (n.id === ownId ? null : portSideFor(n, shapeOf(n as TopoNode), false, f, other && shapeOf(other)));
  const snap = byName ? null : endTargetAt(nodes, f, { zoom, shapeOf: shapeOf as never, own: ownId, portSide });
  if (snap) return { which, x: snap.at.x, y: snap.at.y, pointer: f, side: snap.end.side, n: snap.end.n, snapTo: snap.nodeId, anchor: snap.anchor, port: snap.port };
  const painted = opts.under ? nodes.find((n) => n.id === opts.under && !isSectionNode(n as HitNode)) : undefined;
  const over = byName ?? (bodyAt(nodes as readonly HitNode[], f, shapeOf as never) as TopoNode | undefined) ?? painted;
  // Its own device counts in its middle only: nearer its outline the end is
  // sliding round it, and stays at the bearing it is let go at.
  if (over && other && over.id !== otherId && (over.id !== ownId || inMiddle(shapeOf(over), f))) {
    const shape = shapeOf(over);
    const sides = which === 'source' ? facingSides(shape, shapeOf(other)) : facingSides(shapeOf(other), shape);
    const end = sideMiddle(shape, which === 'source' ? sides.source : sides.target);
    return { which, x: end.x, y: end.y, pointer: f, side: end.side, n: end.n, snapTo: over.id };
  }
  return { which, x: f.x, y: f.y, pointer: f };
}

/** How far from its device, on screen, an end taken through the ring may
 *  stray and still be sliding round it. */
const SLIDE_REACH = 24;

/**
 * Whether an end taken hold of through its device's ring has been taken
 * away from the device: on to another one, or further off than an end slid
 * round it strays.
 */
export function leftOwnDevice(at: EndDragState, own: Shape, f: Pt, zoom: number, ownId: string): boolean {
  if (at.snapTo && at.snapTo !== ownId) return true;
  return outlineDistance(own, f) > SLIDE_REACH / Math.max(0.1, zoom);
}

/**
 * Hands one end of a link back to the layout, as one step: the point it was
 * placed at goes, and with the last placed end the hold on the sides the
 * link was drawn from. False, and no step taken, when the end was the
 * layout's already.
 */
export function releaseEnd(edgeId: string, which: EndWhich): boolean {
  const store = useStore.getState();
  const data = activePage(store.doc).edges.find((e) => e.id === edgeId)?.data as LinkData | undefined;
  if (!data) return false;
  const placed = which === 'source' ? data.sourceAnchor : data.targetAnchor;
  const other = which === 'source' ? data.targetAnchor : data.sourceAnchor;
  if (!placed && Boolean(data.pinnedSides) === Boolean(other)) return false;
  store.commit();
  store.updateEdgeData(edgeId, which === 'source'
    ? { sourceAnchor: undefined, pinnedSides: other ? true : undefined }
    : { targetAnchor: undefined, pinnedSides: other ? true : undefined });
  return true;
}

/**
 * What the document learns when an end is let go. Released over a different
 * device, that end moves there; over the link's own other end it stays put
 * rather than looping back; on the middle of its own device it is left to
 * the layout, as on the middle of any other; anywhere else it slides round
 * its own device to the bearing it was let go at, saved as the point of the
 * box's edge on that bearing.
 */
export function dropEnd(opts: {
  edgeId: string;
  which: EndWhich;
  source: string;
  target: string;
  final: EndDragState;
  /** The ids drawn on the canvas: something not on show still has a place. */
  drawn: ReadonlySet<string>;
  shapeOf: (n: TopoNode) => Shape;
}): void {
  const { edgeId: id, which, source, target, final, drawn, shapeOf } = opts;
  const nodeId = which === 'source' ? source : target;
  const otherId = which === 'source' ? target : source;
  const page = activePage(useStore.getState().doc);
  // A line that is not one of the page's links (a fold of parallel links,
  // drawn for them) has no end to move: nothing is changed, and no step is
  // taken that would wipe what Redo holds.
  if (!page.edges.some((e) => e.id === id)) return;
  const pageNodes = page.nodes;
  // The device the end snapped to is the one it was let go on, whatever
  // else lies under the pointer; snapped to its own device, it stays and
  // slides round it. A section comes before the devices standing in it, so
  // the first box holding the pointer is not taken.
  let over: TopoNode | undefined;
  if (final.snapTo) {
    over = final.snapTo === nodeId ? undefined : pageNodes.find((node) => node.id === final.snapTo);
  } else {
    // Not snapped to anything: the topmost thing drawn under the pointer.
    // Never a section, which is joined at its edge, where an end snaps to it.
    over = [...pageNodes].reverse().find((node) => {
      if (node.id === nodeId || !drawn.has(node.id) || isZone(node)) return false;
      const b = shapeOf(node);
      return final.x >= b.x && final.x <= b.x + b.w && final.y >= b.y && final.y <= b.y + b.h;
    });
  }
  if (over) {
    if (over.id !== otherId) {
      const store = useStore.getState();
      store.reconnectEdge(id, which, over.id, final.snapTo === over.id ? final.anchor : undefined);
      // Dropped on a port, the end takes the port's name.
      if (final.snapTo === over.id && final.port) {
        store.updateEdgeData(id, which === 'source' ? { sourcePortLabel: final.port.name } : { targetPortLabel: final.port.name });
      }
    }
    return;
  }
  const n = pageNodes.find((node) => node.id === nodeId);
  if (!n) return;
  // On the middle of its own device no point was chosen: the end is the
  // layout's again. A bearing read from there pinned it to whichever side
  // the pointer happened to be nearer, often the far one.
  if (final.snapTo === nodeId && !final.anchor) {
    releaseEnd(id, which);
    return;
  }
  const shape = shapeOf(n);
  const a = final.snapTo === nodeId && final.anchor ? final.anchor : outlineAnchor(shape, { x: final.x, y: final.y });
  const store = useStore.getState();
  store.commit();
  // Slid onto one of its own ports, the end takes that name too.
  const named = final.snapTo === nodeId && final.port ? final.port.name : undefined;
  store.updateEdgeData(
    id,
    which === 'source'
      ? { sourceAnchor: a, pinnedSides: true, ...(named ? { sourcePortLabel: named } : {}) }
      : { targetAnchor: a, pinnedSides: true, ...(named ? { targetPortLabel: named } : {}) },
  );
}
