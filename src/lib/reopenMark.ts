/**
 * The mark a page leaves when it opens a project again after starting over.
 *
 * A project whose drawing ends the page's process would be opened again by
 * the page that starts next, end that one too, and keep the window starting
 * over. So a page that opens a project again says so here, in the window's
 * storage, which the next page finds as this one left it; and a page that
 * starts within `AGAIN_MS` of that mark does not open the project a second
 * time.
 *
 * The mark stands for one thing only: this project was opened again a
 * moment ago and the page has not been heard from since. Everything that
 * shows otherwise takes it away: a page that leaves on purpose, a project
 * closed by hand, a start with no project open.
 */

/** How long after a project was opened again a page that goes once more
 *  is left on the start screen. */
export const AGAIN_MS = 60_000;
const LAST_REOPEN = 'corelens.pageRestart.lastReopen';

/** Forgets the last reopening. */
export function forgetReopening(): void {
  try {
    localStorage.removeItem(LAST_REOPEN);
  } catch {
    // No storage: nothing was kept.
  }
}

/** Whether this project was opened again by a page that started less than
 *  `AGAIN_MS` ago and then ended without leaving; records this reopening
 *  otherwise. */
export function reopenedLately(id: string): boolean {
  try {
    const last = JSON.parse(localStorage.getItem(LAST_REOPEN) ?? 'null') as { id?: string; at?: number } | null;
    const now = Date.now();
    if (last?.id === id && typeof last.at === 'number' && now - last.at >= 0 && now - last.at < AGAIN_MS) {
      localStorage.removeItem(LAST_REOPEN);
      return true;
    }
    localStorage.setItem(LAST_REOPEN, JSON.stringify({ id, at: now }));
    // A page left on purpose (reloaded, closed) says so as it goes; one
    // whose process ended says nothing, and only that one is held back.
    if (typeof window !== 'undefined') window.addEventListener('pagehide', forgetReopening, { once: true });
  } catch {
    // No storage: nothing to go by, and the project is opened again.
  }
  return false;
}
