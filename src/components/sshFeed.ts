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
import type { IMarker, Terminal } from '@xterm/xterm';
import { t } from '../i18n';
import type { Colouriser } from '../lib/colourise';
import { ipc, type SshEvent } from '../lib/ipc';
import { useStore, type SshTab } from '../state/store';
import { isDevice } from '../lib/deviceKind';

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
  /** Whether the screen follows the newest line: false only once the
   *  person has scrolled up themselves, or a search has gone to a line
   *  further up; true again when they scroll back down or type. */
  pinned?: boolean;
  /** Until when a scroll is taken for the person's own (a wheel, a
   *  scrolling key, the scroll bar, a selection dragged past the edge),
   *  rather than the screen's room changing under it. */
  scrollingUntil?: number;
  /** The screen's room is changing (a fit, and the frame it is drawn in):
   *  a scroll now is the resize's, whatever the person did a moment ago. */
  fitting?: boolean;
  /** The last line on show in a screen the person left scrolled up: it
   *  stays the same line while the device writes and the room changes. */
  place?: IMarker;
  /** Counts the changes of its room, so that only the last one settles it. */
  pass?: number;
  /** Writes through what the colouriser is holding, a moment after the
   *  device stops talking. */
  settle?: ReturnType<typeof setTimeout>;
};

/** The keys that scroll a screen when Shift is held, as xterm reads them. */
const SCROLL_KEYS = new Set(['PageUp', 'PageDown', 'Home', 'End', 'ArrowUp', 'ArrowDown']);
/** How far a pressed pointer travels before it is a drag and not a click. */
const DRAG_PX = 6;

/**
 * Watches how the person scrolls a screen, so that a change of the room it
 * has (a bar opening above it, the tab shown again, the panel resized) can
 * put it back at the newest line without undoing a scroll up they made. A
 * resize moves the scroll position by itself, and that is not taken for
 * theirs.
 *
 * Only what scrolls is theirs: the wheel, Shift with a scrolling key, the
 * scroll bar pressed, a selection dragged. A key typed at the prompt or a
 * click that puts the cursor in the screen is not, or the bar opened a
 * moment after either would leave the screen where the resize put it, and
 * out of following from then on.
 */
export function followScrolling(held: Held) {
  const el = held.term.element;
  if (!el) return;
  const theirs = () => {
    held.scrollingUntil = performance.now() + 1000;
    // Scrolled while its room was still settling: from here the place is
    // the person's, and the change no longer puts the old one back.
    if (held.fitting) {
      held.fitting = false;
      held.pass = (held.pass ?? 0) + 1;
    }
  };
  el.addEventListener('wheel', theirs, { capture: true, passive: true });
  el.addEventListener('keydown', (e) => {
    if (e.shiftKey && SCROLL_KEYS.has(e.key)) theirs();
  }, { capture: true });
  // Where the pointer went down, while it is down: on the scroll bar (the
  // viewport itself, the text being a layer over the rest of it) the press
  // is a scroll; anywhere else it is one once it has become a drag, which
  // scrolls when a selection is pulled past the edge.
  let pressed: { x: number; y: number } | null = null;
  let dragging = false;
  el.addEventListener('pointerdown', (e) => {
    pressed = { x: e.clientX, y: e.clientY };
    const on = e.target as { classList?: { contains: (name: string) => boolean } } | null;
    dragging = !!on?.classList?.contains('xterm-viewport');
    if (dragging) theirs();
  }, { capture: true });
  el.addEventListener('pointermove', (e) => {
    if (!e.buttons) dragging = false;
    if (!e.buttons || !pressed) return;
    if (Math.abs(e.clientX - pressed.x) + Math.abs(e.clientY - pressed.y) >= DRAG_PX) {
      dragging = true;
      theirs();
    }
  }, { capture: true, passive: true });
  el.addEventListener('pointerup', () => { pressed = null; dragging = false; }, { capture: true, passive: true });
  const byHand = () => dragging || (held.scrollingUntil ?? 0) >= performance.now();
  const look = () => {
    if (!held.fitting && byHand()) lookAt(held);
  };
  // A wheel or the scroll bar moves the viewport element, which xterm does
  // not report as a scroll of its own; a key (Shift+Page Up) moves the
  // buffer, which it does.
  const bar = el.querySelector('.xterm-viewport');
  bar?.addEventListener('scroll', () => {
    if (held.fitting) return;
    if (!byHand()) {
      // Nobody's scroll: xterm's own, told late, which can move the view.
      settleAt(held);
      return;
    }
    // A wheel that rolls on is still the person's.
    held.scrollingUntil = Math.max(held.scrollingUntil ?? 0, performance.now() + 150);
    // xterm passes over one scroll after it placed the bar of a screen that
    // was hidden, and the view would stay where it was: it goes to the bar.
    const { viewportY, baseY } = held.term.buffer.active;
    const travel = bar.scrollHeight - bar.clientHeight;
    const line = travel > 0 && baseY > 0 ? Math.round((bar.scrollTop * baseY) / travel) : viewportY;
    if (line !== viewportY) held.term.scrollToLine(line);
    look();
  }, { passive: true });
  held.term.onScroll(look);
  // The scroll area can grow after the view was put at the newest line, the
  // bar then standing a line short of its end: put there as the size changes.
  const area = el.querySelector('.xterm-scroll-area');
  if (area && typeof ResizeObserver !== 'undefined') {
    new ResizeObserver(() => {
      if (!held.fitting && !byHand()) settleAt(held);
    }).observe(area);
  }
  // Typing brings the screen back to the prompt, as xterm itself does.
  held.term.onData(() => {
    held.pinned = true;
  });
}

