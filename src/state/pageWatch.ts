/**
 * The page keeping its note up to date (see `lib/pageNote`).
 *
 * Written when a project is opened, when the page in front or monitoring
 * changes, and otherwise every `EVERY_MS` while a project is open: a few
 * numbers into the window's storage, in place of the ones before. What the
 * page last did is only remembered between writes, so an edit costs a
 * comparison and nothing more.
 */
import { forgetPageNote, keepPageNote, scriptMemoryMb, type PageState } from '../lib/pageNote';
import { useStore } from './store';
import { isDevice } from '../lib/deviceKind';

type Store = ReturnType<typeof useStore.getState>;

/** How often the note is written while nothing of weight happens. */
export const EVERY_MS = 20_000;

/** How much the page holds and what it has running, counted from the store. */
export function pageState(s: Pick<Store, 'doc' | 'session' | 'jobs' | 'sshSessions'>): PageState {
  let devices = 0;
  let links = 0;
  let inFront = 0;
  for (const page of s.doc.pages) {
    for (const n of page.nodes) if (isDevice(n)) devices += 1;
    links += page.edges.length;
    if (page.id === s.doc.activePageId) inFront = page.nodes.length + page.edges.length;
  }
  return {
    devices,
    links,
    pages: s.doc.pages.length,
    inFront,
    monitoring: s.session.state !== 'stopped',
    jobs: s.jobs.filter((j) => j.state === 'running').length,
    shells: s.sshSessions.filter((x) => x.status === 'open').length,
    heapMb: scriptMemoryMb(),
  };
}

/**
 * What the page did, from one state of the store to the next, in a word of
 * the page's own; null where nothing of weight changed. `write` says the
 * note is worth writing at once rather than at the next turn of the clock.
 */
export function whatChanged(
  was: Pick<Store, 'meta' | 'doc' | 'session' | 'jobs' | 'past'>,
  now: Pick<Store, 'meta' | 'doc' | 'session' | 'jobs' | 'past'>,
): { action: string; write: boolean } | null {
  if (now.meta?.id !== was.meta?.id) return { action: now.meta ? 'project-opened' : 'project-closed', write: true };
  if (!now.meta) return null;
  if (now.doc.activePageId !== was.doc.activePageId) return { action: 'page-switch', write: true };
  const on = now.session.state !== 'stopped';
  if (on !== (was.session.state !== 'stopped')) return { action: on ? 'monitoring-started' : 'monitoring-stopped', write: true };
  if (now.jobs.length > was.jobs.length) return { action: 'job-started', write: true };
  if (now.past !== was.past) return { action: now.past.length < was.past.length ? 'undo' : 'edit', write: false };
  return null;
}

let watching = false;

/** Starts keeping the note: once per window, however often this is called. */
export function watchPage(): void {
  if (watching || typeof window === 'undefined') return;
  watching = true;
  const started = Date.now();
  let lastAction = '';
  let lastActionAt = started;
  const write = () => {
    const s = useStore.getState();
    // No project open: nothing a page that starts next would come back to.
    if (!s.meta) return forgetPageNote();
    keepPageNote({ at: Date.now(), started, ...pageState(s), lastAction, lastActionAt });
  };
  useStore.subscribe((now, was) => {
    const did = whatChanged(was, now);
    if (!did) return;
    lastAction = did.action;
    lastActionAt = Date.now();
    if (did.write) write();
  });
  window.setInterval(write, EVERY_MS);
  // A page that leaves on purpose (reloaded, closed) was not ended.
  window.addEventListener('pagehide', forgetPageNote);
  write();
}
