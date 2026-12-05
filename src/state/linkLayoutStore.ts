/**
 * The page's link layout, where each link can read its own part of it.
 *
 * The layout is worked out once for the whole page (`layoutLinks`), because
 * where a link attaches depends on the other links at the same device. A link
 * reading the whole result would re-render whenever any link moved; so the
 * result is kept here, a link subscribes to its own entry, and an entry that
 * did not change keeps the object it had — moving one device re-renders the
 * links at it and their neighbours, and nothing else.
 */
import { useSyncExternalStore } from 'react';

import { type LinkLayout, sameLayout } from '../lib/linkLayout';
import type { LabelShift } from '../lib/linkLabels';

let current = new Map<string, LinkLayout>();
/** Bumped each time the links are told the layout changed. */
let version = 0;
let changed = false;
const listeners = new Set<() => void>();

/** Replaces the layout. Entries equal to the ones before keep their identity.
 *  Subscribers hear on `notifyLinkLayout`, so this is safe to call while
 *  rendering — which is when the canvas has the page in hand. */
export function setLinkLayout(next: Map<string, LinkLayout>): void {
  if (next.size !== current.size) changed = true;
  for (const [id, lay] of next) {
    const was = current.get(id);
    if (sameLayout(was, lay)) next.set(id, was!);
    else changed = true;
  }
  current = next;
}

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

/** How far each link's label is written from where it would have been, so
 *  that it lies on nothing it should keep off. Only the labels that move. */
let shifts = new Map<string, LabelShift>();
const NO_SHIFT: LabelShift = { dx: 0, dy: 0 };

/** Replaces the labels' shifts; like the layout, safe while rendering. */
export function setLabelShifts(next: Map<string, LabelShift>): void {
  if (next.size !== shifts.size) changed = true;
  for (const [id, d] of next) {
    const was = shifts.get(id);
    // An equal shift keeps the object it had, so its link does not draw again.
    if (was && was.dx === d.dx && was.dy === d.dy) next.set(id, was);
    else changed = true;
  }
  shifts = next;
}

/** A link's own shift: it hears of the page's, and draws again only when
 *  its own number changed. */
export function useLabelShift(id: string): LabelShift {
  return useSyncExternalStore(subscribe, () => shifts.get(id) ?? NO_SHIFT, () => shifts.get(id) ?? NO_SHIFT);
}

/** Tells the links whose entry changed. Called after the canvas commits. */
export function notifyLinkLayout(): void {
  if (!changed) return;
  changed = false;
  version += 1;
  for (const l of listeners) l();
}

export function linkLayoutOf(id: string): LinkLayout | undefined {
  return current.get(id);
}

export function useLinkLayout(id: string): LinkLayout | undefined {
  return useSyncExternalStore(subscribe, () => current.get(id), () => current.get(id));
}

/** The layout's version, for something that reads several links' entries
 *  and draws again when any of them changes. */
export function useLinkLayoutVersion(): number {
  return useSyncExternalStore(subscribe, () => version, () => version);
}

/** Test seam: module state would otherwise leak between cases. */
export function resetLinkLayout(): void {
  current = new Map();
  shifts = new Map();
  changed = false;
}
