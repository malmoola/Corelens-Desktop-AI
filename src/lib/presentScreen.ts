/**
 * The whole screen, for the length of a presentation.
 *
 * In the application it is the window that goes full screen, not the page
 * inside it. A page that asks for the screen hands its keys to the web view:
 * the one on Linux leaves full screen on F and on Escape before the page
 * hears either, and the one on Windows on Escape, so F ended a presentation
 * it was meant to fit, and Escape pressed to close a menu ended it too. The
 * window's own full screen takes no key. A browser has only the page's.
 *
 * Leaving full screen by the system's own means (a window manager's key, the
 * green button on a Mac) leaves the presentation too, which is what `left`
 * is for.
 *
 * The window's full screen outlives the page: one loaded again while it was
 * presented came back as the project, in a window with no frame and nothing
 * in it to give one back. That the screen was taken is written down for as
 * long as it is, and the next page gives it back (`giveBackScreen`).
 */
import { isDesktop, setWindowFullScreen, windowIsFullScreen } from './ipc';

/** Written while a presentation has the screen. Kept for the life of the
 *  window, so a program started again finds none. */
const TAKEN = 'cv-present-screen';
/** How often the window is asked while it is presented on. It changes size
 *  as it leaves full screen, and is asked at that; but one as large as the
 *  screen without a frame leaves it with nothing to be seen, and some
 *  systems say so only a moment after. */
const ASK_MS = 1000;

function noteTaken(on: boolean): void {
  try {
    if (on) sessionStorage.setItem(TAKEN, '1');
    else sessionStorage.removeItem(TAKEN);
  } catch {
    /* no storage: only a page loaded again would miss it */
  }
}

/** At the start of a page: gives back a screen the page before it had taken
 *  for a presentation and never gave back. */
export async function giveBackScreen(): Promise<void> {
  let left = false;
  try {
    left = sessionStorage.getItem(TAKEN) !== null;
  } catch {
    /* nothing kept */
  }
  if (!left || !isDesktop) return;
  noteTaken(false);
  await setWindowFullScreen(false).catch(() => undefined);
}

/** Takes the screen; the answer gives it back. A window that already was
 *  full screen, and a screen that is refused, are left as they are. */
export function takeScreen(left: () => void): () => void {
  return isDesktop ? takeWithWindow(left) : takeWithPage(left);
}

function takeWithWindow(left: () => void): () => void {
  let over = false;
  let taken = false;
  /** Seen full screen since it was asked for: what is not yet there has not
   *  been left. */
  let seen = false;
  const giveBack = async () => {
    noteTaken(false);
    await setWindowFullScreen(false).catch(() => undefined);
  };
  const look = async () => {
    const full = await windowIsFullScreen().catch(() => null);
    if (over || full === null) return;
    if (full) seen = true;
    else if (seen) left();
  };
  // The window changes size when it enters and when it leaves.
  const resized = () => {
    if (taken) void look();
  };
  const asking = setInterval(resized, ASK_MS);
  window.addEventListener('resize', resized);
  void (async () => {
    if (await windowIsFullScreen().catch(() => false)) return;
    if (over) return;
    taken = true;
    noteTaken(true);
    await setWindowFullScreen(true).catch(() => {
      taken = false;
      noteTaken(false);
    });
    // Let go of while it was on its way.
    if (over && taken) await giveBack();
    else if (taken) await look();
  })();
  return () => {
    over = true;
    clearInterval(asking);
    window.removeEventListener('resize', resized);
    if (taken) void giveBack();
  };
}

function takeWithPage(left: () => void): () => void {
  let entered = false;
  let over = false;
  const leave = () => {
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => undefined);
  };
  const changed = () => {
    if (document.fullscreenElement) entered = true;
    else if (entered) left();
  };
  document.addEventListener('fullscreenchange', changed);
  // Granted after the presentation was already left, it is given back.
  void document.documentElement.requestFullscreen?.().then(() => { if (over) leave(); }).catch(() => undefined);
  return () => {
    over = true;
    document.removeEventListener('fullscreenchange', changed);
    leave();
  };
}
