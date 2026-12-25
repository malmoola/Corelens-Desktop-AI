/**
 * What a page notes about itself while it works, for the log to say after
 * its process has been ended.
 *
 * When the system ends the process that draws the window, the page is gone
 * before it can say anything, and the backend, which writes the log, never
 * knew how much the page was drawing. So a page with a project open keeps a
 * few numbers in the window's storage as it goes: how long it has been up,
 * how much the project holds, what is running, the last thing of weight it
 * did, and the memory its scripts hold where the engine tells a page that.
 * The page that starts after it finds the note as it was left and hands it
 * to the log.
 *
 * Numbers and one word of the page's own. Nothing of the project's text is
 * in it, it never leaves this computer, and a page that leaves on purpose
 * takes it away.
 */

const KEY = 'corelens.pageRestart.note';

/** A note older than this is from another day's work and says nothing of
 *  the page that has just ended. */
export const NOTE_STALE_MS = 24 * 3600_000;

/** How much the page holds and what it has running. */
export interface PageState {
  /** Devices across the project's pages. */
  devices: number;
  links: number;
  pages: number;
  /** Objects of any kind on the page in front. */
  inFront: number;
  monitoring: boolean;
  jobs: number;
  shells: number;
  /** Megabytes the page's scripts hold; null where the engine does not say. */
  heapMb: number | null;
}

/** The note as it is kept: the state, and when. Times are the clock's. */
export interface KeptNote extends PageState {
  /** When the note was written. */
  at: number;
  /** When the page that wrote it started. */
  started: number;
  /** The last thing of weight the page did, in a word of the page's own. */
  lastAction: string;
  lastActionAt: number;
}

/** The note as the log is handed it: `PageNote` in `src-tauri/src/applog.rs`. */
export interface PageNote extends PageState {
  ageSeconds: number;
  upSeconds: number;
  lastAction: string;
  lastActionSeconds: number;
}

/** A count as the backend reads one: a whole number, never negative. */
const count = (n: unknown): number => (typeof n === 'number' && Number.isFinite(n) && n > 0 ? Math.min(Math.floor(n), 4_000_000_000) : 0);
const seconds = (ms: number): number => count(ms / 1000);

/** Megabytes the page's scripts hold, where the engine tells a page: the
 *  engines built on Chromium do, WebKit does not. */
export function scriptMemoryMb(): number | null {
  const memory = (globalThis.performance as { memory?: { usedJSHeapSize?: unknown } } | undefined)?.memory;
  const bytes = memory?.usedJSHeapSize;
  return typeof bytes === 'number' && Number.isFinite(bytes) && bytes > 0 ? Math.round(bytes / 1048576) : null;
}

/** Keeps the note, in place of the one before. */
export function keepPageNote(note: KeptNote): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(note));
  } catch {
    // No storage, or no room in it: the log says less.
  }
}

/** Takes the note away: the page is leaving on purpose, or has no project
 *  open. */
export function forgetPageNote(): void {
  try {
    localStorage.removeItem(KEY);
  } catch {
    // No storage: nothing was kept.
  }
}

/**
 * The note the page before left, as the log is handed it, and taken away as
 * it is read so it is handed over once. Null where none was left, where it
 * cannot be read, or where it is too old to be about the page that ended.
 */
export function takePageNote(now: number = Date.now()): PageNote | null {
  let text: string | null;
  try {
    text = localStorage.getItem(KEY);
    localStorage.removeItem(KEY);
  } catch {
    return null;
  }
  if (!text) return null;
  let kept: Partial<KeptNote> | null;
  try {
    kept = JSON.parse(text) as Partial<KeptNote> | null;
  } catch {
    return null;
  }
  if (!kept || typeof kept !== 'object' || typeof kept.at !== 'number' || typeof kept.started !== 'number') return null;
  const age = now - kept.at;
  if (!(age >= 0) || age > NOTE_STALE_MS) return null;
  const actionAt = typeof kept.lastActionAt === 'number' ? kept.lastActionAt : kept.at;
  return {
    ageSeconds: seconds(age),
    upSeconds: seconds(kept.at - kept.started),
    devices: count(kept.devices),
    links: count(kept.links),
    pages: count(kept.pages),
    inFront: count(kept.inFront),
    monitoring: kept.monitoring === true,
    jobs: count(kept.jobs),
    shells: count(kept.shells),
    // The page's own word, and only what such a word is made of.
    lastAction: typeof kept.lastAction === 'string' ? kept.lastAction.replace(/[^a-z0-9-]/g, '').slice(0, 24) : '',
    lastActionSeconds: seconds(kept.at - actionAt),
    heapMb: typeof kept.heapMb === 'number' && kept.heapMb > 0 ? count(kept.heapMb) : null,
  };
}
