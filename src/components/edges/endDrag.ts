/**
 * Moving one end of a link: where it lands while it is dragged, what the
 * document learns when it is let go, and a way for the ring band of a
 * device to take hold of an end of a link that is not selected.
 *
 * Each drawn link registers the function that starts a drag of its ends;
 * the band calls it for the end under the pointer, so the end moves exactly
 * as it does from its own grip.
 */
import { create } from 'zustand';

import { useStore, type TopoNode } from '../../state/store';
import { activePage } from '../../lib/pages';
import { isZone } from '../../lib/zones';
import { type Pt, type Shape, outlineAnchor } from '../../lib/linkLayout';
import { endTargetAt, type EndTarget } from '../../lib/ringHit';

export type EndWhich = 'source' | 'target';
/** What a pointer press carries that a drag needs. */
export interface PressLike {
  button: number;
  clientX: number;
  clientY: number;
  stopPropagation(): void;
  preventDefault(): void;
}
type Starter = (which: EndWhich, e: PressLike) => void;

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
export function beginEndDrag(edgeId: string, which: EndWhich, e: PressLike): boolean {
  const start = starters.get(edgeId);
  if (!start) return false;
  start(which, e);
  return true;
}

/** A link gesture under way: a new link being drawn or an end being moved.
 *  The ring bands follow the pointer while one is. */
export const useLinkGesture = create<{ active: boolean; set: (active: boolean) => void }>((set) => ({
  active: false,
  set: (active) => set({ active }),
}));

/** Where a dragged end is, and what it has snapped to. */
export interface EndDragState {
  which: EndWhich;
  x: number;
  y: number;
  side?: EndTarget['end']['side'];
  n?: Pt;
  snapTo?: string;
  anchor?: { x: number; y: number };
  port?: { k: number; name: string };
  near?: string;
}

/** The end of a link dragged to `f`: snapped to what is under it, or, off
 *  every device, of its own device, or free. */
export function endDragAt(
  which: EndWhich,
  ownId: string,
  f: Pt,
  zoom: number,
  shapeOf: (n: TopoNode) => Shape,
): EndDragState {
  const nodes = activePage(useStore.getState().doc).nodes;
  const snap = endTargetAt(nodes, f, { zoom, shapeOf: shapeOf as never, own: ownId });
  return snap
    ? { which, x: snap.at.x, y: snap.at.y, side: snap.end.side, n: snap.end.n, snapTo: snap.nodeId, anchor: snap.anchor, port: snap.port }
    : { which, x: f.x, y: f.y };
}

/**
 * What the document learns when an end is let go. Released over a different
 * device, that end moves there; over the link's own other end it stays put
 * rather than looping back; anywhere else it slides round its own device to
 * the bearing it was let go at, saved as the point of the box's edge on that
 * bearing.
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
