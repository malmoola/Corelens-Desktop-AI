import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useStore, type SshTab } from '../state/store';
import { dispose, followScrolling, hold, keepAtNewest, onSessionEvent, terminals, watchEarlyEnds, type Held } from './sshFeed';

/** A screen that only remembers what was written to it. */
function screen(id: string): { held: Held; written: () => string } {
  const lines: string[] = [];
  const held = {
    term: { write: (text: string) => { lines.push(text); }, dispose: () => undefined },
    colour: { pending: '', flush: () => '', feed: (text: string) => text },
    decoder: new TextDecoder(),
    id,
  } as unknown as Held;
  return { held, written: () => lines.join('') };
}

const tab = (id: string, more: Partial<SshTab> = {}): SshTab => ({ id, address: '192.0.2.10', label: 'EXAMPLE-SW', status: 'open', ...more });
const tabNow = (id: string) => useStore.getState().sshSessions.find((x) => x.id === id);
const bytes = (text: string) => btoa(text);

describe('a session that ends', () => {
  beforeEach(() => {
    for (const open of useStore.getState().sshSessions) dispose(open.id);
    useStore.setState({ sshSessions: [], sshActive: null });
    watchEarlyEnds();
  });

  // The page learns a session's id when the call that opened it answers. A
  // device that hung up before then had its hang-up dropped, and its tab
  // was opened reading "open" over a session that had gone.
  it('before its tab was opened is shown as closed, with why and what the device said', () => {
    onSessionEvent({ kind: 'data', id: 'ssh-early', bytes: bytes('% All lines are in use\r\n') });
    onSessionEvent({ kind: 'closed', id: 'ssh-early', reason: 'The device closed the session.' });
    useStore.getState().openSshTab(tab('ssh-early', { credentialId: 'cred-1' }));

    expect(tabNow('ssh-early')?.status).toBe('closed');
    expect(tabNow('ssh-early')?.reason).toBe('The device closed the session.');
    const { held, written } = screen('ssh-early');
    hold(held);
    expect(written()).toContain('% All lines are in use');
    expect(written()).toContain('The device closed the session.');
    expect(written()).toContain('Press Enter to reconnect.');
  });

  it('in an ended tab opened again is closed there too', () => {
    useStore.getState().openSshTab(tab('ssh-old', { credentialId: 'cred-1', status: 'closed' }));
    onSessionEvent({ kind: 'closed', id: 'ssh-new', reason: 'The device closed the session.' });
    useStore.getState().reopenSshTab('ssh-old', 'ssh-new');
    expect(tabNow('ssh-new')?.status).toBe('closed');
  });

  it('while its tab is open closes the tab, as before', () => {
    useStore.getState().openSshTab(tab('ssh-open', { credentialId: 'cred-1' }));
    const { held, written } = screen('ssh-open');
    hold(held);
    onSessionEvent({ kind: 'closed', id: 'ssh-open', reason: 'Closed.' });
    expect(tabNow('ssh-open')?.status).toBe('closed');
    expect(written()).toContain('Press Enter to reconnect.');
  });

  it('after its tab was closed by hand leaves nothing for a later tab of that id', () => {
    useStore.getState().openSshTab(tab('ssh-shut'));
    useStore.getState().forgetSshTab('ssh-shut');
    onSessionEvent({ kind: 'closed', id: 'ssh-shut', reason: 'Closed.' });
    useStore.getState().openSshTab(tab('ssh-shut'));
    expect(tabNow('ssh-shut')?.status).toBe('open');
  });

  // Nothing of a typed login is kept, so there is nothing to reconnect with.
  it('with a typed login says the login is typed again, not that Enter reconnects', () => {
    useStore.getState().openSshTab(tab('ssh-typed', { typed: true }));
    const { held, written } = screen('ssh-typed');
    hold(held);
    onSessionEvent({ kind: 'closed', id: 'ssh-typed', reason: 'The device closed the session.' });
    expect(written()).toContain('Press Enter to type the login again.');
    expect(written()).not.toContain('Press Enter to reconnect.');
  });

  it('over telnet with a typed login reconnects with the device asking', () => {
    useStore.getState().openSshTab(tab('telnet-typed', { typed: true, telnet: true }));
    const { held, written } = screen('telnet-typed');
    hold(held);
    onSessionEvent({ kind: 'closed', id: 'telnet-typed', reason: 'The device closed the session.' });
    expect(written()).toContain('Press Enter to reconnect.');
  });
});

/**
 * A screen as far as following the newest line goes: its element hears
 * what the person does, its viewport and the terminal tell of a scroll,
 * and where it is scrolled to is set by the test.
 */