/**
 * Keeps the box a selection is drawn with off the first row while the
 * selection itself is out of sight. xterm draws the box of a selection
 * scrolled out of view there, over letters it has nothing to do with, which
 * it hides: a line found and then scrolled away from left one behind.
 */
export function hideSelectionOutOfView(held: Held) {
  const { term } = held;
  const el = term.element;
  if (!el) return;
  const look = () => {
    const at = term.getSelectionPosition();
    const top = term.buffer.active.viewportY;
    el.classList.toggle('is-selection-away', Boolean(at) && (at!.end.y < top || at!.start.y >= top + term.rows));
  };
  term.onSelectionChange(look);
  term.onScroll(look);
  // Output pushing lines out of the scrollback, and a new size.
  term.onRender(look);
  el.querySelector('.xterm-viewport')?.addEventListener('scroll', look, { passive: true });
}

/** After a search has gone to a match: a view that is no longer at the
 *  newest line is the person's, who asked for that line, and stays there
 *  when the search's bar closes or anything else changes the room. */
export function followUnlessAway(held: Held) {
  lookAt(held);
}

/**
 * Puts the scroll bar back where the view is. A screen taken out of the
 * page, or hidden, loses the position of its scroll bar and not the lines
 * it shows: the prompt was drawn with the bar at the very top, so the wheel
 * did nothing upwards and jumped to the oldest line downwards. The bar is
 * put where the view's first line is: xterm reads that
 * position back as the line it already shows, and moves nothing. Moving the
 * view a line and back instead could leave the bar a line short, where the
 * frame between the two moves was the last one drawn.
 * Answers whether it had to.
 */
function setScrollBar(held: Held): boolean {
  const { viewportY, baseY } = held.term.buffer.active;
  const bar = held.term.element?.querySelector('.xterm-viewport');
  // Nothing to scroll, or no size to scroll in yet.
  if (!bar?.clientHeight || !baseY) return false;
  const travel = bar.scrollHeight - bar.clientHeight;
  const at = (travel * viewportY) / baseY;
  // The wheel stops between two lines, and a screen left scrolled up keeps
  // where it stopped; one at the newest line has its bar at the very end.
  const near = viewportY === baseY ? 1 : travel / baseY;
  if (travel <= 0 || Math.abs(bar.scrollTop - at) < near) return false;
  bar.scrollTop = at;
  return true;
}

/** Whether the view follows the newest line or was left further up by the
 *  person, and then where. */
function lookAt(held: Held) {
  const { viewportY, baseY, cursorY } = held.term.buffer.active;
  held.pinned = viewportY >= baseY;
  held.place?.dispose();
  held.place = held.pinned ? undefined : held.term.registerMarker(viewportY + held.term.rows - 1 - (baseY + cursorY));
}

