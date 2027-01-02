import { useEffect, useMemo, useRef, useState } from 'react';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';

import { dockOwnerWindow } from '../lib/dockWindow';
import { ApiCertificates, WINDOWS_ONLY } from './ApiCertificates';
import { t } from '../i18n';
import { Colouriser } from '../lib/colourise';
import { CONSOLE_SPEEDS, portOption } from '../lib/consolePort';
import { linesBetween } from '../lib/copilot';
import { loginPort, ownPort } from '../lib/devicePort';
import { ipc, isDesktop, type ConsolePort } from '../lib/ipc';
import { clipboardForPaste } from '../lib/terminalPaste';
import { shortPath } from '../lib/fileNames';
import { formatTime } from '../lib/timeFormat';
import { useStore, type SshTab } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { ChromeIcon } from './chromeIcons';
import { NumberField } from './NumberField';
import { SshConnect } from './SshConnect';
import { openConsole, startSessionLog } from './sshActions';
import { dispose, fitKeeping, followScrolling, followUnlessAway, hideSelectionOutOfView, hold, keepAtNewest, reopenIn, terminals, warningsTo, type Held } from './sshFeed';

/**
 * Open shells, one tab each, with the controls that make one usable
 * for a day's work.
 *
 * SecureCRT's arrangement: right-click a device, get a shell, and find
 * every open shell sitting as tabs beside each other. This is that — the
 * bottom panel's **SSH** section, a tab per session, the device's own screen
 * inside it — plus four things that make it usable: colour for devices
 * that send none, a font and a size, a
 * transcript saved where the backups go, and a keepalive so a session stays up
 * until it is closed rather than until the device gets bored.
 *
 * Nothing here interprets what the device sends. `xterm.js` draws it, and
 * keystrokes go back exactly as typed. That is the difference between this and
 * everything else the app does over SSH: a crawl reads until it recognises a
 * prompt, and a person wants the prompt itself.
 *
 * **The terminals live outside React.** A `Terminal` owns a canvas and its
 * scrollback; unmounting one to switch tabs would throw away everything the
 * device has said. So every open session's terminal is mounted at once and the
 * inactive ones are hidden, and the instances are kept by `sshFeed`, which is
 * also what listens to the sessions, whether or not this panel is drawn.
 */
/**
 * Opens a new session to the same device with the same saved login,
 * in the tab of the one that ended — the screen and its scrollback kept, the
 * terminal re-keyed to the new session before the tab is, so nothing in
 * between takes it for a tab that has gone.
 */
async function reconnect(held: Held) {
  if (held.reconnecting) return;
  const tab = useStore.getState().sshSessions.find((t) => t.id === held.id);
  if (!tab || tab.status !== 'closed') return;
  // A session whose login was typed kept nothing to log in with again:
  // the Connect form comes back with where it went filled in, for the
  // login to be typed again. Nothing is sent from here. (Over telnet it
  // opens again below with the device asking on the screen.)
  if (tab.typed && !tab.telnet && !tab.console && !tab.server) {
    useStore.getState().requestTerminalConnect({
      address: tab.address,
      ...(tab.nodeId ? { nodeId: tab.nodeId } : {}),
      ...(tab.portTyped && tab.port ? { port: tab.port } : {}),
    });
    return;
  }
  if (!tab.credentialId && !tab.anySaved && !tab.console && !tab.telnet && !(tab.server && tab.nodeId)) return;
  held.reconnecting = true;
  // The port typed for it, else the one its device keeps now: a port put
  // right on the device is the one a session opened again dials.
  const node = tab.nodeId ? useStore.getState().doc.pages.flatMap((p) => p.nodes).find((n) => n.id === tab.nodeId) : undefined;
  const port = loginPort(tab.portTyped ? tab.port : null, node ? ownPort(node.data as DeviceNodeData, tab.telnet ? 'telnet' : 'ssh') : tab.port);
  // Whether what it said was being written down when it ended.
  const logged = Boolean(tab.logPath);
  held.term.write(`\r\n\x1b[2m${t('ssh.reconnecting', { name: tab.label })}\x1b[0m\r\n`);
  try {
    const { keepaliveSeconds, keepAwake, logByDefault } = useStore.getState().settings.terminal;
    // A console goes back to the same port at the same speed; an SSH
    // session the way it went the first time. Either knows the device it
    // was opened from again.
    const id = tab.console
      ? await ipc.consoleOpen(tab.console.port, tab.console.baud, tab.nodeId, { keepaliveSeconds, keepAwake })
      : tab.server && tab.nodeId
      ? await ipc.serverOpen(tab.nodeId, { cols: held.term.cols, rows: held.term.rows }, { keepaliveSeconds, keepAwake })
      : tab.telnet
      ? await ipc.telnetOpen(tab.address, tab.credentialId, { cols: held.term.cols, rows: held.term.rows }, keepaliveSeconds, keepAwake, tab.nodeId, port)
      : await ipc.sshOpen(tab.address, tab.credentialId, { cols: held.term.cols, rows: held.term.rows }, port, keepaliveSeconds, tab.via?.address, keepAwake, tab.nodeId, undefined, tab.via?.port, tab.anySaved);
    // The tab was closed, or its project was, while the device was letting
    // it in. Nothing is left to show the session in, so it is ended: it
    // used to stay logged in with no tab, kept awake and written to a
    // transcript until the application was closed.
    if (!useStore.getState().sshSessions.some((x) => x.id === tab.id) || terminals.get(tab.id) !== held) {
      dispose(id);
      await ipc.sshClose(id).catch(() => undefined);
      return;
    }
    reopenIn(tab.id, id);
    if (port !== tab.port) useStore.setState((s) => ({ sshSessions: s.sshSessions.map((x) => (x.id === id ? { ...x, port } : x)) }));
    // The strip said it was connecting; over telnet it says what telnet is.
    useStore.getState().setStatusMessage(tab.telnet ? t('telnet.opened', { name: tab.device ?? tab.label }) : null);
    // The transcript goes on with the session: when every session is
    // logged, and when this one was being logged by hand as it ended. It is
    // asked for as it was the first time, with the device's site, so that a
    // file name that carries the site is the same file. It used to restart
    // only under the setting, with no site, and to say nothing if it failed.
    if (logByDefault || logged) {
      const folder = useStore.getState().settings.backupFolder;
      const said = (line: string) => {
        if (terminals.get(held.id) === held) held.term.write(`\x1b[2m${line}\x1b[0m\r\n`);
        useStore.getState().setStatusMessage(line);
      };
      if (!folder) {
        if (logged) said(t('ssh.logNoFolder'));
      } else {
        const node = tab.nodeId
          ? useStore.getState().doc.pages.flatMap((page) => page.nodes).find((n) => n.id === tab.nodeId)
          : undefined;
        const site = ((node?.data ?? {}) as { site?: string }).site ?? '';
        await startSessionLog(id, { folder, device: tab.device ?? tab.label, address: tab.address, site })
          .catch((e: unknown) => said(e instanceof Error ? e.message : String(e)));
      }
    }
  } catch (e: unknown) {
    // Only for a tab that is still there.
    if (terminals.get(held.id) === held) {
      const why = e instanceof Error ? e.message : String(e);
      held.term.write(`\x1b[2m${why}\x1b[0m\r\n\x1b[2m${t('ssh.pressEnter')}\x1b[0m\r\n`);
      // The strip went on saying it was connecting.
      useStore.getState().setStatusMessage(why);
    }
  } finally {
    held.reconnecting = false;
  }
}

