/**
 * A promise nobody caught reaches the status bar.
 *
 * Twenty-nine `void ipc.…` calls fire and forget, and a rejected one used to
 * be logged to a console the bundle has no window for. This turns the
 * reason into one line for the status bar — the message of an `Error`, the
 * text of a string, and a plain description of anything else — so a call
 * that failed is at least seen. It never throws, whatever it is handed.
 */
export function describeRejection(reason: unknown): string {
  if (reason instanceof Error) return reason.message || reason.name || 'Something failed.';
  if (typeof reason === 'string') return reason.trim() || 'Something failed.';
  if (reason && typeof reason === 'object') {
    const o = reason as { message?: unknown };
    if (typeof o.message === 'string' && o.message.trim()) return o.message.trim();
    try {
      const text = JSON.stringify(reason);
      if (text && text !== '{}') return text.slice(0, 200);
    } catch {
      // A cyclic object: fall through to the plain description.
    }
  }
  return 'Something failed.';
}

/**
 * The browser's note that a size it was watching changed again while it was
 * being told: it tells of it in the next frame instead, and nothing is lost.
 * It comes to the window as an error, once whenever a panel that measures
 * itself opens, in either of two wordings. A warning in the log for each
 * hides the real ones, so it is not reported.
 */
const isResizeNotice = (message: unknown): boolean => typeof message === 'string' && /^(Error: )?ResizeObserver loop (completed with undelivered notifications|limit exceeded)\.?$/.test(message.trim());

/** Installs the window handlers; returns what removes them. `report`
 *  receives the one-line description of a rejection and decides where it
 *  goes; `log`, when given, is told of every rejection and of every
 *  exception nothing caught, for the app's log. */
export function watchUnhandled(
  target: Pick<Window, 'addEventListener' | 'removeEventListener'>,
  report: (line: string) => void,
  log?: Pick<ReturnType<typeof createErrorReporter>, 'window'>,
): () => void {
  const onRejection = (e: Event) => {
    const reason = (e as PromiseRejectionEvent).reason;
    report(describeRejection(reason));
    log?.window('promise', reason);
  };
  const onError = (e: Event) => {
    const { error, message } = e as ErrorEvent;
    if (!error && isResizeNotice(message)) {
      // Nor written by the browser among the page's own errors.
      e.preventDefault?.();
      return;
    }
    // A script from elsewhere gives no error, only its message.
    log?.window('window', error ?? Object.assign(new Error(typeof message === 'string' ? message : ''), { name: 'ErrorEvent', stack: '' }));
  };
  target.addEventListener('unhandledrejection', onRejection);
  if (log) target.addEventListener('error', onError);
  return () => {
    target.removeEventListener('unhandledrejection', onRejection);
    if (log) target.removeEventListener('error', onError);
  };
}

/** What the app's log is sent about an error in the page. */
export interface ClientErrorReport {
  /** The part of the interface, or how it was heard: `window`, `promise`. */
  where: string;
  kind: string;
  message: string;
  stack: string;
}

/**
 * An error in the page as the log is sent it. An `Error` gives its name,
 * message and stack; anything else thrown, which in this app is nearly
 * always a command's refusal and quotes what it was about, gives only what
 * kind of value it was. The backend cleans and cuts all of it again.
 */
export function describeError(where: string, reason: unknown): ClientErrorReport {
  if (reason instanceof Error) {
    return {
      where,
      kind: reason.name || 'Error',
      message: (reason.message ?? '').slice(0, 2000),
      stack: typeof reason.stack === 'string' ? reason.stack.slice(0, 16000) : '',
    };
  }
  return { where, kind: reason === null ? 'null' : typeof reason, message: '', stack: '' };
}

/** How long one error, by kind and message, is reported once. */
export const SAME_ERROR_MS = 10_000;
/** How long an error heard by the window waits for a boundary to name it. */
export const WINDOW_WAIT_MS = 300;

/**
 * Sends each error once. React in development hears a render error twice
 * over — it renders again before giving up, and replays the failure where
 * the window hears it — and a broken panel fails on every render. So an
 * error of the same kind and message is sent once in {@link SAME_ERROR_MS},
 * and one heard by the window waits {@link WINDOW_WAIT_MS} in case a
 * boundary reports it with the name of the part that broke.
 */
export function createErrorReporter(send: (report: ClientErrorReport) => void, now: () => number = Date.now) {
  const sent = new Map<string, number>();
  const waiting = new Map<string, ReturnType<typeof setTimeout>>();
  const key = (r: ClientErrorReport) => `${r.kind}\u0000${r.message}`;
  const deliver = (r: ClientErrorReport) => {
    const k = key(r);
    const at = now();
    const last = sent.get(k);
    if (last !== undefined && at - last < SAME_ERROR_MS) return;
    if (sent.size > 200) sent.clear();
    sent.set(k, at);
    try {
      send(r);
    } catch {
      // Reporting an error never becomes another one.
    }
  };
  return {
    /** A part of the interface failed; `where` names it. */
    boundary(where: string, error: unknown) {
      const r = describeError(where, error);
      const pending = waiting.get(key(r));
      if (pending !== undefined) {
        clearTimeout(pending);
        waiting.delete(key(r));
      }
      deliver(r);
    },
    /** An exception nothing caught, or a promise nobody handled. */
    window(where: 'window' | 'promise', error: unknown) {
      const r = describeError(where, error);
      const k = key(r);
      if (waiting.has(k)) return;
      waiting.set(k, setTimeout(() => { waiting.delete(k); deliver(r); }, WINDOW_WAIT_MS));
    },
  };
}

/** The app's reporter, which sends to the log. Set once at start. */
let reporter: ReturnType<typeof createErrorReporter> | null = null;

export function setErrorReporter(r: ReturnType<typeof createErrorReporter> | null) {
  reporter = r;
}

/** For an error boundary: a part of the interface failed to render. */
export function reportBoundaryError(where: string, error: unknown) {
  reporter?.boundary(where, error);
}

/**
 * A save that failed, with the reason the person was shown: the log a support
 * bundle carries said only that an autosave had met "a string". A reason can
 * quote where the file is, and a folder can be named after a customer, so the
 * folders in `hide`, and any other path in it, are left out.
 */
export function reportSaveFailure(where: string, reason: unknown, hide: readonly (string | null | undefined)[] = []): void {
  let text = describeRejection(reason);
  for (const h of hide) if (h) text = text.split(h).join('<folder>');
  text = text.replace(/<folder>[\\/][^:"”]*/g, '<folder>').replace(/(^|[\s("“])(?:[A-Za-z]:\\|\\\\|~?\/)[^\s:"”][^:"”]*/g, '$1<path>');
  const failed = new Error(text);
  failed.name = 'SaveFailed';
  failed.stack = '';
  reporter?.boundary(where, failed);
}
