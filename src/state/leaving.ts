/**
 * The window is about to go, and the page says whether it may.
 *
 * What was drawn since the last save is in this page and nowhere else, so
 * closing the window, quitting, installing an update and going back a
 * version each ask here first (`src-tauri/src/leaving.rs`). The copy for
 * recovery is written, what is not saved is saved, and the window goes. A
 * save that fails, or has not ended in its time, is said in a question:
 * go without saving, or keep the window open. View only, nothing is saved
 * and nothing is asked.
 *
 * The backend is also told, each time it changes, whether there is unsaved
 * work at all: a page that has stopped answering is then let go of at once
 * where it holds none, and asked about where it does.
 */
import { problemWhy } from '../lib/problem';
import { ipc, isDesktop, type LeavingAsk } from '../lib/ipc';
import { within } from '../lib/within';
import { closeWithoutSaving, sayUnsaved, stayedOpen, useStore, type NotSaved } from './store';

/** How long letting go of a shared folder's lock may hold the window. */
const LOCK_LIMIT_MS = 1000;
/** A window still here this long after it was let go did not go. */
export const GONE_MS = 15_000;

/** The question of the backend's that is being answered, and whether the
 *  person is looking at one of the page's own because of it. */
interface Turn {
  now: number;
  asking: boolean;
}
let turn: Turn | null = null;

/** A field being typed into takes what was typed when it is left. */
function leaveTheField(): void {
  if (typeof document === 'undefined') return;
  const at = document.activeElement;
  if (at && 'blur' in at) (at as HTMLElement).blur();
}

/** Answers the backend's question whether the window may go. */
export async function answerLeaving(ask: LeavingAsk): Promise<void> {
  if (turn) {
    // Pressed again while the first press is being seen to.
    turn.now = ask.turn;
    if (turn.asking) await ipc.leavingAnswer(ask.turn, 'asking');
    return;
  }
  const mine: Turn = { now: ask.turn, asking: false };
  turn = mine;
  const get = useStore.getState;
  let goes = false;
  let kept: NotSaved | null = null;
  try {
    leaveTheField();
    if (get().dirty && !get().viewOnly) useStore.setState({ leaving: ask.why });
    const notSaved = await get().settleWork({ quick: true })
      .catch((err: unknown): NotSaved => ({ why: 'failed', reason: problemWhy(err) }));
    goes = notSaved === null;
    kept = notSaved;
    if (notSaved) {
      useStore.setState({ leaving: null });
      mine.asking = true;
      await ipc.leavingAnswer(mine.now, 'asking').catch(() => undefined);
      goes = await closeWithoutSaving(get, notSaved, ask.why);
      mine.asking = false;
    }
    // A colleague is not told for minutes to come that the project is open.
    if (goes && get().meta && get().settings.projectFolder) {
      await within(ipc.releaseProjectLock(get().meta!.id), LOCK_LIMIT_MS, undefined).catch(() => undefined);
    }
  } finally {
    turn = null;
    if (goes) {
      // Nothing more is drawn: it would be in no save.
      // Going back has a dialog of its own over the window, which says how
      // far it has got.
      useStore.setState({ leaving: ask.why === 'update' ? 'installing' : ask.why === 'goBack' ? null : ask.why });
      if (ask.why === 'close' || ask.why === 'quit') setTimeout(() => useStore.setState({ leaving: null }), GONE_MS);
    } else {
      useStore.setState({ leaving: null });
      if (get().meta && kept) sayUnsaved(stayedOpen(kept));
    }
    await ipc.leavingAnswer(mine.now, goes ? 'go' : 'stay');
  }
}

/** Listens for the question, and tells the backend whether there is unsaved
 *  work, from now on. Returns what stops both. */
export function installLeaving(): () => void {
  if (!isDesktop) return () => undefined;
  let stopped = false;
  let off: (() => void) | null = null;
  let told: boolean | null = null;
  const tell = () => {
    const unsaved = useStore.getState().dirty;
    if (unsaved === told) return;
    told = unsaved;
    void ipc.leavingNote(unsaved).catch(() => undefined);
  };
  let unsubscribe: () => void = () => undefined;
  // Told only once the page listens: from that word on it is asked.
  void ipc.onLeaving((ask) => void answerLeaving(ask).catch(() => undefined)).then((un) => {
    if (stopped) {
      un();
      return;
    }
    off = un;
    unsubscribe = useStore.subscribe(tell);
    tell();
  }).catch(() => undefined);
  return () => {
    stopped = true;
    unsubscribe();
    off?.();
  };
}
