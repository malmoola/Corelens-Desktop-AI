/**
 * A page that starts again comes back in the project it was in.
 *
 * The system can end the process that draws the window (one that crashes,
 * or takes more memory than it allows), and the page is then loaded afresh.
 * A fresh page knows of no project, so it used to come up on the start
 * screen: to the person, the application had thrown them out of their work.
 * The backend outlives the page and still knows which project the window
 * had open, so a page that starts asks it, and opens that project again.
 *
 * What the page before had running reported to that page and to nothing
 * else: its monitoring, its jobs, its terminal sessions. They are stopped
 * rather than left running unseen, and the status line says so. Work not
 * saved when the page went is in the recovery slot where one was written,
 * and is offered back by the project's opening as after any session that
 * ended badly.
 */
import { create } from 'zustand';

import { t } from '../i18n';
import { ipc, isDesktop, projectOpenInBackend, setCurrentProject } from '../lib/ipc';
import { useStore } from './store';

/**
 * How far a page that has just started has got with this: still asking the
 * backend, opening the project it named, or done with it (the start screen
 * or the project is what to draw). Kept outside any component, so one that
 * is drawn again reads where things stand rather than starting over. In a
 * browser there is no backend to ask.
 */
export const usePageRestart = create<{ phase: 'asking' | 'opening' | 'done' }>(() => ({ phase: isDesktop ? 'asking' : 'done' }));

let asked = false;

/** Asks the backend and reopens what it names: once per window, however
 *  often this is called. */
export function reopenOncePerWindow(): void {
  if (asked) return;
  asked = true;
  void reopenAfterRestart(() => usePageRestart.setState({ phase: 'opening' })).finally(() => usePageRestart.setState({ phase: 'done' }));
}

/** How long the backend is given to say which project is open. It answers
 *  at once; one that never does must not leave the window with nothing
 *  drawn in it. */
export const ANSWER_MS = 5000;

/** `asked`, or `otherwise` if it has not answered within `ms`. */
function within<T>(asked: Promise<T>, ms: number, otherwise: T): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const late = setTimeout(() => resolve(otherwise), ms);
    asked.then(resolve, reject).finally(() => clearTimeout(late));
  });
}

/** How long after a project was opened again a page that goes once more
 *  is left on the start screen. */
export const AGAIN_MS = 60_000;
const LAST_REOPEN = 'corelens.pageRestart.lastReopen';

/** Whether this project was opened again by a page that started less than
 *  `AGAIN_MS` ago and then ended without leaving; records this reopening
 *  otherwise. Kept in the window's storage, which a page that starts again
 *  finds as the last one left it. */
function reopenedLately(id: string): boolean {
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
    if (typeof window !== 'undefined') window.addEventListener('pagehide', () => localStorage.removeItem(LAST_REOPEN), { once: true });
  } catch {
    // No storage: nothing to go by, and the project is opened again.
  }
  return false;
}

/** What was stopped with the page that went. */
export interface StoppedWithThePage {
  monitoring: boolean;
  jobs: number;
  shells: number;
}

/** The status line of a project opened again after the page started over. */
export function restartMessage(stopped: StoppedWithThePage, unsaved: boolean): string {
  const what = [
    stopped.monitoring ? t('pageRestart.monitoring') : null,
    stopped.jobs > 0 ? t('pageRestart.jobs', { count: stopped.jobs }) : null,
    stopped.shells > 0 ? t('pageRestart.shells', { count: stopped.shells }) : null,
  ].filter((x): x is string => x !== null);
  return [
    t('pageRestart.reopened'),
    unsaved ? t('pageRestart.unsaved') : null,
    what.length ? t('pageRestart.stopped', { what: what.join(', ') }) : null,
  ].filter((x): x is string => x !== null).join(' ');
}

/**
 * Asks the backend whether this window had a project open and, if it had,
 * opens it again. Resolves to whether a project is open afterwards. Never
 * rejects: whatever fails, the page is left on a screen that works, with
 * the reason in the status line.
 *
 * `found` is told as soon as the backend has named a project, before the
 * opening begins, so the caller can keep the start screen out of the way
 * meanwhile.
 */
export async function reopenAfterRestart(found?: () => void): Promise<boolean> {
  const id = await within(projectOpenInBackend(), ANSWER_MS, null).catch(() => null);
  if (!id) return false;
  // A page that went again within a minute of opening it is not sent back
  // into it: a project whose drawing ends the page would otherwise keep the
  // window starting over. It stays on the start screen, from where the
  // project can be opened by hand.
  if (reopenedLately(id)) {
    await setCurrentProject(null).catch(() => undefined);
    useStore.getState().setStatusMessage(t('pageRestart.notAgain'));
    return false;
  }
  found?.();
  const store = useStore.getState;
  try {
    // What the page before left running. Counted before the project is
    // opened, which ends the jobs by itself.
    const [session, jobs] = await Promise.all([
      ipc.sessionStatus().catch(() => null),
      ipc.listJobs().catch(() => []),
    ]);
    const monitoring = session !== null && session.state !== 'stopped';
    if (monitoring) await ipc.stopValidation().catch(() => undefined);
    const shells = await ipc.sshCloseAll().catch(() => 0);
    // A dock moved into a window of its own belonged to that page too.
    await ipc.closeDockWindows().catch(() => undefined);
    const stopped: StoppedWithThePage = {
      monitoring,
      jobs: Array.isArray(jobs) ? jobs.filter((j) => j?.state === 'running').length : 0,
      shells: typeof shells === 'number' ? shells : 0,
    };
    // The projects, their folders and workspaces, as the start screen has
    // them before a project is opened from it. Not the settings: until the
    // project is opened here the backend answers for that project alone,
    // and the opening reads them itself.
    // A list that cannot be read does not keep the project shut.
    await store().refreshProjects().catch(() => undefined);
    const before = store().statusMessage;
    await store().openProject(id);
    const now = store();
    // Not there any more, or its opening was refused: `openProject` has
    // said why, and the backend has been told no project is open.
    if (now.meta?.id !== id) return now.meta !== null;
    // Anything the opening itself had to say stays in front.
    const said = now.statusMessage && now.statusMessage !== before ? `${now.statusMessage} ` : '';
    now.setStatusMessage(said + restartMessage(stopped, now.recovery !== null));
    return true;
  } catch (err) {
    // Left on the start screen, the backend must not go on answering for a
    // project this page does not have open.
    if (store().meta === null) await setCurrentProject(null).catch(() => undefined);
    store().setStatusMessage(t('pageRestart.failed', { why: err instanceof Error ? err.message : String(err) }));
    return store().meta !== null;
  }
}
