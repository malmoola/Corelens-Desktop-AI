/**
 * Where devices are while a drag is in flight.
 *
 * Dragging used to write every frame's position into the project document.
 * Every device, link and panel subscribed to the document then re-ran its
 * selectors — some twenty thousand of them at a thousand devices — to learn
 * that one device had moved, and dragging ran at a handful of frames a second.
 *
 * So positions in flight live here instead, and the document is written once,
 * on release, exactly as the last frame of a drag always was (groups and
 * sections carried by the total movement, as `moveGroups` does). Only what
 * moved is published, so a link reads its two ends from here and re-renders
 * only when one of them is moving.
 *
 * The alignment guides a held device is lined up by are here too: they
 * change as the device moves, and only the guides themselves are drawn
 * again when they do.
 */
import { create } from 'zustand';

import type { Guide } from '../lib/alignment';
import type { TopoNode } from './store';

interface DragOverlay {
  /** The devices that have moved in the drag under way, and the folded
   *  groups' boxes carried with them, by id; null when no drag is in
   *  flight. */
  moved: Map<string, TopoNode> | null;
  publish: (moved: Map<string, TopoNode> | null) => void;
  /** The alignment guides drawn for the device being dragged. */
  guides: readonly Guide[];
  /** Sets the guides, keeping the list already drawn when the new one draws
   *  the same lines (as most frames of a drag do, with none). */
  showGuides: (guides: readonly Guide[]) => void;
}

/** Two lists of guides that draw the same lines. */
export function sameGuides(a: readonly Guide[], b: readonly Guide[]): boolean {
  return (
    a.length === b.length &&
    a.every((g, i) => {
      const h = b[i]!;
      return g.orientation === h.orientation && g.at === h.at && g.from === h.from && g.to === h.to;
    })
  );
}

const NO_GUIDES: readonly Guide[] = [];

export const useDragOverlay = create<DragOverlay>((set, get) => ({
  moved: null,
  publish: (moved) => set({ moved }),
  guides: NO_GUIDES,
  showGuides: (guides) => {
    if (sameGuides(get().guides, guides)) return;
    set({ guides: guides.length === 0 ? NO_GUIDES : guides });
  },
}));