function scrolling(id = 'ssh-follow') {
  type Listener = (e: Record<string, unknown>) => void;
  const heard = new Map<string, Listener[]>();
  const listen = (prefix: string) => (type: string, fn: Listener) => {
    heard.set(prefix + type, [...(heard.get(prefix + type) ?? []), fn]);
  };
  const at = { viewportY: 200, baseY: 200, cursorY: 9 };
  const scrolledDown: number[] = [];
  const onScroll: (() => void)[] = [];
  const onData: (() => void)[] = [];
  const viewport = { addEventListener: listen('viewport:'), classList: { contains: (name: string) => name === 'xterm-viewport' } };
  const held = {
    id,
    term: {
      element: { addEventListener: listen(''), querySelector: () => viewport },
      buffer: { active: at },
      onScroll: (fn: () => void) => { onScroll.push(fn); },
      onData: (fn: () => void) => { onData.push(fn); },
      rows: 10,
      // The line it is put on, kept as a number: nothing here trims lines.
      registerMarker: (fromCursor: number) => ({ line: at.baseY + at.cursorY + fromCursor, dispose: () => undefined }),
      scrollToLine: (y: number) => { at.viewportY = y; },
      scrollToBottom: () => { at.viewportY = at.baseY; scrolledDown.push(at.baseY); },
    },
  } as unknown as Held;
  followScrolling(held);
  const fire = (type: string, e: Record<string, unknown> = {}) => {
    for (const fn of heard.get(type) ?? []) fn(e);
  };
  return {
    held, viewport, scrolledDown, at,
    does: (type: string, e: Record<string, unknown> = {}) => fire(type, e),
    /** The screen is scrolled to `y` and says so, as a wheel or a resize makes it. */
    scrollsTo: (y: number) => { at.viewportY = y; fire('viewport:scroll'); for (const fn of onScroll) fn(); },
    types: () => { for (const fn of onData) fn(); },
  };
}

describe('a screen that follows its newest line', () => {
  let frames: (() => void)[] = [];
  const frame = () => { const now = frames; frames = []; for (const f of now) f(); };
  beforeEach(() => {
    frames = [];
    vi.stubGlobal('requestAnimationFrame', (fn: () => void) => { frames.push(fn); return frames.length; });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    terminals.clear();
  });

  it('stops following when the person scrolls up with the wheel, and follows again when they scroll back down', () => {
    const s = scrolling();
    s.does('wheel');
    s.scrollsTo(120);
    expect(s.held.pinned).toBe(false);
    s.does('wheel');
    s.scrollsTo(200);
    expect(s.held.pinned).toBe(true);
  });

  // Every key and every click counted as the person scrolling for a second,
  // so a bar opened just after a command was typed, or after the click that
  // put the cursor in the screen, left the screen where the resize put it.
  it('does not take a key typed at the prompt, or a click in the screen, for a scroll of theirs', () => {
    const s = scrolling();
    s.does('keydown', { key: 'a', shiftKey: false });
    s.does('keydown', { key: 'Enter', shiftKey: false });
    s.scrollsTo(120);
    expect(s.held.pinned).not.toBe(false);
    s.does('pointerdown', { clientX: 40, clientY: 40, target: { classList: { contains: () => false } } });
    s.does('pointermove', { clientX: 41, clientY: 40, buttons: 1 });
    s.does('pointerup');
    s.scrollsTo(100);
    expect(s.held.pinned).not.toBe(false);
  });

  it('takes Shift with a scrolling key, the scroll bar pressed and a selection dragged for theirs', () => {
    for (const theirs of [
      (s: ReturnType<typeof scrolling>) => s.does('keydown', { key: 'PageUp', shiftKey: true }),
      (s: ReturnType<typeof scrolling>) => s.does('pointerdown', { clientX: 300, clientY: 40, target: s.viewport }),
      (s: ReturnType<typeof scrolling>) => {
        s.does('pointerdown', { clientX: 40, clientY: 40, target: { classList: { contains: () => false } } });
        s.does('pointermove', { clientX: 40, clientY: 4, buttons: 1 });
      },
    ]) {
      const s = scrolling();
      theirs(s);
      s.scrollsTo(120);
      expect(s.held.pinned).toBe(false);
    }
  });

  it('takes a scroll while its room is changing for the change, even just after the wheel', () => {
    const s = scrolling('ssh-fit');
    terminals.set('ssh-fit', s.held);
    s.does('wheel');
    s.scrollsTo(200);
    keepAtNewest(s.held);
    // The resize moves the screen, in the frame the fit is drawn in.
    s.scrollsTo(150);
    expect(s.held.pinned).toBe(true);
    frame();
    expect(s.scrolledDown.length).toBe(2);
    s.scrollsTo(200);
    frame();
    // The room has settled: a scroll is theirs again.
    s.does('wheel');
    s.scrollsTo(90);
    expect(s.held.pinned).toBe(false);
    // And a screen they scrolled up is left there by the next change of room.
    keepAtNewest(s.held);
    frame();
    frame();
    expect(s.scrolledDown.length).toBe(2);
  });

  it('stays at the line it was scrolled up to, whatever moves it meanwhile', () => {
    const s = scrolling();
    terminals.set(s.held.id, s.held);
    s.does('wheel');
    s.scrollsTo(120);
    // Two rows less, with lines written meanwhile: the same last line on show.
    keepAtNewest(s.held);
    (s.held.term as unknown as { rows: number }).rows = 8;
    s.at.baseY = 230;
    s.scrollsTo(60);
    frame();
    expect(s.at.viewportY).toBe(122);
    frame();
    frame();
    frame();
    // A scroll nobody made, told after the change has settled.
    s.held.scrollingUntil = 0;
    s.scrollsTo(61);
    expect(s.at.viewportY).toBe(122);
    expect(s.held.pinned).toBe(false);
    terminals.delete(s.held.id);
  });

  it('follows again once something is typed', () => {
    const s = scrolling();
    s.does('wheel');
    s.scrollsTo(120);
    s.types();
    expect(s.held.pinned).toBe(true);
  });
});