/** Fonts worth offering, and the reason each one is here. */
const FONTS: { value: string; label: string }[] = [
  { value: '', label: 'System monospace' },
  { value: 'Cascadia Mono, Consolas, monospace', label: 'Cascadia Mono' },
  { value: 'Consolas, monospace', label: 'Consolas' },
  { value: 'JetBrains Mono, monospace', label: 'JetBrains Mono' },
  { value: 'Menlo, monospace', label: 'Menlo' },
  { value: 'DejaVu Sans Mono, monospace', label: 'DejaVu Sans Mono' },
  { value: 'Courier New, monospace', label: 'Courier New' },
];

const SYSTEM_MONO = 'ui-monospace, "Cascadia Mono", "JetBrains Mono", Consolas, monospace';

/** How many matches a search marks; past it, the count says "or more". */
const FIND_LIMIT = 1000;

/** How a search marks its matches, from the chrome's own tokens: a frame
 *  round each, the selected one in the warning colour. */
function findMarks() {
  const css = getComputedStyle(document.documentElement);
  const token = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  const accent = token('--accent', '#5ea1ff');
  const warning = token('--warning', '#f2b544');
  return { matchBorder: accent, matchOverviewRuler: accent, activeMatchBorder: warning, activeMatchColorOverviewRuler: warning };
}

/** The colours a terminal draws with, read from the chrome's own tokens so a
 *  shell does not sit in the window looking like a different application. */
function themeFromChrome(): Record<string, string> {
  const css = getComputedStyle(document.documentElement);
  const token = (name: string, fallback: string) => css.getPropertyValue(name).trim() || fallback;
  return {
    background: token('--bg-raised', '#13171d'),
    foreground: token('--text', '#e8eee9'),
    cursor: token('--accent', '#4da3ff'),
    // No `--selection` token exists; the accent at a third is what the rest
    // of the chrome selects with.
    selectionBackground: 'rgba(78, 168, 240, 0.35)',
  };
}

/** Text to the device, encoded the way the backend wants it. */
function sendText(id: string, text: string): Promise<void> {
  const bytes = new TextEncoder().encode(text);
  let binary = '';
  for (const b of bytes) binary += String.fromCharCode(b);
  return ipc.sshSend(id, btoa(binary)).catch(() => undefined) as Promise<void>;
}

/** Which session was in front on each of the two tabs, so going to the
 *  other and back finds the same one. */
const lastFront: Record<'ssh' | 'console', string | null> = { ssh: null, console: null };

/**
 * The terminal's sessions of one kind: the SSH sessions on the SSH tab,
 * the serial consoles on the Console tab. One machinery — the screens, the
 * transcript, the search, the order of the tabs — and two lists, because a
 * console is found and opened differently and has nothing to do with a
 * login.
 */