/** The room of a screen starts to change. A scroll from here on is the
 *  change's own, also right after one of the person's, until they scroll
 *  again. */
function roomChanges(held: Held) {
  held.fitting = true;
  held.scrollingUntil = 0;
}

/** Puts a screen back at its place after its room changed: the newest line
 *  for one that follows it, the same last line for one scrolled up. */
function putBack(held: Held) {
  if (held.pinned !== false) {
    held.term.scrollToBottom();
    return;
  }
  const last = held.place?.line ?? -1;
  const first = Math.max(0, last - held.term.rows + 1);
  if (last >= 0 && held.term.buffer.active.viewportY !== first) held.term.scrollToLine(first);
}

/** The view and its scroll bar at the place of the screen. */
function settleAt(held: Held): boolean {
  const { viewportY, baseY } = held.term.buffer.active;
  if (held.pinned === false || viewportY !== baseY) putBack(held);
  return setScrollBar(held);
}

/** Puts a screen back at its place, now and once the change of its room
 *  has been drawn. Until then a scroll is the change's own and says nothing
 *  of where the person wants the screen. */
export function keepAtNewest(held: Held) {
  roomChanges(held);
  putBack(held);
  const pass = (held.pass = (held.pass ?? 0) + 1);
  requestAnimationFrame(() => {
    // A later change has its own pass, which ends this one's work too.
    if (held.pass !== pass) return;
    // The scroll a resize causes is told at the start of a frame, before
    // this; one frame more covers the scroll this pass itself makes.
    const here = terminals.get(held.id) === held;
    const moved = here && settleAt(held);
    const settled = () => {
      if (held.pass !== pass) return;
      if (here) settleAt(held);
      requestAnimationFrame(() => {
        if (held.pass === pass) held.fitting = false;
      });
    };
    // A scroll bar put back is moved in the next frame, and says so in the
    // one after: a frame more, and that scroll is still the change's own.
    if (moved) requestAnimationFrame(() => requestAnimationFrame(settled));
    else requestAnimationFrame(settled);
  });
}

/** Fits a screen to the room it has, a following one kept at its newest
 *  line. What the fit itself scrolls is the fit's. Throws, as the fit
 *  does, while the screen has no size. */
export function fitKeeping(held: Held) {
  roomChanges(held);
  try {
    held.fit.fit();
  } finally {
    keepAtNewest(held);
  }
}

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
  else if (ended?.credentialId || ended?.anySaved || ended?.console || ended?.telnet) line += `\x1b[2m${t('ssh.pressEnter')}\x1b[0m\r\n`;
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

/**
 * Opens a new session in the tab of one that ended: its screen, scrollback
 * and place kept, the screen re-keyed to the new session before the tab
 * is, so nothing in between takes it for a tab that has gone.
 */
export function reopenIn(tabId: string, newId: string, opened?: Parameters<ReturnType<typeof useStore.getState>['reopenSshTab']>[2]) {
  const held = terminals.get(tabId);
  if (held) {
    terminals.delete(tabId);
    held.id = newId;
    // A new session begins on a whole character.
    held.decoder = new TextDecoder();
    hold(held);
  }
  useStore.getState().reopenSshTab(tabId, newId, opened);
}

/**
 * The ended tab a new session to the same place opens in: same address,
 * port, protocol and way through, not a console. The one in front where it
 * is one of them, else the newest.
 */
export function endedTabFor(where: { address: string; port?: number; telnet?: boolean; server?: boolean; via?: string }): SshTab | undefined {
  const { sshSessions, sshActive } = useStore.getState();
  const same = sshSessions.filter((tab) =>
    tab.status === 'closed' && !tab.console && !terminals.get(tab.id)?.reconnecting &&
    tab.address === where.address && (tab.port ?? null) === (where.port ?? null) &&
    Boolean(tab.telnet) === Boolean(where.telnet) && Boolean(tab.server) === Boolean(where.server) && (tab.via?.address ?? null) === (where.via ?? null));
  return same.find((tab) => tab.id === sshActive) ?? same[same.length - 1];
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
      .find((n) => isDevice(n) && (n.data as { addresses?: { address: string }[] }).addresses?.some((a) => a.address === e.address));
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
