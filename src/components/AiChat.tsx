import { useCallback, useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { applyEvent, costNote, diagnosisIdOf, isChatShortcut, itemsFromHistory, tokens, type ChatItem, type Table } from '../lib/aiChat';
import { agreeToSend, agreementFor } from '../lib/aiConsent';
import { handleChip, rawLabel, resolvedLabel, splitHandles } from '../lib/cite';
import { copyable, oneLine, type TerminalAttachment } from '../lib/copilot';
import { ipc, isDesktop, type AiSettingsDto, type AiUsage, type CiteResolved, type LibraryStatusDto } from '../lib/ipc';
import { useStore } from '../state/store';
import { ChromeIcon, IconButton } from './chromeIcons';

const DOCK_KEY = 'corelens.ai.chatDocked';
const RUNBOOKS_KEY = 'corelens.ai.runbooksOpen';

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
 */
export function AiChat() {
  const open = useStore((s) => s.aiChatOpen);
  const setOpen = useStore((s) => s.setAiChatOpen);
  const context = useStore((s) => s.aiChatContext);
  const projectId = useStore((s) => s.meta?.id ?? null);
  const changes = useStore((s) => s.aiChanges);
  const openApproval = useStore((s) => s.openApproval);
  const [items, setItems] = useState<ChatItem[]>([]);
  const [session, setSession] = useState<AiUsage>({ inputTokens: 0, outputTokens: 0 });
  const [turn, setTurn] = useState<AiUsage | null>(null);
  const [running, setRunning] = useState(false);
  const [text, setText] = useState('');
  const [settings, setSettings] = useState<AiSettingsDto | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [docked, setDocked] = useState(() => remembered());
  const [showRunbooks, setShowRunbooks] = useState(() => remembered(RUNBOOKS_KEY));
  const [library, setLibrary] = useState<LibraryStatusDto | null>(null);
  // "New conversation" asks once before the conversation is cleared.
  const [confirmNew, setConfirmNew] = useState(false);
  const body = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);

  const load = useCallback(async () => {
    try {
      const h = await ipc.aiChatHistory();
      setItems(itemsFromHistory(h.rows));
      setSession(h.session);
      setRunning(h.running);
      setSettings(await ipc.aiSettings());
    } catch (e) {
      setProblem(String(e));
    }
  }, []);

  // The runbooks and how far each Part got: read when the list is shown,
  // and again when a turn ends, since the chat records steps as it goes.
  const loadLibrary = useCallback(async () => {
    try {
      setLibrary(await ipc.libraryStatus());
    } catch (e) {
      setProblem(String(e));
    }
  }, []);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    if (open && showRunbooks) void loadLibrary();
  }, [open, showRunbooks, projectId, running, loadLibrary]);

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
      if (e.kind === 'started') {
        setRunning(true);
        setTurn(null);
      } else if (e.kind === 'done') {
        setRunning(false);
        setTurn(e.usage);
        setSession(e.session);
      } else if (e.kind === 'error' || e.kind === 'stopped') {
        setRunning(false);
      }
      setItems((list) => (e.kind === 'stopped' ? [...list, { kind: 'notice', text: t('aiChat.stopped'), tone: 'info' }] : applyEvent(list, e)));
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

  useEffect(() => {
    body.current?.scrollTo({ top: body.current.scrollHeight });
  }, [items]);

  useEffect(() => {
    if (open) input.current?.focus();
  }, [open, context]);

  // A question another panel wrote for the engineer to send (or edit).
  const draft = useStore((s) => s.aiChatDraft);
  useEffect(() => {
    if (draft === null) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setText(draft);
    useStore.setState({ aiChatDraft: null });
  }, [draft]);

  const dock = (on: boolean) => {
    setDocked(on);
    remember(DOCK_KEY, on);
  };

  const toggleRunbooks = () => {
    setShowRunbooks(!showRunbooks);
    remember(RUNBOOKS_KEY, !showRunbooks);
  };

  const send = async (asked?: string, terminal?: { attachment: TerminalAttachment; label: string }) => {
    const q = (asked ?? text).trim();
    if (!q || running) return;
    setProblem(null);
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
    const shown = terminal ? `${q}\n${t('copilot.attached', { what: terminal.label })}` : context ? `[About: ${context}]\n${q}` : q;
    setItems((list) => [...list, { kind: 'user', text: shown }]);
    if (asked === undefined) setText('');
    try {
      await ipc.aiChatSend(q, terminal ? null : context, terminal?.attachment ?? null);
      useStore.setState({ aiChatContext: null });
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      setRunning(false);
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

  const stopTurn = async () => {
    try {
      await ipc.aiChatStop();
    } catch (e) {
      setProblem(String(e));
    }
    setRunning(false);
  };

  if (!projectId) return null;
  if (!open) {
    return (
      <button type="button" className="cv-ask-ai" data-action="ask-ai" title={t('aiChat.open')} onClick={() => setOpen(true)}>
        <ChromeIcon name="chat" />
        <span>{t('aiChat.button')}</span>
      </button>
    );
  }
  const off = settings !== null && !settings.chatEnabled;
  const model = settings ? `${settings.provider} · ${settings.models[settings.provider]}` : '';
  const costWords = { unknown: t('aiChat.priceUnknown'), cached: (n: string) => t('aiChat.fromCache', { n }) };
  return (
    <section className={`cv-ai-chat${docked ? ' is-docked' : ''}`} data-region="ai-chat" aria-label={t('aiChat.title')}>
      <header className="cv-ai-chat-head">
        <strong>{t('aiChat.title')}</strong>
        <span className="cv-help cv-ai-chat-model" data-hint="ai-chat-model">{model}</span>
        <span className="cv-help" data-hint="ai-chat-tokens" title={t('aiChat.tokensHint')}>
          {turn ? t('aiChat.turnTokens', { input: tokens(turn.inputTokens), output: tokens(turn.outputTokens) }) + costNote(turn, costWords) + ' · ' : ''}
          {t('aiChat.sessionTokens', { input: tokens(session.inputTokens), output: tokens(session.outputTokens) }) + costNote(session, costWords)}
        </span>
        <span className="cv-ai-chat-tools">
          <IconButton icon="plus" label={t('aiChat.newConversation')} disabled={running || items.length === 0} onClick={() => setConfirmNew(true)} region="ai-chat-new" />
          <IconButton icon="page" label={t('runbooks.toggle')} pressed={showRunbooks} onClick={toggleRunbooks} region="ai-chat-runbooks" />
          <IconButton icon={docked ? 'pop-out' : 'pin'} label={docked ? t('aiChat.float') : t('aiChat.dock')} onClick={() => dock(!docked)} region="ai-chat-dock" />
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
          busy={running || off}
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
      <div className="cv-ai-chat-body" ref={body} data-region="ai-chat-body" aria-live="polite">
        {off && <p className="cv-help" data-hint="ai-chat-off">{t('aiChat.off')}</p>}
        {!off && items.length === 0 && <p className="cv-help">{t('aiChat.empty')}</p>}
        {items.map((item, i) => (
          <Item key={i} item={item} projectId={projectId} changes={changes} onOpenApproval={openApproval} />
        ))}
        {running && <p className="cv-help cv-ai-chat-running" data-hint="ai-chat-running">{t('aiChat.thinking')}</p>}
      </div>
      {problem && <p className="cv-help cv-update-problem" role="alert" data-hint="ai-chat-problem">{problem}</p>}
      <footer className="cv-ai-chat-foot">
        <p className="cv-help cv-ai-chat-caution" data-hint="ai-chat-caution">{t('aiChat.caution')}</p>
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
          disabled={off || !isDesktop}
          placeholder={t('aiChat.placeholder')}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault();
              void send();
            }
          }}
        />
        {running ? (
          <button type="button" className="cv-btn cv-btn-stop" data-action="ai-chat-stop" onClick={() => void stopTurn()}>
            {t('aiChat.stop')}
          </button>
        ) : (
          <button type="button" className="cv-btn cv-btn-primary" data-action="ai-chat-send" disabled={off || !text.trim()} onClick={() => void send()}>
            {t('aiChat.send')}
          </button>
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
  const noFolder = !library.folders.project && !library.folders.library;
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
function Answer({ text, projectId }: { text: string; projectId: string }) {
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
              <p data-hint="cite-label">{resolvedLabel(opened.resolved)}</p>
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

/** The marks the check left on an answer once its turn ended. */
function Grounding({ item }: { item: Extract<ChatItem, { kind: 'grounding' }> }) {
  return (
    <div className="cv-ai-grounding" data-kind="grounding">
      <strong>{t('aiChat.groundingTitle')}</strong>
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
    </div>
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

function Item({ item, projectId, changes, onOpenApproval }: { item: ChatItem; projectId: string; changes: ReturnType<typeof useStore.getState>['aiChanges']; onOpenApproval: (id: string | null) => void }) {
  if (item.kind === 'user') return <div className="cv-ai-msg is-user" data-kind="user">{item.text}</div>;
  if (item.kind === 'assistant') return <Answer text={item.text} projectId={projectId} />;
  if (item.kind === 'notice') return <div className={`cv-ai-msg is-notice is-${item.tone}`} data-kind="notice">{item.text}</div>;
  if (item.kind === 'grounding') return <Grounding item={item} />;
  if (item.kind === 'suggestions') return <Suggestions item={item} />;
  const change = item.changeId ? changes[item.changeId] : undefined;
  const isProposal = item.name === 'propose_config_change' || item.name === 'propose_save_config';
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
