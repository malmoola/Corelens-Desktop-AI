/**
 * Keeping what each project's card says of it (see `lib/projectSummary`).
 *
 * A save writes the line too, but a project need not be saved to be opened,
 * looked at and closed. Its devices and pages are counted when it opens,
 * however it came to be open: made here, from a sample, a file, the shared
 * folder or the list. What its checks say is taken while they run, and as
 * they stop, from the state before the stop cleared it: closing a project
 * stops its checks first, and what was read after that was no answer at all.
 */
import { nodeStatus } from '../health/evaluate';
import { rememberSummary, rememberUnchecked, summarise } from '../lib/projectSummary';
import type { DeviceNodeData } from '../types/domain';
import { probesOf, useStore } from './store';

type Store = ReturnType<typeof useStore.getState>;

/** How often the line is written while checks run: a window that is closed,
 *  or ends, with them running leaves what they said a moment before. */
export const EVERY_MS = 20_000;

/** The open project's line, from its checks as they stand in `s`. */
function remember(s: Pick<Store, 'meta' | 'doc' | 'runtime'>): void {
  if (!s.meta) return;
  const out = new Set<string>();
  for (const page of s.doc.pages) for (const n of page.nodes) if ((n.data as DeviceNodeData).maintenance) out.add(n.id);
  rememberSummary(s.meta.id, summarise(s.doc, (id) => nodeStatus(probesOf(s.doc.probes, id), s.runtime, out.has(id))));
}

/** Starts keeping the lines. Returns what stops it. */
export function watchProjectCards(): () => void {
  const unsubscribe = useStore.subscribe((s, was) => {
    if (was.session.state === 'running' && s.session.state !== 'running') remember(was);
    if (s.meta && s.meta.id !== was.meta?.id) rememberUnchecked(s.meta.id, s.doc);
  });
  const timer = setInterval(() => {
    const s = useStore.getState();
    if (s.session.state === 'running') remember(s);
  }, EVERY_MS);
  return () => {
    unsubscribe();
    clearInterval(timer);
  };
}
