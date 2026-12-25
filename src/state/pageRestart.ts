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
import { forgetPageNote, takePageNote } from '../lib/pageNote';
import { forgetReopening, reopenedLately } from '../lib/reopenMark';
import { within } from '../lib/within';
import { watchPage } from './pageWatch';
import { abandonOpening, useStore } from './store';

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
  void reopenAfterRestart(() => usePageRestart.setState({ phase: 'opening' })).finally(() => {
    usePageRestart.setState({ phase: 'done' });
    // From here this page keeps a note of its own; the one the page before
    // left has been read by now.
    watchPage();
  });
}

/** How long the backend is given to say which project is open. It answers
 *  at once; one that never does must not leave the window with nothing
 *  drawn in it. */
export const ANSWER_MS = 5000;

/** How long each thing asked of the backend about what the page before left
 *  running is given. None of them is what opens the project, so one that
 *  never answers is passed over. */
export const STEP_MS = 4000;

/**
 * How long the line that says the project is being opened again may stand.
 *
 * The opening waits on the backend at every step, and a step that never
 * answers used to leave that line in the window for good. Past this the
 * opening is given up: the window goes to the start screen, which says so.
 * The time a question to the person is on screen is theirs and is not
 * counted, and what their answer asks for has this long again, from the
 * answer: an opening that read two copies slowly is not given up the
 * moment the person has said which to open.
 */
export const OPENING_MS = 20_000;
/** How often the wait above is looked at. */
const LOOK_MS = 500;

export { AGAIN_MS } from '../lib/reopenMark';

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
 * The wait the line on screen is held to.
 *
 * `late` settles as `late` once the opening has taken `OPENING_MS` with the
 * project still not open and no question to the person on screen, counted
 * afresh from each answer of theirs, and as `open` once the project has
 * been open for `STEP_MS` with the opening still not finished: the line is
 * gone by then, and what the opening has left to read may not hold back
 * what there is to say.
 */
function lineLimit(id: string): { late: Promise<'late' | 'open'>; stop: () => void } {
  let timer: ReturnType<typeof setTimeout> | null = null;
  let waited = 0;
  let open = 0;
  let asking = false;
  const late = new Promise<'late' | 'open'>((resolve) => {
    const look = () => {
      timer = null;
      const now = useStore.getState();
      if (now.meta?.id === id) {
        open += LOOK_MS;
        if (open >= STEP_MS) return resolve('open');
      } else if (now.copyQuestion) {
        asking = true;
      } else {
        // Answered since the last look: the count starts again.
        if (asking) waited = 0;
        asking = false;
        waited += LOOK_MS;
        if (waited >= OPENING_MS) return resolve('late');
      }
      timer = setTimeout(look, LOOK_MS);
    };
    timer = setTimeout(look, LOOK_MS);
  });
  return {
    late,
    stop: () => {
      if (timer) clearTimeout(timer);
      timer = null;
    },
  };
}

/**
 * Asks the backend whether this window had a project open and, if it had,
 * opens it again. Resolves to whether a project is open afterwards. Never
 * rejects, and never waits without a limit: whatever fails or does not
 * answer, the page is left on a screen that works, with the reason said
 * there, within `ANSWER_MS` of starting where no project was open and
 * within `OPENING_MS` more where one was.
 *
 * `found` is told as soon as the backend has named a project, before the
 * opening begins, so the caller can keep the start screen out of the way
 * meanwhile.
 */
