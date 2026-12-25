/**
 * How long the status line keeps what it said.
 *
 * The line says what was last done or refused, and used to keep saying it
 * until something else was said: "Arranged 7 devices" stayed at the top of
 * the dock through later runs and on other tabs, and a profile was still
 * reported as loaded after it had been deleted. A line that never goes
 * stops being read.
 *
 * It goes in five ways. Left alone, after a time that grows with its
 * length, counted from when somebody was at the window to read it: what was
 * said to an empty chair waits for the person to come back. When a run
 * starts after it has been up long enough to read, since that is the next
 * thing being done. When it is about the diagram and the diagram moves on
 * from what it described: an undo or another page after "Laid out 7
 * devices. Undo puts it back." makes it untrue, and the next step on the
 * diagram makes it old. One that says what is selected goes when something
 * else is, or nothing. And when it is put away by hand. While it is
 * pointed at or holds the focus it stays, but for the undo that makes it
 * untrue.
 *
 * A line about anything else (a save that failed, how a backup ended, an
 * address that did not answer) is as true after an undo or on another page
 * as before, and nothing done on the diagram takes it away. What a line is
 * about is known, not guessed from who was at the window when it was said:
 * it was said in the same act as a step on the diagram, or whoever said it
 * says so.
 *
 * Pure: the clock, the timer and what "pointed at" means are handed in, so
 * the rules are tested without a browser.
 */

/** The shortest a line stays once somebody is there to read it. Not under
 *  ten seconds: shorter, and a line could go between an action and the
 *  moment its result is looked at. */
export const SHORTEST_MS = 10_000;
/** The longest, however long the line. */
export const LONGEST_MS = 45_000;
/** A line that names a file just written offers the way to its folder, and
 *  stays at least this long for that to be used. */
export const WITH_PATH_MS = 30_000;
/** How long a line has to have been up, with somebody there, before a run
 *  that starts takes it away. A run started by the same press that said the
 *  line starts within this, and leaves it. */
export const READ_MS = 3_000;
/** Somebody who touched the window this recently is there to read. */
export const PRESENT_MS = 2_000;
/** How often a line that is being pointed at is looked at again. */
const HELD_MS = 10_000;

/** How long `message` stays once it has been seen. */
export function lifetimeMs(message: string, withPath: boolean): number {
  const reading = 5_000 + 60 * message.length;
  const ms = Math.min(LONGEST_MS, Math.max(SHORTEST_MS, reading));
  return withPath ? Math.max(WITH_PATH_MS, ms) : ms;
}

export interface LifetimeDeps {
  now: () => number;
  /** Which act is under way: the same answer for all that one press does in
   *  one go, another for whatever comes later. A line said in the act that
   *  changed the page describes the change, whichever of the two is first. */
  act: () => number;
  /** Calls `run` after `ms`; returns what `cancel` takes. */
  later: (run: () => void, ms: number) => unknown;
  cancel: (timer: unknown) => void;
  /** Whether the line is being pointed at or holds the focus. */
  held: () => boolean;
  /** Takes the line away, if `message` is still what it says. */
  clear: (message: string) => void;
}

export interface StatusLifetime {
  /** The line now says `message` (null: nothing). `ofDiagram`: about the
   *  page or what is chosen on it, though no step was taken. */
  said: (message: string | null, withPath: boolean, ofDiagram?: boolean) => void;
  /** Somebody moved the pointer, pressed a key or turned the wheel. */
  input: () => void;
  /** A run began: a discovery, a collection, a backup, a sweep. */
  runStarted: () => void;
  /** The diagram changed by a step, or went back: an undo, a redo or
   *  another page. `lasting`: the line names a file it wrote, which is
   *  still there whatever is done on the diagram. */
  stepped: (how: 'on' | 'back', lasting: boolean) => void;
  /** What the line says is not so any more: it goes at once, however new
   *  it is and whoever points at it. */
  untrue: () => void;
  stop: () => void;
}

export function statusLifetime(deps: LifetimeDeps): StatusLifetime {
  let message: string | null = null;
  let stays = 0;
  /** When somebody was first there to read it; null while nobody has been. */
  let seenAt: number | null = null;
  let lastInput = -Infinity;
  /** The acts the line was said in and the last step was taken in. */
  let saidIn: number | null = null;
  let stepIn: number | null = null;
  /** The line is about the diagram. */
  let tells = false;
  let timer: unknown = null;

  const drop = () => {
    if (timer !== null) deps.cancel(timer);
    timer = null;
  };
  const expire = () => {
    timer = null;
    if (message === null) return;
    // Being read: looked at again later.
    if (deps.held()) {
      timer = deps.later(expire, HELD_MS);
      return;
    }
    const gone = message;
    message = null;
    seenAt = null;
    deps.clear(gone);
  };
  const away = () => {
    drop();
    const gone = message!;
    message = null;
    seenAt = null;
    deps.clear(gone);
  };
  const seen = () => {
    if (message === null || seenAt !== null) return;
    seenAt = deps.now();
    drop();
    timer = deps.later(expire, stays);
  };

  return {
    said(next, withPath, ofDiagram = false) {
      drop();
      // The same line with more said after it is about what it was about.
      const goesOn = message !== null && next !== null && next !== message && next.startsWith(message);
      const about = goesOn && tells;
      message = next;
      seenAt = null;
      if (next === null) return;
      stays = lifetimeMs(next, withPath);
      saidIn = deps.act();
      tells = ofDiagram || about || saidIn === stepIn;
      // Said with somebody at the window: they are there to read it.
      if (deps.now() - lastInput <= PRESENT_MS) seen();
    },
    input() {
      lastInput = deps.now();
      seen();
    },
    runStarted() {
      if (message === null || seenAt === null) return;
      if (deps.now() - seenAt < READ_MS || deps.held()) return;
      away();
    },
    stepped(how, lasting) {
      stepIn = deps.act();
      if (message === null) return;
      // Said by the same act: the line is about this step.
      if (saidIn === stepIn) {
        tells = true;
        return;
      }
      // Gone back from, it is not true any more, however new it is and
      // whoever points at it; a mere next step only leaves it behind.
      if (tells && !lasting && (how === 'back' || !deps.held())) away();
    },
    untrue() {
      if (message !== null) away();
    },
    stop() {
      drop();
      message = null;
      seenAt = null;
    },
  };
}
