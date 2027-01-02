import { useCallback, useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';

import { JobStateNote } from './JobStateNote';
import { t } from '../i18n';
import { ApiCertificates, ASSISTANT_KINDS } from './ApiCertificates';
import { applyEvent, canCarryOn, costNote, diagnosisIdOf, groundingLine, isChatShortcut, itemsFromHistory, lacksKey, saysNoKey, tokens, withoutUnsent, withoutWaiting, type ChatItem, type KeyedProvider, type Table } from '../lib/aiChat';
import { agreeToSend, agreementFor } from '../lib/aiConsent';
import { CORNER, clampButton, clampSize, cornerRoom, inCorner, isDrag, nudgeSize, readPoint, readSize, resizeFrom, type Edge, type Point, type Size } from '../lib/aiChatFrame';
import { handleChip, rawLabel, resolvedLabel, splitHandles } from '../lib/cite';
import { copyable, oneLine, type TerminalAttachment } from '../lib/copilot';
import { fileStamp, saveExport, slug } from '../lib/exports';
import { SavedTo } from './ShowInFolder';
import { ipc, isDesktop, type AiSettingsDto, type AiUsage, type CiteResolved, type LibraryStatusDto } from '../lib/ipc';
import { keepQuestion, keptQuestion } from '../lib/unsentQuestion';
import { useStore } from '../state/store';
import { ChromeIcon, IconButton } from './chromeIcons';
import { OpenAppSettings } from './OpenAppSettings';

const DOCK_KEY = 'corelens.ai.chatDocked';
const RUNBOOKS_KEY = 'corelens.ai.runbooksOpen';
const SIZE_KEY = 'corelens.ai.chatSize';
const MAX_KEY = 'corelens.ai.chatMaximised';
const BUTTON_KEY = 'corelens.ai.buttonAt';

/** The size the window opens at before it has been resized. */
const FIRST_SIZE: Size = { w: 512, h: 640 };

function readKept(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function keep(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    // A per-viewer convenience; without storage it is simply not kept.
  }
}

/** The window's inner size, kept up to date as it changes. */
function useViewport(): Size {
  const [view, setView] = useState<Size>(() => ({ w: window.innerWidth, h: window.innerHeight }));
  useEffect(() => {
    const onResize = () => setView({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  }, []);
  return view;
}

/**
 * The floating Ask AI button. A press that moves is a drag: the button goes
 * where it is dropped, is remembered there, and is brought back inside the
 * window when the window shrinks. A press that does not move, Enter or
 * Space, opens the chat.
 */
/** What the closed chat's button says of the answer: nothing, that one is
 *  being worked on, that it waits for the engineer, that it has come, or
 *  that it stopped with an error. */
type ButtonMark = 'idle' | 'working' | 'waiting' | 'done' | 'failed';

/** The words for each mark; none for a button with nothing to say. */
function markWords(mark: ButtonMark): string | null {
  if (mark === 'working') return t('aiChat.mark.working');
  if (mark === 'waiting') return t('aiChat.mark.waiting');
  if (mark === 'done') return t('aiChat.mark.done');
  if (mark === 'failed') return t('aiChat.mark.failed');
  return null;
}

/**
 * Tells the window's furniture what room its bottom right corner keeps,
 * until released: the stylesheet reads the two lengths wherever something
 * reaches that corner, and the mark where a foot is drawn only for it.
 */
function keepCorner(room: Size): () => void {
  const root = document.documentElement;
  root.style.setProperty('--corner-w', `${room.w}px`);
  root.style.setProperty('--corner-h', `${room.h}px`);
  root.dataset.corner = 'kept';
  return () => {
    root.style.removeProperty('--corner-w');
    root.style.removeProperty('--corner-h');
    delete root.dataset.corner;
  };
}

function AskAiButton({ onOpen, mark, onCorner }: { onOpen: () => void; mark: ButtonMark; onCorner: (room: Size | null) => void }) {
  const words = markWords(mark);
  const view = useViewport();
  const ref = useRef<HTMLButtonElement>(null);
  const [kept, setKept] = useState<Point | null>(() => readPoint(readKept(BUTTON_KEY)));
  const [size, setSize] = useState<Size>({ w: 0, h: 0 });
  const [dragging, setDragging] = useState(false);
  const press = useRef<{ x: number; y: number; from: Point; moved: boolean } | null>(null);
  const swallowClick = useRef(false);

  // Its own size, kept current: what it says of an answer makes it wider,
  // and the interface's size makes all of it larger.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const r = el.getBoundingClientRect();
      setSize((s) => (s.w === r.width && s.h === r.height ? s : { w: r.width, h: r.height }));
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const resized = new ResizeObserver(measure);
    resized.observe(el);
    return () => resized.disconnect();
  }, []);

  // Where it was dragged to, or its corner: never dragged, dropped there, or
  // brought there by a window too small for the place it was dragged to.
  const place = kept ? clampButton(kept, size, view) : null;
  const at = place && size.w > 0 && !inCorner(place, size, view) ? place : null;
  const cornered = at === null;
  const room = cornerRoom(size);
  useLayoutEffect(() => {
    if (size.w > 0) onCorner(cornered ? { w: room.w, h: room.h } : null);
  }, [onCorner, cornered, size.w, room.w, room.h]);

  return (
    <button
      ref={ref}
      type="button"
      className={`cv-ask-ai${dragging ? ' is-dragging' : ''}${mark === 'idle' ? '' : ` is-${mark}`}`}
      data-action="ask-ai"
      data-mark={mark}
      data-place={at ? 'dragged' : 'corner'}
      title={words ? `${words}. ${t('aiChat.open')}` : t('aiChat.open')}
      style={at ? { left: at.x, top: at.y } : { right: CORNER.right, bottom: CORNER.bottom }}
      onPointerDown={(e) => {
        swallowClick.current = false;
        if (e.button !== 0) return;
        const r = e.currentTarget.getBoundingClientRect();
        press.current = { x: e.clientX, y: e.clientY, from: { x: r.left, y: r.top }, moved: false };
        // Held from the press, so a quick drag whose first move already
        // leaves the button still reaches it.
        e.currentTarget.setPointerCapture?.(e.pointerId);
      }}
      onPointerMove={(e) => {
        const p = press.current;
        if (!p) return;
        const dx = e.clientX - p.x;
        const dy = e.clientY - p.y;
        if (!p.moved && !isDrag(dx, dy)) return;
        if (!p.moved) {
          p.moved = true;
          setDragging(true);
        }
        setKept(clampButton({ x: p.from.x + dx, y: p.from.y + dy }, size, view));
      }}
      onPointerUp={(e) => {
        const p = press.current;
        press.current = null;
        if (!p?.moved) return;
        setDragging(false);
        swallowClick.current = true;
        const dropped = clampButton({ x: p.from.x + e.clientX - p.x, y: p.from.y + e.clientY - p.y }, size, view);
        // Dropped at the corner it is the corner's again, and no place is kept.
        const home = inCorner(dropped, size, view);
        setKept(home ? null : dropped);
        keep(BUTTON_KEY, home ? null : JSON.stringify(dropped));
      }}
      onPointerCancel={() => {
        press.current = null;
        setDragging(false);
      }}
      onClick={(e) => {
        // The click that ends a drag is not a request to open; a click from
        // the keyboard (no pointer, so no detail) always is.
        if (swallowClick.current && e.detail !== 0) {
          swallowClick.current = false;
          return;
        }
        onOpen();
      }}
    >
      <ChromeIcon name="chat" />
      <span>{t('aiChat.button')}</span>
      {words && <span className="cv-ask-ai-mark" data-hint="ask-ai-mark" role="status">{words}</span>}
    </button>
  );
}

function remembered(key = DOCK_KEY): boolean {
  try {
    return localStorage.getItem(key) === '1';
  } catch {
    return false;
  }
}

function remember(key: string, on: boolean) {
  try {
    localStorage.setItem(key, on ? '1' : '0');
  } catch {
    // A per-viewer convenience; without storage it is simply not kept.
  }
}

/**
 * Ask AI: a floating button, bottom right, and the chat it opens.
 *
 * The conversation belongs to the project open in the window and is kept
 * by Rust; this panel draws it, sends the engineer's message and Stop, and
 * draws each turn as its events arrive. It never holds a key and never
 * talks to a provider: Rust does, from the tool layer MCP uses.
 *
 * `room`: the widest it may be docked to the right, where it is a column of
 * the window; 0 where the window is too narrow for one, and it floats.
 */
export function AiChat({ room }: { room: number }) {
  const open = useStore((s) => s.aiChatOpen);
  const setOpen = useStore((s) => s.setAiChatOpen);
  const buttonShown = useStore((s) => s.settings.askAiButton);
  const context = useStore((s) => s.aiChatContext);
  const projectId = useStore((s) => s.meta?.id ?? null);
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const changes = useStore((s) => s.aiChanges);
  const openApproval = useStore((s) => s.openApproval);
  const [docked, setDocked] = useState(() => remembered());
  const [maximised, setMaximised] = useState(() => remembered(MAX_KEY));
  // The window's bottom right corner is the button's while it sits there,
  // and stays kept while the chat is open in the button's place: what
  // keeps the room clear does not move each time the chat opens or closes.
  const [corner, setCorner] = useState<Size | null>(null);
  const sayCorner = useCallback((room: Size | null) => {
    setCorner((was) => (was?.w === room?.w && was?.h === room?.h ? was : room));
  }, []);
  // Docked beside the workspace, the corner is the chat's own and nothing
  // of the workspace reaches it.
  const docks = projectId !== null && open && docked && !maximised && room > 0;
  const cornerW = projectId && buttonShown && !docks ? corner?.w ?? 0 : 0;
  const cornerH = projectId && buttonShown && !docks ? corner?.h ?? 0 : 0;
  useLayoutEffect(() => (cornerW > 0 ? keepCorner({ w: cornerW, h: cornerH }) : undefined), [cornerW, cornerH]);
  const [items, setItems] = useState<ChatItem[]>([]);
  const [session, setSession] = useState<AiUsage>({ inputTokens: 0, outputTokens: 0 });
  const [turn, setTurn] = useState<AiUsage | null>(null);
  const [running, setRunning] = useState(false);
  // A question is on its way to Rust: set at once, before anything is
  // waited for, so a second Enter or a second click sends nothing.
  const [sending, setSending] = useState(false);
  const sendingNow = useRef(false);
  // What the event listener knows, for a read of the history that returns
  // after it: whether a turn runs, and which project the items are of.
  const runningNow = useRef(false);
  const loadedFor = useRef<string | null>(null);
  // Counts the turns that began or ended, so a read of the history can
  // tell that one did while it was under way.
  const turnMarks = useRef(0);
  // Whether the conversation is followed to its end as it grows: yes until
  // the engineer scrolls up to read, and again once they are back at the end.
  const pinned = useRef(true);
  // What the button of the closed chat says about the answer.
  const [mark, setMark] = useState<ButtonMark>('idle');
  const [text, setText] = useState('');
  const noKeySaid = useRef<HTMLParagraphElement>(null);
  const [settings, setSettings] = useState<AiSettingsDto | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  // Where the last export of the conversation or an answer went.
  const [written, setWritten] = useState<string | null>(null);
  const [showRunbooks, setShowRunbooks] = useState(() => remembered(RUNBOOKS_KEY));
  const [library, setLibrary] = useState<LibraryStatusDto | null>(null);
  const [attaching, setAttaching] = useState(false);
  const view = useViewport();
  const [size, setSize] = useState<Size>(() => readSize(readKept(SIZE_KEY)) ?? FIRST_SIZE);
  // "New conversation" asks once before the conversation is cleared.
  const [confirmNew, setConfirmNew] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);

  const load = useCallback(async () => {
    const asked = useStore.getState().meta?.id ?? null;
    const marks = turnMarks.current;
    try {
      const h = await ipc.aiChatHistory();
      // Another project was opened while this was read: it is not this
      // project's conversation.
      if ((useStore.getState().meta?.id ?? null) !== asked) return;
      // A turn began or ended while this was read: the events are newer
      // than what was read.
      const moved = turnMarks.current !== marks;
      // The items of a turn that is running are already here, drawn from
      // its events as they came: the history holds less (a reply is kept
      // only once it is whole), so replacing them would drop the start of
      // the answer. They are replaced when the project is another one, or
      // when no turn runs.
      const followed = loadedFor.current === asked && (h.running || moved);
      if (!followed) {
        setItems(itemsFromHistory(h.rows, t('aiChat.carriedOn'), { notes: h.notes, stopped: t('aiChat.stopped'), streaming: h.streaming, waiting: h.waiting }));
        loadedFor.current = asked;
      }
      setSession(h.session);
      const runs = moved ? runningNow.current : h.running;
      runningNow.current = runs;
      setRunning(runs);
      setSettings(await ipc.aiSettings());
    } catch (e) {
      setProblem(String(e));
    }
  }, []);

  // The documents attached here, the runbooks and how far each Part got:
  // read when the chat opens, and again when a turn ends, since the chat
  // records steps as it goes.
  const loadLibrary = useCallback(async () => {
    try {
      setLibrary(await ipc.libraryStatus());
    } catch (e) {
      setProblem(String(e));
    }
  }, []);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    if (open) void loadLibrary();
  }, [open, projectId, running, loadLibrary]);

  // Another project: nothing drawn for the one before belongs to it. What
  // it has is read when its chat is opened, with the reply a turn of its
  // own is writing.
  useEffect(() => {
    if (loadedFor.current === null || loadedFor.current === projectId) return;
    loadedFor.current = null;
    runningNow.current = false;
    setItems([]);
    setRunning(false);
    setTurn(null);
    setMark('idle');
  }, [projectId]);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    if (open) void load();
  }, [open, projectId, load]);

  useEffect(() => {
    // A listener that arrives after the effect was cleaned up (React runs
    // it twice in development) removes itself, or every event is drawn
    // twice.
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc.onAiChat((e) => {
      if (e.projectId !== useStore.getState().meta?.id) return;
      // The button of a closed chat says how the answer stands; an open
      // chat shows it.
      const closed = !useStore.getState().aiChatOpen;
      if (e.kind === 'started' || e.kind === 'done' || e.kind === 'error' || e.kind === 'stopped') turnMarks.current += 1;
      if (e.kind === 'started') {
        runningNow.current = true;
        setRunning(true);
        setTurn(null);
        setMark('working');
      } else if (e.kind === 'done') {
        runningNow.current = false;
        setRunning(false);
        setTurn(e.usage);
        setSession(e.session);
        setMark(closed ? 'done' : 'idle');
      } else if (e.kind === 'error' || e.kind === 'stopped') {
        runningNow.current = false;
        setRunning(false);
        setMark(closed && e.kind === 'error' ? 'failed' : 'idle');
      } else if (e.kind === 'waiting') {
        setMark(e.forYou ? 'waiting' : 'working');
      } else if (e.kind !== 'stopping') {
        // Anything else is the turn at work (a stop that waits for a
        // change leaves it running, and its Stop button with it).
        setMark('working');
      }
      setItems((list) => (e.kind === 'stopped' ? [...withoutWaiting(list), { kind: 'notice', text: t('aiChat.stopped'), tone: 'info' }] : applyEvent(list, e)));
    }).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  // Ctrl+Shift+A opens and closes it, wherever the focus is.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!isChatShortcut(e)) return;
      e.preventDefault();
      setOpen(!useStore.getState().aiChatOpen);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [setOpen]);

  // The conversation is followed to its end as it grows, unless the
  // engineer has scrolled up to read: then it stays where they put it. A
  // chat that opens shows its end.
  useEffect(() => {
    if (!open) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- the button's mark is read once the chat is open, and cleared
    setMark((m) => (m === 'done' || m === 'failed' ? 'idle' : m));
    pinned.current = true;
  }, [open]);
  useEffect(() => {
    if (pinned.current) body.current?.scrollTo({ top: body.current.scrollHeight });
  }, [items, open]);

  useEffect(() => {
    if (open) input.current?.focus();
  }, [open, context]);

  // What is in the box, and what it is about, is kept with this project as
  // it is written, and let go once it is sent or cleared: however the chat is
  // left, it is there when the project is opened again.
  const boxOf = useRef<string | null>(null);
  /** What is in the box was written by another panel, and the box was not
   *  emptied since. Kept with it, so it is still so when it comes back. */
  const drafted = useRef(false);
  useEffect(() => {
    if (projectId && boxOf.current === projectId) keepQuestion(projectId, { text, context, drafted: drafted.current });
  }, [projectId, text, context]);
  // Before the box is this project's it is given what was kept for it.
  useEffect(() => {
    if (boxOf.current === projectId) return;
    boxOf.current = projectId;
    drafted.current = projectId ? keptQuestion(projectId)?.drafted === true : false;
    setText(projectId ? useStore.getState().takeUnsentQuestion(projectId) : '');
  }, [projectId]);
  // A question another panel wrote for the engineer to send (or edit).
  const draft = useStore((s) => s.aiChatDraft);
  useEffect(() => {
    if (draft === null) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setText(draft);
    drafted.current = true;
    useStore.setState({ aiChatDraft: null });
  }, [draft]);

  const dock = (on: boolean) => {
    setDocked(on);
    remember(DOCK_KEY, on);
  };

  const toggleMaximised = () => {
    setMaximised(!maximised);
    remember(MAX_KEY, !maximised);
  };

  // The window's size: what was kept, fitted to the window as it is now,
  // and docked to the room there is beside the workspace.
  const floating = clampSize(size, view);
  const shown = docks ? { w: Math.min(floating.w, room), h: floating.h } : floating;
  const besideW = docks ? shown.w : 0;
  useLayoutEffect(() => {
    useStore.setState({ aiChatBeside: besideW });
  }, [besideW]);
  useLayoutEffect(() => () => useStore.setState({ aiChatBeside: 0 }), []);
  const startResize = (edge: Edge) => (e: ReactPointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const [x0, y0] = [e.clientX, e.clientY];
    let last = shown;
    const move = (ev: PointerEvent) => {
      last = resizeFrom(shown, edge, ev.clientX - x0, ev.clientY - y0, view);
      if (docks) last = { w: Math.min(last.w, room), h: size.h };
      setSize(last);
    };
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', up);
      keep(SIZE_KEY, JSON.stringify(last));
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', up);
  };
  const nudge = (key: string) => {
    const next = nudgeSize(shown, key, view);
    if (!next) return false;
    // Docked, the window is as tall as the screen: only its width changes.
    const kept = docks ? { w: Math.min(next.w, room), h: size.h } : next;
    setSize(kept);
    keep(SIZE_KEY, JSON.stringify(kept));
    return true;
  };

  // A document picked in the system's file dialog, by Rust, and read on
  // this computer. Nothing is sent: the assistant reads it only when a
  // question is asked.
  const attach = async () => {
    setProblem(null);
    setAttaching(true);
    try {
      const now = await ipc.libraryAttach();
      if (now) setLibrary(now);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setAttaching(false);
    }
  };
  const detach = async (name: string) => {
    setProblem(null);
    try {
      setLibrary(await ipc.libraryDetach(name));
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  const toggleRunbooks = () => {
    setShowRunbooks(!showRunbooks);
    remember(RUNBOOKS_KEY, !showRunbooks);
  };

  const send = async (asked?: string, terminal?: { attachment: TerminalAttachment; label: string }) => {
    const q = (asked ?? text).trim();
    if (!q || running || sendingNow.current) return;
    sendingNow.current = true;
    setSending(true);
    try {
      await sendOnce(q, asked, terminal);
    } finally {
      sendingNow.current = false;
      setSending(false);
    }
  };

  const sendOnce = async (q: string, asked?: string, terminal?: { attachment: TerminalAttachment; label: string }) => {
    setProblem(null);
    setWritten(null);
    // Read now, not when the panel opened: the provider or its address may
    // have been changed in Settings since. Where nobody has agreed to what
    // is chosen now, the question is asked first and nothing is sent on a no.
    try {
      const now = await ipc.aiSettings();
      if (now) setSettings(now);
      if (now && now.chatEnabled && !now.agreed) {
        const named = agreementFor(now, now.provider);
        if (!(await agreeToSend(now, now.provider, t('aiAgree.yesSend')))) return;
        // Refused where what is chosen is no longer what the question named.
        setSettings(await ipc.aiSettingSet('aiChatAgreed', named));
      }
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      return;
    }
    const written = asked === undefined && drafted.current;
    const shown = terminal ? `${q}\n${t('copilot.attached', { what: terminal.label })}` : context ? `[About: ${context}]\n${q}` : q;
    setItems((list) => [...list, { kind: 'user', text: shown }]);
    if (asked === undefined) {
      setText('');
      drafted.current = false;
    }
    // The engineer's own question is always shown.
    pinned.current = true;
    try {
      await ipc.aiChatSend(q, terminal ? null : context, terminal?.attachment ?? null, written);
      useStore.setState({ aiChatContext: null });
    } catch (e) {
      // Refused before a turn began (the licence, a key, a question still
      // being answered): the question was not asked, so it leaves the
      // conversation and goes back in the box. Whether a turn runs is not
      // this refusal's to say: one may be running, with its Stop button.
      const said = e instanceof Error ? e.message : String(e);
      // Refused for want of a key, which the conversation's first lines
      // already say, with the way to Settings: they are brought into view
      // and it is not said a second time.
      if (saysNoKey(said) && noKeySaid.current) {
        pinned.current = false;
        noKeySaid.current.scrollIntoView({ block: 'nearest' });
      } else {
        setProblem(said);
      }
      setItems((list) => withoutUnsent(list, shown));
      if (asked === undefined) {
        setText((now) => {
          if (now.trim()) return now;
          drafted.current = written;
          return q;
        });
      }
    }
  };

  // Goes on from where the last turn stopped, after an error or a Stop:
  // nothing is asked again, and what the tools returned is kept.
  const carryOn = async () => {
    if (running || sendingNow.current) return;
    sendingNow.current = true;
    setSending(true);
    setProblem(null);
    pinned.current = true;
    try {
      await ipc.aiChatResume();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      sendingNow.current = false;
      setSending(false);
    }
  };

  // A question from the terminal: sent as soon as the chat is open and
  // free, with the session's lines named by their numbers only.
  const ask = useStore((s) => s.aiChatAsk);
  const sendLatest = useRef(send);
  useEffect(() => {
    sendLatest.current = send;
  });
  useEffect(() => {
    if (!open || !ask || running) return;
    useStore.setState({ aiChatAsk: null });
    void sendLatest.current(ask.text, { attachment: ask.attachment, label: ask.label });
  }, [open, ask, running]);

  // A project keeps one conversation: a new one begins where this one is
  // cleared from its record, as Settings → AI clears it.
  const startNew = async () => {
    setConfirmNew(false);
    setProblem(null);
    try {
      await ipc.aiChatClear(false);
      setItems([]);
      setTurn(null);
      setSession({ inputTokens: 0, outputTokens: 0 });
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  // The conversation, or one answer, as Markdown through the save dialog.
  // Rust builds it from what is kept and masks secrets in it.
  const exportMarkdown = async (answer: string | null) => {
    setProblem(null);
    setWritten(null);
    try {
      const md = await ipc.aiChatExport(answer);
      // One answer is one of many, and a conversation is cleared for the
      // next one: each file has a name of its own, so that in an export
      // folder the last one saved does not replace the one before it.
      setWritten(await saveExport(`${slug(projectName)}-${answer === null ? 'ai-conversation' : 'ai-answer'}-${fileStamp()}.md`, md, 'text/markdown', useStore.getState().settings.exportFolder));
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  // Rust says when the turn has stopped (`stopped`), which is later than
  // now while an approved change is being carried out: until then the turn
  // runs and its Stop button stays. Only where there was no turn to stop
  // is the panel's own word for it corrected here.
  const stopTurn = async () => {
    try {
      const was = await ipc.aiChatStop();
      if (!was) {
        runningNow.current = false;
        setRunning(false);
      }
    } catch (e) {
      setProblem(String(e));
    }
  };

  if (!projectId) return null;
  if (!open && !buttonShown) return null;
  if (!open) return <AskAiButton onOpen={() => setOpen(true)} mark={mark} onCorner={sayCorner} />;
  const off = settings !== null && !settings.chatEnabled;
  // On, with no key kept for a provider that takes none without one:
  // said where "off" is said, with the same way to Settings.
  const noKey = settings !== null && !off && lacksKey(settings);
  // Off, there is no provider a question would go to, so none is named;
  // what a conversation used is still said once it used something.
  const model = settings && !off ? `${settings.provider} · ${settings.models[settings.provider]}` : '';
  const used = session.inputTokens + session.outputTokens > 0 || turn !== null;
  const costWords = { unknown: t('aiChat.priceUnknown'), cached: (n: string) => t('aiChat.fromCache', { n }) };
  const attachedDocs = library?.documents.filter((d) => d.attached) ?? [];
  // Docked, its width is the window's column (App), which it asked for.
  const frame = maximised || docks ? undefined : { width: shown.w, height: shown.h };
  return (
    <section
      className={`cv-ai-chat${docks ? ' is-docked' : ''}${maximised ? ' is-maximised' : ''}`}
      style={frame}
      data-region="ai-chat"
      aria-label={t('aiChat.title')}
      // A press anywhere in it puts the keyboard in it: left on the page, the
      // next key went to the diagram.
      tabIndex={-1}
    >
      {!maximised && (
        <>
          <div className="cv-ai-chat-edge is-left" aria-hidden="true" data-region="ai-chat-edge-left" onPointerDown={startResize('left')} />
          {!docks && <div className="cv-ai-chat-edge is-top" aria-hidden="true" data-region="ai-chat-edge-top" onPointerDown={startResize('top')} />}
          <button
            type="button"
            className="cv-ai-chat-grip"
            data-region="ai-chat-grip"
            title={t('aiChat.resize')}
            aria-label={t('aiChat.resize')}
            onPointerDown={startResize(docks ? 'left' : 'corner')}
            onKeyDown={(e) => {
              if (nudge(e.key)) e.preventDefault();
            }}
          />
        </>
      )}
      <header className="cv-ai-chat-head">
        <strong>{t('aiChat.title')}</strong>
        {model && <span className="cv-help cv-ai-chat-model" data-hint="ai-chat-model">{model}</span>}
        {(!off || used) && (
          <span className="cv-help" data-hint="ai-chat-tokens" title={t('aiChat.tokensHint')}>
            {turn ? t('aiChat.turnTokens', { input: tokens(turn.inputTokens), output: tokens(turn.outputTokens) }) + costNote(turn, costWords) + ' · ' : ''}
            {t('aiChat.sessionTokens', { input: tokens(session.inputTokens), output: tokens(session.outputTokens) }) + costNote(session, costWords)}
          </span>
        )}
        <span className="cv-ai-chat-tools">
          <IconButton icon="plus" label={t('aiChat.newConversation')} disabled={running || items.length === 0} onClick={() => setConfirmNew(true)} region="ai-chat-new" />
          <IconButton icon="export" label={t('aiChat.exportConversation')} disabled={running || items.length === 0} onClick={() => void exportMarkdown(null)} region="ai-chat-export" />
          <IconButton icon="attach" label={t('aiChat.attach')} disabled={attaching || !isDesktop} onClick={() => void attach()} region="ai-chat-attach" />
          <IconButton icon="page" label={t('runbooks.toggle')} pressed={showRunbooks} onClick={toggleRunbooks} region="ai-chat-runbooks" />
          <IconButton icon="maximise" label={t('aiChat.maximise')} pressed={maximised} onClick={toggleMaximised} region="ai-chat-maximise" />
          {/* Chosen docked in a window too narrow for it, it floats until the
              window is wide enough; the button says which it is. */}
          <IconButton icon={docks ? 'pop-out' : 'pin'} label={docks ? t('aiChat.float') : room > 0 ? t('aiChat.dock') : t('aiChat.dockNoRoom')} disabled={room === 0}
            onClick={() => {
              if (maximised) toggleMaximised();
              dock(!docks);
            }} region="ai-chat-dock" />
          <IconButton icon="hide" label={t('aiChat.collapse')} shortcut="Ctrl+Shift+A" onClick={() => setOpen(false)} region="ai-chat-collapse" />
        </span>
      </header>
      {confirmNew && (
        <div className="cv-ai-chat-confirm" role="alertdialog" aria-label={t('aiChat.newConversation')} data-region="ai-chat-new-confirm">
          <span>{t('aiChat.newConversationAsk')}</span>
          <button type="button" className="cv-btn cv-btn-small" data-action="ai-chat-new-yes" disabled={running} onClick={() => void startNew()}>{t('aiChat.newConversationYes')}</button>
          <button type="button" className="cv-btn cv-btn-small" data-action="ai-chat-new-no" onClick={() => setConfirmNew(false)}>{t('aiChat.newConversationNo')}</button>
        </div>
      )}
      {showRunbooks && (
        <Runbooks
          library={library}
          busy={running || sending || off || noKey}
          onStart={(q) => void send(q)}
          onReset={async (doc, part) => {
            try {
              setLibrary(await ipc.runbookStepSet(doc, part, null, 'pending'));
            } catch (e) {
              setProblem(String(e));
            }
          }}
        />
      )}
      <JobStateNote changed={items.length} />
      <ApiCertificates only={ASSISTANT_KINDS} watch={`${items.length}|${running}`} />
      <div
        className="cv-ai-chat-body"
        ref={body}
        data-region="ai-chat-body"
        aria-live="polite"
        onScroll={(e) => {
          const el = e.currentTarget;
          pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight <= 40;
        }}
      >
        {off && <p className="cv-help" data-hint="ai-chat-off">{t('aiChat.off')}</p>}
        {noKey && settings && <p className="cv-help" data-hint="ai-chat-no-key" ref={noKeySaid}>{t('aiChat.noKey', { what: t(`aiChat.keyOf.${settings.provider as KeyedProvider}`) })}</p>}
        {(off || noKey) && (
          <p className="cv-open-settings">
            <OpenAppSettings section="ai" fromChat part={noKey ? 'ai-providers' : undefined} />
            {/* What pressing it does, in words: a tooltip alone is not seen. */}
            <span className="cv-help" data-hint="ai-chat-settings-leaves">{t('aiChat.settingsLeaves')}</span>
          </p>
        )}
        {!off && !noKey && items.length === 0 && <p className="cv-help">{t('aiChat.empty')}</p>}
        {items.map((item, i) => (
          <Item key={i} item={item} projectId={projectId} changes={changes} onOpenApproval={openApproval} onExport={running && i === items.length - 1 ? undefined : (answer) => void exportMarkdown(answer)} />
        ))}
        {running && <p className="cv-help cv-ai-chat-running" data-hint="ai-chat-running">{t('aiChat.thinking')}</p>}
        {!running && !off && canCarryOn(items, t('aiChat.stopped')) && (
          <p className="cv-ai-chat-carry-on">
            <button type="button" className="cv-btn cv-btn-small" data-action="ai-chat-carry-on" disabled={sending} title={t('aiChat.carryOnTitle')} onClick={() => void carryOn()}>
              {t('aiChat.carryOn')}
            </button>
          </p>
        )}
      </div>
      {problem && <p className="cv-help cv-update-problem cv-ai-chat-problem" role="alert" data-hint="ai-chat-problem">{problem}</p>}
      {written && <div className="cv-ai-chat-problem"><SavedTo path={written} /></div>}
      <footer className="cv-ai-chat-foot">
        <p className="cv-help cv-ai-chat-caution" data-hint="ai-chat-caution">{t('aiChat.caution')}</p>
        {attachedDocs.length > 0 && (
          <div className="cv-ai-chat-attached" data-region="ai-chat-attached">
            <p className="cv-help" data-hint="ai-chat-attached-hint">{t('aiChat.attachedHint')}</p>
            <ul>
              {attachedDocs.map((d) => (
                <li key={d.name} className={`cv-ai-chat-doc${d.error ? ' is-error' : ''}`} data-doc={d.name}>
                  <ChromeIcon name="attach" />
                  <code>{d.name}</code>
                  {d.runbook && <span className="cv-docs-badge" data-hint="ai-chat-attached-runbook">{t('docs.runbook', { count: d.parts.length })}</span>}
                  {d.error && <span className="cv-help cv-update-problem">{t('docs.unreadable', { why: d.error })}</span>}
                  <IconButton icon="x" label={t('aiChat.removeAttached', { name: d.name })} onClick={() => void detach(d.name)} region="ai-chat-detach" />
                </li>
              ))}
            </ul>
          </div>
        )}
        {context && (
          <span className="cv-ai-chat-context" data-field="ai-chat-context">
            {t('aiChat.about', { what: context })}
            <IconButton icon="x" label={t('aiChat.dropContext')} onClick={() => useStore.setState({ aiChatContext: null })} />
          </span>
        )}
        <textarea
          ref={input}
          className="cv-input cv-ai-chat-input"
          data-field="ai-chat-input"
          rows={3}
          value={text}
          // Written while the chat is off as well: the question waits, and
          // Send, which is off, says why. Never disabled: a key typed at a
          // disabled box is the window's, and was taken for the diagram's.
          readOnly={!isDesktop}
          placeholder={t('aiChat.placeholder')}
          onChange={(e) => {
            if (!e.target.value) drafted.current = false;
            setText(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              // Send is off, and says why: Enter says no more than it does.
              if (noKey) noKeySaid.current?.scrollIntoView({ block: 'nearest' });
              else if (!off && isDesktop) void send();
            }
          }}
        />
        {running ? (
          <button type="button" className="cv-btn cv-btn-stop" data-action="ai-chat-stop" onClick={() => void stopTurn()}>
            {t('aiChat.stop')}
          </button>
        ) : (
          <span className="cv-ai-chat-go">
            {/* Why it is off, beside it: a question can be written, and waits. */}
            {(off || noKey) && <span className="cv-help" id="ai-chat-send-why" data-hint="ai-chat-send-why">{t(off ? 'aiChat.sendOff' : 'aiChat.sendNoKey')}</span>}
            <button type="button" className="cv-btn cv-btn-primary" data-action="ai-chat-send" disabled={off || noKey || sending || !text.trim()} aria-describedby={off || noKey ? 'ai-chat-send-why' : undefined} onClick={() => void send()}>
              {t('aiChat.send')}
            </button>
          </span>
        )}
      </footer>
    </section>
  );
}

/** The project's runbooks, each Part with how far it got and a button
 *  that asks the chat to start or continue it. */
function Runbooks({ library, busy, onStart, onReset }: { library: LibraryStatusDto | null; busy: boolean; onStart: (q: string) => void; onReset: (doc: string, part: string) => void }) {
  if (!library) return <div className="cv-ai-runbooks" data-region="ai-runbooks" />;
  const books = library.documents.filter((d) => d.runbook);
  const noFolder = !library.folders.project && !library.folders.library && !library.documents.some((d) => d.attached);
  return (
    <div className="cv-ai-runbooks" data-region="ai-runbooks">
      {noFolder && <p className="cv-help" data-hint="runbooks-no-folder">{t('runbooks.noFolder')}</p>}
      {!noFolder && books.length === 0 && <p className="cv-help" data-hint="runbooks-none">{t('runbooks.none')}</p>}
      {books.map((d) => (
        <div key={d.name} className="cv-ai-runbook" data-runbook={d.name}>
          <div className="cv-ai-runbook-title">
            <strong>{d.runbook}</strong> <span className="cv-help">{d.name}</span>
          </div>
          <ul>
            {d.parts.map((p) => {
              const started = p.done > 0 || p.failed > 0;
              const finished = p.next === null;
              return (
                <li key={p.label} data-part={p.label} className={finished ? 'is-done' : p.failed ? 'is-failed' : ''}>
                  <span className="cv-ai-runbook-part" title={p.title}>{p.label}</span>
                  <span className="cv-help" data-hint="runbook-progress">
                    {t('runbooks.progress', { done: p.done, steps: p.steps })}
                    {p.failed > 0 && <> · {t('runbooks.failed', { count: p.failed })}</>}
                  </span>
                  {!finished && (
                    <button
                      type="button"
                      className="cv-btn cv-btn-small"
                      data-action={started ? 'runbook-continue' : 'runbook-start'}
                      disabled={busy}
                      onClick={() => onStart(started && p.next ? t('runbooks.continueAsk', { part: p.label, doc: d.name, step: p.next }) : t('runbooks.startAsk', { part: p.label, doc: d.name }))}
                    >
                      {started ? t('runbooks.continue') : t('runbooks.start')}
                    </button>
                  )}
                  {started && (
                    <button type="button" className="cv-btn cv-btn-small" data-action="runbook-reset" disabled={busy} onClick={() => onReset(d.name, p.label)}>
                      {t('runbooks.again')}
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
      ))}
      {books.length > 0 && <p className="cv-help">{t('runbooks.hint')}</p>}
    </div>
  );
}

function TableView({ table }: { table: Table }) {
  return (
    <div className="cv-ai-chat-table">
      <table>
        <thead>
          <tr>
            {table.columns.map((c) => (
              <th key={c}>{c}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {table.rows.slice(0, 200).map((r, i) => (
            <tr key={i}>
              {r.map((c, j) => (
                <td key={j}>{c}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

type Opened = { handle: string; resolved: CiteResolved | null; error: string | null };

/** What the model wrote, its evidence handles as chips that say where each
 *  fact came from when opened. */
function Answer({ text, projectId, onExport }: { text: string; projectId: string; onExport?: (text: string) => void }) {
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const [opened, setOpened] = useState<Opened | null>(null);
  const open = async (handle: string) => {
    if (opened?.handle === handle) {
      setOpened(null);
      return;
    }
    setOpened({ handle, resolved: null, error: null });
    try {
      const resolved = await ipc.citeResolve(projectId, handle);
      setOpened((o) => (o?.handle === handle ? { handle, resolved, error: null } : o));
    } catch (e) {
      setOpened((o) => (o?.handle === handle ? { handle, resolved: null, error: e instanceof Error ? e.message : String(e) } : o));
    }
  };
  const raw = opened?.resolved?.state === 'found' ? opened.resolved.raw : null;
  return (
    <div className="cv-ai-msg is-assistant" data-kind="assistant">
      {onExport && text.trim() && (
        <span className="cv-ai-msg-tools">
          <IconButton icon="export" label={t('aiChat.exportAnswer')} onClick={() => onExport(text)} region="ai-chat-export-answer" />
        </span>
      )}
      {splitHandles(text).map((part, i) =>
        'handle' in part ? (
          <button
            key={i}
            type="button"
            className={`cv-cite-chip${opened?.handle === part.handle ? ' is-open' : ''}`}
            data-action="cite-open"
            data-handle={part.handle}
            title={t('cite.open', { handle: part.handle })}
            aria-expanded={opened?.handle === part.handle}
            onClick={() => void open(part.handle)}
          >
            {handleChip(part.handle)}
          </button>
        ) : (
          <span key={i}>{part.text}</span>
        ),
      )}
      {opened && (
        <div className="cv-cite-detail" data-region="cite-detail" data-handle={opened.handle}>
          <code className="cv-mono">{opened.handle}</code>
          {opened.error !== null ? (
            <p className="cv-help is-error" data-hint="cite-error">{opened.error}</p>
          ) : opened.resolved === null ? (
            <p className="cv-help">{t('cite.opening')}</p>
          ) : (
            <>
              <p data-hint="cite-label">{resolvedLabel(opened.resolved, timeFormat)}</p>
              {opened.resolved.state === 'found' && <pre className="cv-mono cv-ai-result" data-field="cite-row">{JSON.stringify(opened.resolved.row, null, 1)}</pre>}
              {raw && raw.state === 'kept' && <pre className="cv-mono cv-ai-result" data-field="cite-raw">{raw.text}</pre>}
              {raw && rawLabel(raw) && <p className="cv-help" data-hint="cite-raw-note">{rawLabel(raw)}</p>}
            </>
          )}
          <IconButton icon="x" label={t('cite.close')} onClick={() => setOpened(null)} />
        </div>
      )}
    </div>
  );
}

/**
 * The marks the check left on an answer once its turn ended: one line
 * under the answer saying how many of each, which opens to the statements
 * themselves. Closed until it is opened, so the check never takes more
 * room than the answer it is about.
 */
function Grounding({ item }: { item: Extract<ChatItem, { kind: 'grounding' }> }) {
  return (
    <details className="cv-ai-grounding" data-kind="grounding">
      <summary data-field="grounding-line">{groundingLine(item)}</summary>
      <p className="cv-help">{t('aiChat.groundingHint')}</p>
      {item.invented.length > 0 && (
        <div data-mark="invented">
          {t('aiChat.invented', { count: item.invented.length })}
          <ul>
            {item.invented.map((h) => (
              <li key={h}>
                <code className="cv-mono">{h}</code>
              </li>
            ))}
          </ul>
        </div>
      )}
      {item.uncited.length > 0 && (
        <div data-mark="uncited">
          {t('aiChat.uncited', { count: item.uncited.length })}
          <ul>
            {item.uncited.map((s, i) => (
              <li key={i}>{s}</li>
            ))}
          </ul>
        </div>
      )}
      {item.mismatched.length > 0 && (
        <div data-mark="mismatched">
          {t('aiChat.mismatched', { count: item.mismatched.length })}
          <ul>
            {item.mismatched.map((m, i) => (
              <li key={i}>
                {m.sentence} <span className="cv-help">{t('aiChat.notInRow', { words: m.missing.join(', ') })}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </details>
  );
}

/**
 * What a terminal copilot answer suggested typing, as chips. Nothing here
 * types into a terminal: a read-only chip, or one Corelens could not
 * judge, copies one clean line for the engineer to paste; a configuration
 * chip is shown and has no copy action.
 */
function Suggestions({ item }: { item: Extract<ChatItem, { kind: 'suggestions' }> }) {
  const [copied, setCopied] = useState<number | null>(null);
  return (
    <div className="cv-ai-suggestions" data-kind="suggestions">
      <strong>{t('copilot.title')}</strong>
      <p className="cv-help">{item.device ? t('copilot.hintFor', { device: item.device }) : t('copilot.hint')}</p>
      <ul>
        {item.items.map((s, i) => (
          <li key={i} className={`cv-ai-suggestion is-${s.class}`} data-suggestion={s.class}>
            <code className="cv-mono" data-field="suggestion-command">{s.command}</code>
            <span className="cv-ai-suggestion-class" data-field="suggestion-class">{t(`copilot.class.${s.class}`)}</span>
            {copyable(s.class) && (
              <button
                type="button"
                className="cv-btn cv-btn-small"
                data-action="copilot-copy"
                title={t('copilot.copyHint')}
                onClick={() => {
                  void navigator.clipboard.writeText(oneLine(s.command)).then(() => setCopied(i));
                }}
              >
                {copied === i ? t('copilot.copied') : t('copilot.copy')}
              </button>
            )}
            {s.class === 'unknown' && <p className="cv-help is-caution" data-hint="suggestion-caution">{t('copilot.caution')}</p>}
            {s.class === 'configuration' && <p className="cv-help" data-hint="suggestion-config">{t('copilot.notCopied')}</p>}
            <p className="cv-help" data-hint="suggestion-reason">{s.reason}</p>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Show on map for the run a `run_diagnostic` call produced. */
function ShowDiagnosis({ result }: { result: string }) {
  const runId = diagnosisIdOf(result);
  const shown = useStore((s) => runId !== null && s.diagnosis?.report.id === runId);
  const [problem, setProblem] = useState<string | null>(null);
  if (!runId) return null;
  return (
    <>
      <button
        type="button"
        className="cv-btn cv-btn-small"
        data-action="ai-chat-show-diagnosis"
        aria-pressed={shown}
        onClick={() => {
          if (shown) {
            useStore.getState().clearDiagnosis(runId);
            return;
          }
          ipc
            .diagnoseGet(runId)
            .then((report) => {
              setProblem(null);
              useStore.getState().showDiagnosis(report);
            })
            .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
        }}
      >
        {t('diagnose.map.show')}
      </button>
      {problem && <p className="cv-help" role="alert">{problem}</p>}
    </>
  );
}

function Item({ item, projectId, changes, onOpenApproval, onExport }: { item: ChatItem; projectId: string; changes: ReturnType<typeof useStore.getState>['aiChanges']; onOpenApproval: (id: string | null) => void; onExport?: (text: string) => void }) {
  if (item.kind === 'user') return <div className="cv-ai-msg is-user" data-kind="user">{item.text}</div>;
  if (item.kind === 'assistant') return <Answer text={item.text} projectId={projectId} onExport={onExport} />;
  if (item.kind === 'notice') return <div className={`cv-ai-msg is-notice is-${item.tone}`} data-kind="notice">{item.text}</div>;
  if (item.kind === 'waiting') return <div className={`cv-ai-msg is-notice is-waiting${item.forYou ? ' is-for-you' : ''}`} data-kind="waiting" role="status">{item.text}</div>;
  if (item.kind === 'grounding') return <Grounding item={item} />;
  if (item.kind === 'suggestions') return <Suggestions item={item} />;
  const change = item.changeId ? changes[item.changeId] : undefined;
  const isProposal = item.name === 'propose_config_change' || item.name === 'propose_save_config' || item.name === 'propose_device_command';
  return (
    <div className={`cv-ai-tool${item.isError ? ' is-error' : ''}`} data-kind="tool" data-tool={item.name}>
      <details open={isProposal}>
        <summary>
          <ChromeIcon name={item.result === null ? 'more' : item.isError ? 'alert' : 'check'} /> <code>{item.name}</code>
          {item.target && <> {t('ai.on', { device: item.target })}</>}
          {item.command && <> · <code>{item.command}</code></>}
        </summary>
        {item.table && <TableView table={item.table} />}
        {item.result !== null && <pre className="cv-mono cv-ai-result">{item.result}</pre>}
      </details>
      {item.name === 'run_diagnostic' && !item.isError && item.result !== null && <ShowDiagnosis result={item.result} />}
      {isProposal && item.result === null && <p className="cv-help" data-hint="ai-chat-awaiting">{t('aiChat.awaitingApproval')}</p>}
      {isProposal && (item.changeId || item.result === null) && (
        <button
          type="button"
          className="cv-btn cv-btn-small"
          data-action="ai-chat-open-approval"
          onClick={() => {
            const pending = Object.values(useStore.getState().aiChanges).find((c) => c.status === 'pending' && c.source === 'chat');
            onOpenApproval(item.changeId ?? pending?.id ?? null);
          }}
        >
          {t('aiChat.openApproval')}
          {change ? ` · ${t(`changes.status.${change.status}`)}` : ''}
        </button>
      )}
    </div>
  );
}