export function SshPanel({ kind = 'ssh' }: { kind?: 'ssh' | 'console' }) {
  const sessions = useStore((s) => s.sshSessions);
  const tabs = useMemo(() => sessions.filter((tab) => Boolean(tab.console) === (kind === 'console')), [sessions, kind]);
  // The tab being dragged to a new place, and the one it is over.
  const [dragging, setDragging] = useState<string | null>(null);
  const [dropOn, setDropOn] = useState<string | null>(null);
  const front = useStore((s) => s.sshActive);
  // The session in front here: the one last opened or chosen if it is one
  // of this tab's, else the one that was in front here before.
  const active = tabs.some((tab) => tab.id === front)
    ? front
    : (tabs.find((tab) => tab.id === lastFront[kind])?.id ?? tabs[tabs.length - 1]?.id ?? null);
  // eslint-disable-next-line react-hooks/immutability -- remembers the session in front across remounts; written during render on purpose
  lastFront[kind] = active;
  const setActive = useStore((s) => s.setSshActive);
  const terminal = useStore((s) => s.settings.terminal);
  const setTerminal = useStore((s) => s.setTerminalSettings);
  const backupFolder = useStore((s) => s.settings.backupFolder);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const [problem, setProblem] = useState<string | null>(null);
  const [finding, setFinding] = useState('');
  const [findOpen, setFindOpen] = useState(false);
  // Sending one command to several sessions. Closed, empty and with
  // nothing ticked every time it is opened — see the guard rails below.
  const [sending, setSending] = useState(false);
  const [command, setCommand] = useState('');
  const [targets, setTargets] = useState<Set<string>>(new Set());
  const [confirming, setConfirming] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  // The Connect form, for an address that is not on the diagram: always
  // there while no session is, and opened on request beside the tabs.
  const [connectOpen, setConnectOpen] = useState(false);
  const connectRequest = useStore((s) => s.terminalConnectRequest);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- an address handed over opens the form that takes it
    if (connectRequest && kind === 'ssh') setConnectOpen(true);
  }, [connectRequest, kind]);
  // A Windows server met for the first time is approved where it was asked for.
  const said = useStore((s) => s.statusMessage);
  const approvals = kind === 'ssh' ? <ApiCertificates only={WINDOWS_ONLY} watch={said} /> : null;
  const connectForm = isDesktop && kind === 'ssh' ? <SshConnect onDone={() => setConnectOpen(false)} /> : null;

  // The console: the ports last listed, and one picked by hand ('' is
  // automatic — the only USB serial adapter).
  const [ports, setPorts] = useState<ConsolePort[]>([]);
  const [port, setPort] = useState('');
  const listPorts = () => {
    void ipc.consolePorts().then((found) => setPorts(found.ports)).catch(() => undefined);
  };
  // The console's own controls: the port and the speed it will use, then
  // the button that opens it. `stacked` is the empty tab's form, with each
  // label over its field; otherwise it is a group of the toolbar.
  const consoleBar = (stacked: boolean) => isDesktop ? (
    <div className={`cv-ssh-console${stacked ? ' is-stacked' : ' cv-ssh-group'}`} data-region="console">
      <label className="cv-field cv-field-narrow" title={t('console.portHint')}>
        <span>{t('console.port')}</span>
        {/* Listed when it is reached for, so a cable plugged in a moment
            ago is there. */}
        <select className="cv-input" value={port} onFocus={listPorts} onMouseDown={listPorts}
          onChange={(e) => setPort(e.target.value)}>
          <option value="">{t('console.portAuto')}</option>
          {ports.map((p) => (
            <option key={p.name} value={p.name}>{portOption(p)}</option>
          ))}
        </select>
      </label>
      <label className="cv-field cv-field-narrow" title={t('console.speedHint')}>
        <span>{t('console.speed')}</span>
        <select className="cv-input" value={terminal.consoleBaud}
          onChange={(e) => setTerminal({ consoleBaud: Number(e.target.value) })}>
          {CONSOLE_SPEEDS.map((speed) => (
            <option key={speed} value={speed}>{speed}</option>
          ))}
        </select>
      </label>
      <button type="button" className={`cv-btn cv-btn-small${stacked ? ' cv-btn-start' : ''}`} title={t('console.openHint')}
        onClick={() => {
          void openConsole(port).then((found) => {
            if (!found) return;
            setPorts(found);
            // A port that has gone is not kept as the choice.
            if (port && !found.some((p) => p.name === port)) setPort('');
          });
        }}>
        {t('console.open')}
      </button>
    </div>
  ) : null;

  const current = tabs.find((tab) => tab.id === active);
  const open = tabs.filter((tab) => tab.status === 'open');
  const chosen = open.filter((tab) => targets.has(tab.id));

  /**
   * Ask the assistant about this terminal. Only the session and two line
   * numbers into what it holds go to the chat; Rust reads the lines from
   * the session itself, cleans them, and sends them with that one
   * question. Nothing the assistant answers is typed here.
   */
  const askCopilot = async (what: 'selection' | 'screen' | 'next') => {
    if (!current || current.status !== 'open') return;
    const held = terminals.get(current.id);
    if (!held) return;
    setProblem(null);
    const buffer = held.term.buffer.active;
    const cursorRow = buffer.baseY + buffer.cursorY;
    const wrapped = (row: number) => buffer.getLine(row)?.isWrapped ?? false;
    let rows: [number, number];
    if (what === 'selection') {
      const picked = held.term.getSelectionPosition();
      if (!picked) {
        setProblem(t('copilot.noSelection'));
        return;
      }
      rows = [picked.start.y, picked.end.y];
    } else {
      rows = [buffer.viewportY, Math.min(cursorRow, buffer.viewportY + held.term.rows - 1)];
    }
    try {
      // The newest whole line the session holds: what the rows count back from.
      const now = await ipc.terminalExcerpt(current.id);
      const lines = linesBetween(rows[0], rows[1], cursorRow, wrapped, 1, now.toLine);
      if (!lines) {
        setProblem(t('copilot.notHeld'));
        return;
      }
      const question = what === 'selection' ? t('copilot.askSelection') : what === 'screen' ? t('copilot.askScreen') : t('copilot.askNext');
      useStore.getState().askAboutTerminal(question, { sessionId: current.id, ...lines }, t('copilot.lines', { device: current.label, from: lines.fromLine, to: lines.toLine }));
    } catch (e: unknown) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  /** Find in the session in front of you. Every match is marked, so the
   *  search can say how many there are and which one is selected. */
  const find = (forward: boolean) => {
    const held = active ? terminals.get(active) : undefined;
    if (!held || !finding) return;
    setSearched(finding);
    const options = { decorations: findMarks() };
    const went = forward ? held.search.findNext(finding, options) : held.search.findPrevious(finding, options);
    if (went) followUnlessAway(held);
  };
  // How many matches there are and which is selected, as the search says;
  // it says again when the device writes more. Said only for the text that
  // was searched for, while it is still the text in the box.
  const [found, setFound] = useState<{ at: number; count: number } | null>(null);
  const [searched, setSearched] = useState('');
  useEffect(() => {
    const held = findOpen && active ? terminals.get(active) : undefined;
    if (!held) return;
    const heard = held.search.onDidChangeResults(({ resultIndex, resultCount }) => setFound({ at: resultIndex, count: resultCount }));
    return () => {
      heard.dispose();
      held.search.clearDecorations();
      setFound(null);
      setSearched('');
    };
  }, [findOpen, active]);
  const foundSaid = found && searched && searched === finding
    ? found.count === 0
      ? t('ssh.findNone')
      : found.at < 0
        ? found.count >= FIND_LIMIT ? t('ssh.findCountMany', { count: found.count }) : t('ssh.findCount', { count: found.count })
        : t(found.count >= FIND_LIMIT ? 'ssh.findAtMany' : 'ssh.findAt', { at: found.at + 1, count: found.count })
    : null;

  /**
   * Send the command to every ticked session.
   *
   * Only to sessions that are **open**, and only to ones still on screen —
   * both re-checked here rather than trusted from when the box was ticked,
   * because a session can drop between ticking and confirming and the whole
   * point of this dialog is that nothing is sent anywhere unexpected.
   */
  const sendToMany = () => {
    const live = tabs.filter((tab) => tab.status === 'open' && targets.has(tab.id));
    if (live.length === 0) {
      setProblem(t('ssh.sendPickSome'));
      return;
    }
    for (const tab of live) void sendText(tab.id, `${command}\r`);
    setNote(t('ssh.sendSent', { count: t('ssh.sessions', { count: live.length }) }));
    setConfirming(false);
    setSending(false);
    setCommand('');
    setTargets(new Set());
  };

  // The sessions are listened to for the life of the window, by `sshFeed`;
  // a warning from one is shown here while this panel is drawn.
  useEffect(() => warningsTo(setProblem), []);

  // The font and the size belong to every open session at once, so they are
  // applied here rather than inside each terminal.
  useEffect(() => {
    for (const held of terminals.values()) {
      held.term.options.fontFamily = terminal.fontFamily || SYSTEM_MONO;
      held.term.options.fontSize = terminal.fontSize;
      const { cols, rows } = held.term;
      try {
        fitKeeping(held);
        // Bigger letters are fewer columns in the same room, and the box
        // the screen sits in did not change, so nothing else says so: the
        // device went on wrapping and paging for the size it had.
        if (held.term.cols !== cols || held.term.rows !== rows) {
          const tab = useStore.getState().sshSessions.find((x) => x.id === held.id);
          if (tab?.status === 'open') void ipc.sshResize(held.id, held.term.cols, held.term.rows).catch(() => undefined);
        }
      } catch {
        /* not laid out yet; the resize observer will do it */
      }
    }
  }, [terminal.fontFamily, terminal.fontSize]);

  // A tab that has gone — closed by hand, or taken away with the project —
  // leaves a terminal holding a canvas and its scrollback. Nothing else drops
  // them, so this does.
  useEffect(() => {
    // Every session, not this tab's: the other kind's screens are kept too.
    const live = new Set(sessions.map((tab) => tab.id));
    for (const id of [...terminals.keys()]) if (!live.has(id)) dispose(id);
  }, [sessions]);

  /** Start or stop this session's transcript. */
  const toggleLog = (tab: SshTab) => {
    setProblem(null);
    if (tab.logPath) {
      void ipc.sshLogStop(tab.id).catch((e: unknown) => setProblem(String(e)));
      return;
    }
    if (!backupFolder) {
      setProblem(t('ssh.logNoFolder'));
      return;
    }
    const node = tab.nodeId
      ? useStore
          .getState()
          .doc.pages.flatMap((page) => page.nodes)
          .find((n) => n.id === tab.nodeId)
      : undefined;
    const data = (node?.data ?? {}) as { site?: string };
    void startSessionLog(tab.id, {
      folder: backupFolder,
      device: tab.device ?? tab.label,
      address: tab.address,
      site: data.site ?? '',
    })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  // The toolbar under the tabs, in two rows. First what is done with the
  // sessions: open another, look through this one, send to several, ask
  // the assistant. Then how every session looks and behaves: the letters,
  // the clipboard, the log and the line kept awake.
  const controls = (
    <div className="cv-ssh-controls">
      <div className="cv-ssh-bar cv-ssh-actions">
        {kind === 'console' && consoleBar(false)}
        <span className="cv-ssh-group">
          {kind === 'ssh' && isDesktop && (
            <button type="button" className="cv-btn cv-btn-small" data-action="connect-toggle" aria-expanded={connectOpen}
              title={t('ssh.connect.hint')} onClick={() => setConnectOpen((was) => !was)}>
              {t('ssh.connect.open')}
            </button>
          )}
          <button type="button" className="cv-btn cv-btn-small" onClick={() => setFindOpen((was) => !was)}
            disabled={!current} aria-expanded={findOpen}>
            {t('ssh.find')}
          </button>
          {/* Sending to several. The button opens a form; the form does
              not send. */}
          <button type="button" className="cv-btn cv-btn-small" disabled={open.length === 0}
            title={open.length === 0 ? t('ssh.sendNoneOpen') : t('ssh.sendToManyHint')}
            onClick={() => { setSending(true); setTargets(new Set()); setConfirming(false); setNote(null); }}>
            {t('ssh.sendToMany')}
          </button>
          {/* Only where there is a line to hold: a console session, still open. */}
          {current?.console && (
            <button type="button" className="cv-btn cv-btn-small" title={t('console.breakHint')}
              disabled={current.status !== 'open'}
              onClick={() => {
                setProblem(null);
                void ipc.consoleBreak(current.id)
                  .then(() => setNote(t('console.breakSent', { port: current.address })))
                  .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
              }}>
              {t('console.break')}
            </button>
          )}
        </span>
        {isDesktop && current && (
          <span className="cv-ssh-copilot cv-ssh-group" data-region="ssh-copilot">
            <button type="button" className="cv-btn cv-btn-small" data-action="copilot-explain-selection"
              disabled={current.status !== 'open'} title={t('copilot.explainSelectionHint')}
              onClick={() => void askCopilot('selection')}>
              {t('copilot.explainSelection')}
            </button>
            <button type="button" className="cv-btn cv-btn-small" data-action="copilot-explain-screen"
              disabled={current.status !== 'open'} title={t('copilot.explainScreenHint')}
              onClick={() => void askCopilot('screen')}>
              {t('copilot.explainScreen')}
            </button>
            <button type="button" className="cv-btn cv-btn-small" data-action="copilot-suggest-next"
              disabled={current.status !== 'open'} title={t('copilot.suggestNextHint')}
              onClick={() => void askCopilot('next')}>
              {t('copilot.suggestNext')}
            </button>
          </span>
        )}
      </div>
      <div className="cv-ssh-bar cv-ssh-options">
        <span className="cv-ssh-group">
          <label className="cv-field cv-field-narrow">
            <span>{t('ssh.font')}</span>
            <select className="cv-input" value={terminal.fontFamily}
              onChange={(e) => setTerminal({ fontFamily: e.target.value })}>
              {FONTS.map((f) => (
                <option key={f.label} value={f.value}>{f.value ? f.label : t('ssh.systemFont')}</option>
              ))}
            </select>
          </label>
          <label className="cv-field cv-field-narrow cv-ssh-size">
            <span>{t('ssh.size')}</span>
            {/* Taken as typed, and put in range when the field is left: read
                at each keystroke, the 1 of 14 became 8. */}
            <NumberField className="cv-input" type="number" min={8} max={32} value={terminal.fontSize} data-field="ssh-size"
              onCommit={(size) => { if (size !== null) setTerminal({ fontSize: size }); }} />
          </label>
          <label className="cv-check cv-check-inline" title={t('ssh.colourHint')}>
            <input type="checkbox" checked={terminal.colourise}
              onChange={(e) => setTerminal({ colourise: e.target.checked })} />
            {t('ssh.colour')}
          </label>
        </span>
        <span className="cv-ssh-group">
          {/* Both off until asked for, and each says why in its tooltip. */}
          <label className="cv-check cv-check-inline" title={t('ssh.copyOnSelectHint')}>
            <input type="checkbox" checked={terminal.copyOnSelect}
              onChange={(e) => setTerminal({ copyOnSelect: e.target.checked })} />
            {t('ssh.copyOnSelect')}
          </label>
          <label className="cv-check cv-check-inline" title={t('ssh.pasteOnRightHint')}>
            <input type="checkbox" checked={terminal.pasteOnRight}
              onChange={(e) => setTerminal({ pasteOnRight: e.target.checked })} />
            {t('ssh.pasteOnRight')}
          </label>
        </span>
        <span className="cv-ssh-group">
          <label className="cv-check cv-check-inline" title={t('ssh.logHint')}>
            <input type="checkbox" checked={Boolean(current?.logPath)} disabled={!current}
              onChange={() => current && toggleLog(current)} />
            {t('ssh.log')}
          </label>
          {/* A console has no connection to keep up, but its device's idle
              timeout logs it out all the same: both kinds keep the line awake. */}
          <label className="cv-field cv-field-narrow cv-ssh-size" title={t(kind === 'console' ? 'console.keepaliveHint' : 'ssh.keepaliveHint')}>
            <span>{t('ssh.keepalive')}</span>
            {/* Taken when the field is left or Enter is pressed, never while it
                is typed: each number taken is sent to every open session, and
                120 typed was 1 second and then 12 on the way. */}
            <NumberField className="cv-input" type="number" min={0} max={3600} live={false} value={terminal.keepaliveSeconds}
              data-field="ssh-keepalive"
              onCommit={(seconds) => {
                if (seconds === null) return;
                setTerminal({ keepaliveSeconds: seconds });
                // Every open session follows, not just the next one opened.
                for (const tab of useStore.getState().sshSessions) {
                  if (tab.status === 'open') void ipc.sshKeepalive(tab.id, seconds, terminal.keepAwake).catch(() => undefined);
                }
              }} />
          </label>
          <label className="cv-check cv-check-inline" title={t('ssh.keepAwakeHint')}>
            <input type="checkbox" data-setting="keep-awake" checked={terminal.keepAwake}
              onChange={(e) => {
                const keepAwake = e.target.checked;
                setTerminal({ keepAwake });
                for (const tab of useStore.getState().sshSessions) {
                  if (tab.status === 'open') void ipc.sshKeepalive(tab.id, terminal.keepaliveSeconds, keepAwake).catch(() => undefined);
                }
              }} />
            {t('ssh.keepAwake')}
          </label>
        </span>
      </div>
    </div>
  );

  // With no session: one block that says what opens one, and the form
  // that does. Nothing else is drawn; there is no session to say anything of.
  if (tabs.length === 0) {
    return (
      <div className="cv-ssh cv-ssh-empty">
        {approvals}
        <section className="cv-ssh-start" data-region="ssh-start">
          <div className="cv-ssh-start-head">
            <ChromeIcon name={kind === 'console' ? 'link' : 'terminal'} size={22} className="cv-ssh-start-glyph" />
            <div>
              <p className="cv-ssh-start-title">{t(kind === 'console' ? 'console.emptyTitle' : 'ssh.emptyTitle')}</p>
              <p className="cv-ssh-start-line">{t(kind === 'console' ? 'console.empty' : 'ssh.empty')}</p>
            </div>
          </div>
          {kind === 'console' && consoleBar(true)}
          {connectForm}
        </section>
      </div>
    );
  }

  return (
    <div className="cv-ssh">
      <div className="cv-tabs cv-ssh-tabs" role="tablist" aria-label={t(kind === 'console' ? 'console.title' : 'ssh.title')}>
        {tabs.map((tab) => (
          // Dragged onto another tab, a tab takes its place: the sessions of
          // one piece of work kept side by side, whatever order they were
          // opened in. The whole tab is the handle, and the whole tab the
          // target.
          <span key={tab.tabKey ?? tab.id}
            className={`cv-ssh-tab${tab.id === active ? ' is-active' : ''}${dragging === tab.id ? ' is-dragging' : ''}${dropOn === tab.id && dragging !== tab.id ? ' is-drop' : ''}`}
            draggable
            onDragStart={(e) => {
              setDragging(tab.id);
              e.dataTransfer.effectAllowed = 'move';
              // Some engines start no drag without data; the label is harmless.
              e.dataTransfer.setData('text/plain', tab.label);
            }}
            onDragOver={(e) => {
              if (!dragging) return;
              e.preventDefault();
              e.dataTransfer.dropEffect = 'move';
              if (dropOn !== tab.id) setDropOn(tab.id);
            }}
            onDrop={(e) => {
              if (!dragging) return;
              e.preventDefault();
              useStore.getState().moveSshTab(dragging, tab.id);
              setDragging(null);
              setDropOn(null);
            }}
            onDragEnd={() => {
              setDragging(null);
              setDropOn(null);
            }}>
            <button type="button" role="tab" aria-selected={tab.id === active}
              tabIndex={tab.id === active ? 0 : -1}
              className={tab.id === active ? 'is-active' : ''}
              title={tab.status === 'closed' ? tab.reason : tab.console ? t('console.tabTitle', { port: tab.address, baud: tab.console.baud }) : tab.via ? t('ssh.tabThrough', { address: tab.address, via: tab.via.label }) : tab.address}
              aria-keyshortcuts="Control+Shift+ArrowLeft Control+Shift+ArrowRight"
              onKeyDown={(e) => {
                // The same move without a pointer: one place left or right.
                if (!(e.ctrlKey || e.metaKey) || !e.shiftKey || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
                e.preventDefault();
                useStore.getState().moveSshTab(tab.id, e.key === 'ArrowLeft' ? -1 : 1);
              }}
              onClick={() => setActive(tab.id)}>
              <span className={`cv-ssh-dot${tab.status === 'closed' ? ' is-closed' : ''}`} aria-hidden="true" />
              <span className="cv-ssh-tab-name">{tab.label}</span>
              {tab.logPath ? <> <ChromeIcon name="pen" size={11} /><span className="cv-sr">{t('ssh.logging')}</span></> : null}
            </button>
            <button type="button" className="cv-ssh-close" aria-label={t('ssh.closeOne', { name: tab.label })}
              onClick={() => {
                void ipc.sshClose(tab.id).catch(() => undefined);
                dispose(tab.id);
                useStore.getState().forgetSshTab(tab.id);
              }}>
              ×
            </button>
          </span>
        ))}
      </div>
      {controls}
      {connectOpen && connectForm}
      {findOpen && (
        <div className="cv-ssh-find">
          <input className="cv-input" value={finding} autoFocus
            aria-label={t('ssh.findPlaceholder')} placeholder={t('ssh.findPlaceholder')}
            onChange={(e) => setFinding(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') find(!e.shiftKey);
              if (e.key === 'Escape') setFindOpen(false);
            }} />
          <button type="button" className="cv-btn cv-btn-small" onClick={() => find(false)}
            aria-label={t('ssh.findPrev')}>‹</button>
          <button type="button" className="cv-btn cv-btn-small" onClick={() => find(true)}
            aria-label={t('ssh.findNext')}>›</button>
          <button type="button" className="cv-btn cv-btn-small" onClick={() => setFindOpen(false)}
            aria-label={t('ssh.findClose')}>×</button>
          <span className="cv-ssh-find-said" data-region="ssh-find-said" role="status" aria-live="polite">{foundSaid}</span>
        </div>
      )}
      {sending && (
        <div className="cv-ssh-send" data-region="send-to-many">
          <strong>{t('ssh.sendToManyTitle')}</strong>
          <p className="cv-help">{t('ssh.sendToManyHint')}</p>
          <label className="cv-field">
            <span>{t('ssh.sendCommand')}</span>
            <input className="cv-input cv-mono" value={command} spellCheck={false}
              onChange={(e) => { setCommand(e.target.value); setConfirming(false); }} />
          </label>
          <fieldset className="cv-ssh-targets">
            <legend>{t('ssh.sendTargets')}</legend>
            {/* Ticked by hand, one at a time. There is deliberately no
                "all" — choosing every device in an estate should take as
                long as it deserves. */}
            {open.map((tab) => (
              <label key={tab.id} className="cv-check cv-check-inline">
                <input type="checkbox" checked={targets.has(tab.id)}
                  onChange={(e) => {
                    setConfirming(false);
                    setTargets((was) => {
                      const next = new Set(was);
                      if (e.target.checked) next.add(tab.id);
                      else next.delete(tab.id);
                      return next;
                    });
                  }} />
                {tab.label}
              </label>
            ))}
          </fieldset>
          {confirming ? (
            <>
              <p className="cv-problem">
                {t('ssh.sendConfirm', {
                  command,
                  count: t('ssh.sessions', { count: chosen.length }),
                })}
              </p>
              <p className="cv-help">{t('ssh.sendNames', { names: chosen.map((c) => c.label).join(', ') })}</p>
              <div className="cv-keep-cred-held">
                <button type="button" className="cv-btn cv-btn-small cv-btn-danger" onClick={sendToMany}>
                  {t('ssh.sendGo')}
                </button>
                <button type="button" className="cv-btn cv-btn-small" onClick={() => setConfirming(false)}>
                  {t('ssh.sendCancel')}
                </button>
              </div>
            </>
          ) : (
            <div className="cv-keep-cred-held">
              <button type="button" className="cv-btn cv-btn-small cv-btn-start"
                disabled={!command.trim() || chosen.length === 0}
                onClick={() => setConfirming(true)}>
                {t('ssh.sendToMany')}
              </button>
              <button type="button" className="cv-btn cv-btn-small"
                onClick={() => { setSending(false); setConfirming(false); }}>
                {t('ssh.sendCancel')}
              </button>
            </div>
          )}
        </div>
      )}
      {/* The panel's own notices, as a line across it under the controls. */}
      {approvals}
      {problem && <p className="cv-ssh-notice is-problem" data-region="ssh-notice" role="alert">{problem}</p>}
      {!problem && note && <p className="cv-ssh-notice" data-region="ssh-notice" role="status">{note}</p>}
      <div className="cv-ssh-screens">
        {tabs.map((tab) => (
          <SshTerminal key={tab.tabKey ?? tab.id} tab={tab} visible={tab.id === active} />
        ))}
      </div>
      {/* The terminal's own footer: which session, whether it is logging,
          and when it last answered a keepalive. */}
      <div className="cv-ssh-foot" data-region="ssh-foot">
        {current && <span className={`cv-ssh-foot-state${current.status === 'closed' ? ' is-closed' : ''}`} aria-hidden="true" />}
        <span className="cv-ssh-foot-name" title={current?.label}>{current ? current.label : t('ssh.noSession')}</span>
        {current && !current.label.includes(current.address) && <span className="cv-ssh-foot-address cv-mono">{current.address}</span>}
        {/* The folder of the device and the file; the whole path on hover.
            The file's name gives way before the time beside it does. */}
        {current?.logPath && (
          <span className={`cv-ssh-foot-log${current.status === 'open' ? ' cv-ssh-logging' : ''}`} title={current.logPath} data-field="ssh-log-path">
            {t(current.status === 'open' ? 'ssh.logTo' : 'ssh.loggedTo', { path: shortPath(current.logPath) })}
          </span>
        )}
        {current?.lastAlive !== undefined && (
          <span className="cv-ssh-foot-alive">{t('ssh.aliveAt', { time: formatTime(current.lastAlive, timeFormat) })}</span>
        )}
      </div>
    </div>
  );
}

/** One session's screen. Created once and kept until its tab is closed. */
function SshTerminal({ tab, visible }: { tab: SshTab; visible: boolean }) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const mount = host.current;
    if (!mount) return;
    let held = terminals.get(tab.id);
    const isNew = !held;
    if (!held) {
      const { fontFamily, fontSize } = useStore.getState().settings.terminal;
      const term = new Terminal({
        fontFamily: fontFamily || SYSTEM_MONO,
        fontSize,
        // A device's output is worth scrolling back through; this is a few
        // hundred kilobytes per session and is not written anywhere.
        scrollback: 5000,
        theme: themeFromChrome(),
        // The device decides when to wrap, which is what the PTY size is for.
        convertEol: false,
        // The search marks its matches with decorations, which xterm
        // offers only with this set.
        allowProposedApi: true,
      });
      const fit = new FitAddon();
      term.loadAddon(fit);
      // A `show running-config` scrolls past long before it can be
      // read, and scrollback nobody can search is scrollback nobody uses.
      const search = new SearchAddon({ highlightLimit: FIND_LIMIT });
      term.loadAddon(search);
      held = { term, fit, search, colour: new Colouriser(), decoder: new TextDecoder(), id: tab.id };

      // Clipboard manners, both off until asked for. Read from the
      // store when the event happens rather than closed over, so a checkbox
      // takes effect on the next click instead of the next session.
      term.onSelectionChange(() => {
        if (!useStore.getState().settings.terminal.copyOnSelect) return;
        const picked = term.getSelection();
        if (picked) void dockOwnerWindow().navigator.clipboard?.writeText(picked).catch(() => undefined);
      });
      // Keystrokes as typed. Nothing is added, not even a newline: Enter is
      // already a carriage return in the data xterm hands over.
      // The session it sends to is the screen's current one, and in a
      // tab whose session has ended, Enter opens it again instead.
      const mine = held;
      term.onData((data) => {
        const now = useStore.getState().sshSessions.find((x) => x.id === mine.id);
        if (now?.status === 'closed') {
          if (data.includes('\r')) void reconnect(mine);
          return;
        }
        void sendText(mine.id, data);
      });
    }
    // Coming back to the SSH screen remounts this component with a
    // fresh host element, while the terminal and its scrollback live on in
    // `terminals`. A terminal is `open()`ed into its host exactly once, when
    // it is created; `open()` cannot re-parent an existing one. So on a
    // remount the terminal's own element is *moved* into the new host, then
    // refreshed — xterm draws nothing into a freshly re-parented element
    // until it is, which is why the screen came back blank.
    if (isNew) {
      held.term.open(mount);
      followScrolling(held);
      hideSelectionOutOfView(held);
      // And what the session said before it had a screen.
      hold(held);
    } else if (held.term.element && held.term.element.parentElement !== mount) {
      mount.appendChild(held.term.element);
      try {
        fitKeeping(held);
      } catch {
        // no size yet; the visible effect below fits once there is one
      }
      held.term.refresh(0, held.term.rows - 1);
      keepAtNewest(held);
    }
    return () => undefined;
  }, [tab.id]);

  // Fit to whatever room the panel has, and tell the device when that changes
  // — otherwise it keeps wrapping for the size it was given at login.
  useEffect(() => {
    if (!visible) return;
    const held = terminals.get(tab.id);
    const mount = host.current;
    if (!held || !mount) return;
    const settle = () => {
      // Less room or more, a screen at its newest line stays there.
      try {
        fitKeeping(held);
      } catch {
        return;
      }
      if (tab.status === 'open') {
        void ipc.sshResize(tab.id, held.term.cols, held.term.rows).catch(() => undefined);
      }
    };
    settle();
    // A repaint after the fit, so a terminal that was off-screen and
    // has just come back draws its buffer rather than an empty screen.
    held.term.refresh(0, held.term.rows - 1);
    keepAtNewest(held);
    held.term.focus();
    const observer = new ResizeObserver(settle);
    observer.observe(mount);
    return () => observer.disconnect();
  }, [tab.id, tab.status, visible]);

  return (
    <div
      ref={host}
      className="cv-ssh-screen"
      hidden={!visible}
      // Right-click pastes, when it has been asked for. It types into
      // a live device with nothing to confirm, which is why it is off by
      // default and why what it sent is said out loud afterwards.
      onContextMenu={(e) => {
        if (!useStore.getState().settings.terminal.pasteOnRight) return;
        e.preventDefault();
        // Rust reads the clipboard: WKWebView refuses the page's own read
        // outside a paste it started itself. A clipboard that could not be
        // read at all is said; an empty one pastes nothing.
        void clipboardForPaste().then((text) => {
          if (text === null) {
            useStore.getState().setStatusMessage(t('ssh.pasteRefused'));
            return;
          }
          // Through the terminal, as a paste from the keyboard goes: each
          // line's end becomes one Enter, and a host that asked to be
          // told of a paste is told. The clipboard's own line ends were
          // sent as they stood, a carriage return and a line feed, which
          // a device may take for Enter twice. Nothing into a session
          // that has ended, where Enter means "reconnect".
          const now = useStore.getState().sshSessions.find((x) => x.id === tab.id);
          if (text && now?.status === 'open') terminals.get(tab.id)?.term.paste(text);
        });
      }}
    />
  );
}
