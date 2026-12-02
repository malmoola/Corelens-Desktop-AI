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
import { useStore } from '../state/store';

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

/** Drops a session's screen and everything it was holding. */
export function dispose(id: string) {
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
    let line = `\r\n\x1b[2m${e.reason}\x1b[0m\r\n`;
    // And how to get it back, where that is possible.
    if (ended?.credentialId || ended?.console || ended?.telnet) line += `\x1b[2m${t('ssh.pressEnter')}\x1b[0m\r\n`;
    if (held) say(held, line);
    else if (ended) keep(e.id, line);
    else waiting.delete(e.id);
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

/**
 * Starts listening to the sessions, once for the window. Asked for again it
 * does nothing: two listeners would write every byte twice.
 */
export function hearSessions() {
  if (hearing) return;
  hearing = ipc.onSshEvent(onSessionEvent);
  hearing.catch(() => {
    hearing = null;
  });
}

// A changed copy of this file, while it is being worked on, must not leave
// the old one listening beside it.
if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    void hearing?.then((off) => off()).catch(() => undefined);
  });
}
