/**
 * What the open sessions say, heard for as long as the window is open.
 *
 * A session goes on talking whatever the window is showing: a device that is
 * reloading prints its last lines and hangs up while the engineer looks at
 * the diagram. The terminal's panel is only drawn while its dock tab is in
 * front, so the listening cannot live in the panel — it once did, and what
 * was said meanwhile was lost, the hang-up with it, leaving a tab that said
 * "open" over a session that had gone.
 *
 * So the screens are kept here, by session, and one listener writes to them
 * whether or not they are on show. What arrives for a session whose screen
 * has not been made yet — its first lines, before its tab is drawn — waits
 * for it.
 */
import type { FitAddon } from '@xterm/addon-fit';
import type { SearchAddon } from '@xterm/addon-search';
import type { Terminal } from '@xterm/xterm';
import { t } from '../i18n';
import type { Colouriser } from '../lib/colourise';
import { ipc, type SshEvent } from '../lib/ipc';
import { useStore, type SshTab } from '../state/store';

export type Held = {
  term: Terminal;
  fit: FitAddon;
  search: SearchAddon;
  colour: Colouriser;
  /** Bytes into text, across the pieces they arrive in: a character cut in
   *  two by the end of a piece is put together again, where decoding each
   *  piece by itself drew two marks in its place. */
  decoder: TextDecoder;
  /** The session this screen is showing now — it changes when an
   *  ended session is reopened in the same tab, and the screen stays. */
  id: string;
  reconnecting?: boolean;
  /** Writes through what the colouriser is holding, a moment after the
   *  device stops talking. */
  settle?: ReturnType<typeof setTimeout>;
};

/** Every session's screen, by the session's id. */
export const terminals = new Map<string, Held>();

/** What has arrived for a session whose screen is not made yet: bytes from
 *  the device, or a line of our own. */
const waiting = new Map<string, (Uint8Array | string)[]>();
/** No more than this is kept for a screen that never comes. */
const WAITING_SESSIONS = 16;
const WAITING_BYTES = 256 * 1024;

const decode = (b64: string): Uint8Array => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));

/** What the device sent, on its screen. */
function show(held: Held, bytes: Uint8Array) {
  const text = held.decoder.decode(bytes, { stream: true });
  if (!text) return;
  // Read as each piece arrives rather than kept, so switching the colour off
  // takes effect on the next byte and not on the next session.
  if (!useStore.getState().settings.terminal.colourise) {
    // Anything the colouriser was holding goes out first, or the
    // screen loses a line at the moment the toggle is turned off.
    if (held.colour.pending) held.term.write(held.colour.flush());
    held.term.write(text);
    return;
  }
  held.term.write(held.colour.feed(text));
  // A prompt never ends in a newline, so the colouriser would hold it back
  // for ever. Whatever is still held a moment after the device stops talking
  // is written through uncoloured.
  clearTimeout(held.settle);
  held.settle = setTimeout(() => {
    if (terminals.get(held.id) === held && held.colour.pending) held.term.write(held.colour.flush());
  }, 40);
}

/** A line of our own, after whatever the device had left unfinished. */
function say(held: Held, line: string) {
  if (held.colour.pending) held.term.write(held.colour.flush());
  held.term.write(line);
}

function keep(id: string, piece: Uint8Array | string) {
  let pieces = waiting.get(id);
  if (!pieces) {
    // The oldest goes first: a session nobody drew a screen for.
    if (waiting.size >= WAITING_SESSIONS) waiting.delete(waiting.keys().next().value as string);
    pieces = [];
    waiting.set(id, pieces);
  }
  pieces.push(piece);
  let size = pieces.reduce((n, p) => n + p.length, 0);
  while (size > WAITING_BYTES && pieces.length > 1) size -= pieces.shift()!.length;
}

/**
 * Takes a screen that has just been made for a session, and writes to it
 * what the session said before there was one.
 */
export function hold(held: Held) {
  terminals.set(held.id, held);
  const pieces = waiting.get(held.id);
  if (!pieces) return;
  waiting.delete(held.id);
  for (const piece of pieces) {
    if (typeof piece === 'string') say(held, piece);
    else show(held, piece);
  }
}

/**
 * Sessions that ended before the window had a tab for them, with why.
 *
 * The page learns a session's id only when the call that opened it
 * answers, and a device that lets a login in and hangs up at once (every
 * line in use, a shell refused) has said so before then. Dropped, that
 * hang-up left a tab reading "open" over a session that had gone, and
 * threw away the device's last words, which say why.
 */
const endedEarly = new Map<string, string>();
/** Sessions whose tab was closed here: their hang-up is expected, and is
 *  nobody's to show. */
const dismissed = new Set<string>();
const REMEMBERED = 64;

function remember<T>(kept: { size: number; delete(key: T): boolean; keys(): IterableIterator<T> }, add: () => void) {
  add();
  while (kept.size > REMEMBERED) kept.delete(kept.keys().next().value as T);
}

/** The lines a session's screen ends with: why it ended, and how to get it
 *  back where that is possible. */
