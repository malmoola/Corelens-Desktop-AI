/**
 * Work that waits for the hands to be still.
 *
 * Saving writes the whole project out on the thread the canvas draws on. On
 * a fixed delay after the first change it landed wherever the person was by
 * then: in the middle of a drag, which stuttered, or between two keys. Here
 * it waits its delay and then for a pause: no button held, and a moment
 * since the last key, click or turn of the wheel. Work that never pauses is
 * still saved, at the latest `atMost` after it was asked for, and as soon
 * after that as the button is let go.
 */

/** What the person is doing with the mouse and the keyboard. */
export interface Hands {
  /** A mouse button, or a finger, is down. */
  held: () => boolean;
  /** When a key, a button or the wheel was last used, by `now`'s clock. */
  lastInputAt: () => number;
}

export interface QuietTimes {
  /** How long after it is asked for the work is first considered. */
  after: number;
  /** How long the hands must have been still. */
  quiet: number;
  /** After this long the work waits for no pause, only for a held button. */
  atMost: number;
  /** After this long it waits for nothing: a button that was let go outside
   *  the window can look held until the pointer comes back. */
  holdLimit: number;
}

/** The autosave's times: two and a half seconds after a change, as before,
 *  then the first pause of seven tenths of a second. */
export const AUTOSAVE_TIMES: QuietTimes = { after: 2500, quiet: 700, atMost: 15_000, holdLimit: 60_000 };
/** The copy kept against an ending nobody is asked about (a crash, Quit from
 *  the Dock, logging out): two seconds after a change, and so at most every
 *  two seconds while changes go on. A short pause is looked for, not waited
 *  for: the copy is of use only if it is made in time. */
export const RECOVERY_TIMES: QuietTimes = { after: 2000, quiet: 150, atMost: 2300, holdLimit: 4000 };
/** The part of the page's time writing that copy may take, on a project so
 *  large that writing it can be felt: the next waits this many times as
 *  long as the last took. */
export const RECOVERY_REST = 40;

/**
 * Runs `work` once, when the hands are next still. Returns what calls it
 * off.
 */
export function whenQuiet(work: () => void, times: QuietTimes, hands: Hands, now: () => number = Date.now): () => void {
  const asked = now();
  let timer: ReturnType<typeof setTimeout> | null = null;
  const look = () => {
    timer = null;
    const waited = now() - asked;
    if (waited < times.holdLimit) {
      // A drag is not interrupted: looked at again shortly after.
      if (hands.held()) {
        timer = setTimeout(look, 150);
        return;
      }
      const still = now() - hands.lastInputAt();
      if (still < times.quiet && waited < times.atMost) {
        timer = setTimeout(look, Math.max(20, times.quiet - still));
        return;
      }
    }
    work();
  };
  timer = setTimeout(look, times.after);
  return () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
}

let held = false;
let lastInput = 0;
let watching = false;

/** The hands at this window, watched from the first time it is asked. */
export function windowHands(): Hands {
  if (!watching && typeof window !== 'undefined') {
    watching = true;
    const used = () => {
      lastInput = Date.now();
    };
    const opts = { capture: true, passive: true } as const;
    window.addEventListener('pointerdown', () => { held = true; used(); }, opts);
    const let_go = () => { held = false; used(); };
    window.addEventListener('pointerup', let_go, opts);
    window.addEventListener('pointercancel', let_go, opts);
    // Let go where this window could not see it: the next move says so.
    window.addEventListener('pointermove', (e) => { if (held && e.buttons === 0) held = false; }, opts);
    window.addEventListener('blur', () => { held = false; });
    window.addEventListener('keydown', used, opts);
    window.addEventListener('wheel', used, opts);
  }
  return { held: () => held, lastInputAt: () => lastInput };
}