export async function reopenAfterRestart(found?: () => void): Promise<boolean> {
  const id = await within(projectOpenInBackend(), ANSWER_MS, null).catch(() => null);
  if (!id) {
    forgetReopening();
    // No page ended in the middle of work here: a note left by an earlier
    // run is about nothing that happened now.
    forgetPageNote();
    return false;
  }
  // What the page that ended had noted about itself, for the log: how long
  // it had been up, how much it was drawing, the last thing it did. Handed
  // over and not waited for.
  const left = takePageNote();
  if (left) void ipc.logPageNote(left);
  /** The backend told that this page has no project open: asked, not waited
   *  on past its turn, so a backend that does not answer leaves the page on
   *  the start screen all the same. */
  const noneOpen = () => within(setCurrentProject(null), STEP_MS, undefined).catch(() => undefined);
  // A page that went again within a minute of opening it is not sent back
  // into it: a project whose drawing ends the page would otherwise keep the
  // window starting over. It stays on the start screen, from where the
  // project can be opened by hand.
  if (reopenedLately(id)) {
    await noneOpen();
    useStore.getState().setStatusMessage(t('pageRestart.notAgain'));
    return false;
  }
  found?.();
  const store = useStore.getState;
  /** Each of these is asked for what it can tell or stop; none decides
   *  whether the project opens. */
  const asked = <T>(answer: Promise<T>, otherwise: T): Promise<T> => within(answer, STEP_MS, otherwise).catch(() => otherwise);
  let stopped: StoppedWithThePage = { monitoring: false, jobs: 0, shells: 0 };
  let before: string | null = null;
  let givenUp = false;
  const limit = lineLimit(id);
  const opening = (async (): Promise<'opened'> => {
    // What the page before left running. Counted before the project is
    // opened, which ends the jobs by itself.
    const [session, jobs] = await Promise.all([asked(ipc.sessionStatus(), null), asked(ipc.listJobs(), [])]);
    const monitoring = session !== null && session.state !== 'stopped';
    const [shells] = await Promise.all([
      asked(ipc.sshCloseAll(), 0),
      monitoring ? asked(ipc.stopValidation().then(() => undefined), undefined) : undefined,
      // A dock moved into a window of its own belonged to that page too.
      asked(ipc.closeDockWindows(), undefined),
      // The projects, their folders and workspaces, as the start screen has
      // them before a project is opened from it. Not the settings: until the
      // project is opened here the backend answers for that project alone,
      // and the opening reads them itself.
      // A list that cannot be read does not keep the project shut.
      asked(store().refreshProjects(), undefined),
    ]);
    stopped = {
      monitoring,
      jobs: Array.isArray(jobs) ? jobs.filter((j) => j?.state === 'running').length : 0,
      shells: typeof shells === 'number' ? shells : 0,
    };
    if (givenUp) return 'opened';
    before = store().statusMessage;
    await store().openProject(id);
    return 'opened';
  })();
  try {
    const how = await Promise.race([opening, limit.late]);
    if (how === 'late') {
      // Given up: whatever the opening still does when its answer comes is
      // stopped at its next step, and the backend must not go on answering
      // for a project this page does not have open.
      givenUp = true;
      abandonOpening();
      opening.catch(() => undefined);
      await noneOpen();
      store().setStatusMessage(`${t('pageRestart.tooLong', { seconds: OPENING_MS / 1000 })} ${t('pageRestart.kept')}`);
      return false;
    }
    const now = store();
    // Not there any more, or its opening was refused: `openProject` has
    // said why, and the backend has been told no project is open.
    if (now.meta?.id !== id) return now.meta !== null;
    // Anything the opening itself had to say stays in front.
    const said = now.statusMessage && now.statusMessage !== before ? `${now.statusMessage} ` : '';
    const line = said + restartMessage(stopped, now.recovery !== null);
    now.setStatusMessage(line);
    // Open, with something of the opening still to come: said now, and the
    // rest (the event list, the undo history) arrives when it does. The
    // offer of the work that was not saved comes after those, so a line
    // written before it points at the offer once there is one, unless the
    // status line has gone on to something else by then.
    if (how === 'open') {
      void opening
        .then(() => {
          const then = store();
          if (then.meta?.id === id && then.recovery !== null && now.recovery === null && then.statusMessage === line) {
            then.setStatusMessage(said + restartMessage(stopped, true));
          }
        })
        .catch(() => undefined);
    }
    return true;
  } catch (err) {
    // Left on the start screen, the backend must not go on answering for a
    // project this page does not have open.
    if (store().meta === null) await noneOpen();
    const why = (err instanceof Error ? err.message : String(err)).trim();
    const failed = t('pageRestart.failed', { why: /[.!?]$/.test(why) ? why : `${why}.` });
    // Open all the same (what failed came after the project was drawn):
    // only the failure is said. Left closed, so is what was kept.
    store().setStatusMessage(store().meta === null ? `${failed} ${t('pageRestart.kept')}` : failed);
    return store().meta !== null;
  } finally {
    limit.stop();
  }
}