function lastWords(ended: SshTab | undefined, reason: string): string {
  let line = `\r\n\x1b[2m${reason}\x1b[0m\r\n`;
  // A session whose login was typed keeps nothing to log in with again:
  // Enter brings the form back, for the login to be typed again.
  if (ended?.typed && !ended.telnet) line += `\x1b[2m${t('ssh.typedAgain')}\x1b[0m\r\n`;
  else if (ended?.credentialId || ended?.console || ended?.telnet) line += `\x1b[2m${t('ssh.pressEnter')}\x1b[0m\r\n`;
  return line;
}

/**
 * Ends the tabs of sessions that had ended before their tab was opened:
 * each is shown as closed, with why, in place of an open tab nothing
 * answers in.
 */
function settleEarlyEnds(tabs: SshTab[]) {
  for (const tab of tabs) {
    if (tab.status !== 'open') continue;
    const reason = endedEarly.get(tab.id);
    if (reason === undefined) continue;
    endedEarly.delete(tab.id);
    const line = lastWords(tab, reason);
    const held = terminals.get(tab.id);
    if (held) say(held, line);
    else keep(tab.id, line);
    useStore.getState().endSshTab(tab.id, reason);
  }
}

/** Drops a session's screen and everything it was holding. Also for a
 *  session that is closed without ever having had a tab. */
export function dispose(id: string) {
  remember(dismissed, () => dismissed.add(id));
  endedEarly.delete(id);
  waiting.delete(id);
  const held = terminals.get(id);
  if (!held) return;
  clearTimeout(held.settle);
  held.term.dispose();
  terminals.delete(id);
}

/** Who is told of a warning while the terminal's panel is on show. */
let panel: ((message: string) => void) | null = null;

/** The panel's own place for a warning, while it is drawn. Returns what
 *  takes it away again. */
export function warningsTo(tell: (message: string) => void): () => void {
  panel = tell;
  return () => {
    if (panel === tell) panel = null;
  };
}

/** One event from a session, whichever screen the window is showing. */
export function onSessionEvent(e: SshEvent) {
  const store = useStore.getState();
  // A login stage, before any session id exists — show it on the
  // status line so the wait is legible instead of a frozen "Connecting…".
  if (e.kind === 'progress') {
    const name = store.doc.pages
      .flatMap((pg) => pg.nodes)
      .find((n) => n.type === 'device' && (n.data as { addresses?: { address: string }[] }).addresses?.some((a) => a.address === e.address));
    const label = (name?.data as { label?: string } | undefined)?.label ?? e.address;
    store.setStatusMessage(t(`ssh.stage.${e.stage}`, { name: label }));
    return;
  }
  const held = terminals.get(e.id);
  if (e.kind === 'data') {
    const bytes = decode(e.bytes);
    if (held) show(held, bytes);
    else keep(e.id, bytes);
    return;
  }
  if (e.kind === 'closed') {
    const ended = store.sshSessions.find((x) => x.id === e.id);
    if (!ended && !held) {
      // No tab yet, and none closed here: the session ended before the
      // call that opened it answered. What it said is kept, and why it
      // ended, for the tab that is on its way.
      if (dismissed.has(e.id)) waiting.delete(e.id);
      else remember(endedEarly, () => endedEarly.set(e.id, e.reason));
      return;
    }
    const line = lastWords(ended, e.reason);
    if (held) say(held, line);
    else keep(e.id, line);
    store.endSshTab(e.id, e.reason);
    return;
  }
  if (e.kind === 'alive') {
    store.noteSshAlive(e.id, e.at);
    return;
  }
  if (e.kind === 'logging') {
    store.setSshLog(e.id, e.path);
    return;
  }
  if (panel) panel(e.message);
  else store.setStatusMessage(e.message);
}

let hearing: Promise<() => void> | null = null;
let watching: (() => void) | null = null;

/**
 * Watches for the tab of a session that had already ended, once for the
 * window: whoever opens the tab, it is closed with the reason at once.
 */
export function watchEarlyEnds() {
  if (watching) return;
  watching = useStore.subscribe((now, before) => {
    if (now.sshSessions === before.sshSessions) return;
    // A tab that has gone, closed by hand or with its project: what its
    // session says from here on is nobody's to show.
    const live = new Set(now.sshSessions.map((tab) => tab.id));
    for (const tab of before.sshSessions) {
      if (!live.has(tab.id)) remember(dismissed, () => dismissed.add(tab.id));
    }
    // And one that is there is not a tab that has gone.
    for (const id of live) dismissed.delete(id);
    if (endedEarly.size > 0) settleEarlyEnds(now.sshSessions);
  });
}

/**
 * Starts listening to the sessions, once for the window. Asked for again it
 * does nothing: two listeners would write every byte twice.
 */
export function hearSessions() {
  if (hearing) return;
  watchEarlyEnds();
  hearing = ipc.onSshEvent(onSessionEvent);
  hearing.catch(() => {
    hearing = null;
  });
}

// A changed copy of this file, while it is being worked on, must not leave
// the old one listening beside it.
if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    watching?.();
    void hearing?.then((off) => off()).catch(() => undefined);
  });
}
