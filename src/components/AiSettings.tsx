import { useTimes } from './useTimes';
import { useCallback, useEffect, useRef, useState } from 'react';

import { t } from '../i18n';
import { activityInvestigation, activityOutcomeKey } from '../lib/aiActivity';
import { contextStops, inK, nearestStop } from '../lib/contextStops';
import { ipc, isDesktop, type AiContextCheck, type AiModel, type AiProviderId, type AiSettingsDto, type AppLogInfo, type Change, type LibraryStatusDto, type McpActivity, type McpClientId, type McpStatus, type Plan } from '../lib/ipc';
import { fileStamp, saveExport, slug } from '../lib/exports';
import { SavedTo } from './ShowInFolder';
import { agreeToAssistants, agreeToSend, agreementFor, isThisComputer } from '../lib/aiConsent';
import { canPlanRollback } from '../lib/changes';
import { isOllamaCloudModel, modelChoices } from '../lib/aiModels';
import { onPrivacyChanged, UNASSIGNED, workspaceOf, workspacePrivacy, type Workspace, type WorkspaceKey, type WorkspaceSettings } from '../lib/workspaces';
import { useStore } from '../state/store';
import { confirmInApp } from '../lib/ask';
import { LiveSessionSetup } from './Investigations';
import { useSettingsSection } from './settingsSection';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { bridgeOff, providerAllowed } from '../lib/adminPolicy';
import { problemText } from '../lib/problem';

/**
 * AI's settings, in two places. The application's (`app`, on the start
 * screen): the chat on or off, the providers and models, AI assistants
 * through MCP, how long records are kept and the log. A project's
 * (`project`, inside it): its own documents folder and its workspace's, what assistants asked in it, its live
 * session and investigations, its change record, and clearing its chat.
 */
export function AiSettings({ scope }: { scope: 'app' | 'project' }) {
  const section = useSettingsSection();
  // One copy of the settings and of the models each provider listed, so the
  // list a provider's card fetched is the one the chat's Model offers. The
  // model is chosen in one place, beside the chat's provider.
  const shared = useAiSettings();
  const [listed, setListed] = useState<Partial<Record<AiProviderId, AiModel[]>>>({});
  if (scope === 'project') {
    return (
      <section {...section('aiproject')} className="cv-settings-block" data-region="ai-project">
        <h2>{t('settings.aiProject')}</h2>
        <WorkspacePrivacySection />
        <DocumentsSection />
        <McpActivitySection />
        <LiveSessionSetup />
        <ChangeHistory />
        <ProjectChatClear />
      </section>
    );
  }
  return (
    <section {...section('ai')} className="cv-settings-block" data-region="ai">
      <h2>{t('settings.ai')}</h2>
      <ChatSection ai={shared} listed={listed} />
      <ProvidersSection ai={shared} listed={listed} setListed={setListed} />
      <DocumentsNote />
      <McpSection localOnly={!!shared.settings?.localOnly} ai={shared} />
      <EveryWorkspacePrivacy appOn={!!(shared.settings?.localOnlyApp ?? shared.settings?.localOnly)} />
      <RetentionSection />
    </section>
  );
}

const PROVIDER_NAMES: Record<AiProviderId, string> = { anthropic: 'Anthropic', openai: 'OpenAI', ollama: 'Ollama', snowflake: 'Snowflake Cortex', local: t('aiSettings.providerLocal') };

/** The providers local only accepts while their address is this computer. */
const LOCAL_PROVIDERS: readonly AiProviderId[] = ['ollama', 'local'];

/** Models offered before a list is fetched — fetching is a call to the
 *  provider, made only when Refresh models is pressed. */
const SUGGESTED: Record<AiProviderId, string[]> = {
  anthropic: ['claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5', 'claude-fable-5-2'],
  openai: [],
  ollama: ['qwen3', 'llama3.1', 'mistral-small3.1', 'gpt-oss'],
  snowflake: ['claude-sonnet-5-5', 'claude-opus-5-5', 'claude-haiku-5-5', 'claude-sonnet-4-5', 'openai-gpt-5.4', 'openai-gpt-5'],
  local: [],
};

type Ai = ReturnType<typeof useAiSettings>;

const OTHER = '\u0000other';

function ModelPicker({ provider, chosen, listed, onChoose, field }: { provider: AiProviderId; chosen: string; listed: readonly AiModel[]; onChoose: (id: string) => void; field: string }) {
  const [typing, setTyping] = useState(false);
  const choices = modelChoices(chosen, listed, SUGGESTED[provider]);
  if (typing) {
    return (
      <input
        className="cv-input"
        data-field={field}
        autoFocus
        defaultValue={chosen}
        placeholder={t('aiSettings.modelTyped')}
        onBlur={(e) => {
          setTyping(false);
          if (e.target.value.trim() && e.target.value.trim() !== chosen) onChoose(e.target.value.trim());
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur();
          if (e.key === 'Escape') setTyping(false);
        }}
      />
    );
  }
  return (
    <select
      className="cv-input"
      data-field={field}
      value={chosen}
      onChange={(e) => {
        if (e.target.value === OTHER) setTyping(true);
        else onChoose(e.target.value);
      }}
    >
      {!chosen.trim() && <option value="" disabled>{t('aiSettings.modelNone')}</option>}
      {choices.map((m) => (
        <option key={m.id} value={m.id}>
          {m.id}
          {m.label ? ` (${m.label})` : ''}
          {m.tools === false ? ` — ${t('aiSettings.noTools')}` : ''}
          {provider === 'ollama' && (m.cloud || isOllamaCloudModel(m.id)) ? ` — ${t('aiSettings.runsInCloud')}` : ''}
        </option>
      ))}
      <option value={OTHER}>{t('aiSettings.modelOther')}</option>
    </select>
  );
}

function useAiSettings(first = 'chat') {
  const [settings, setSettings] = useState<AiSettingsDto | null>(null);
  // What went wrong and in which part of the page it was asked for: the
  // parts share these settings, and each shows only its own, so a refusal
  // is on the page once, beside what was pressed.
  // A typed field keeps its own refusal: see `TypedSetting`.
  const [wrong, setWrong] = useState<{ at: string; text: string } | null>(null);
  // The settings on their way to being kept, each with the value asked for.
  const [saving, setSaving] = useState<Record<string, string | null>>({});
  useEffect(() => {
    // Settings that could not be read are said in the page's first part.
    void ipc.aiSettings().then(setSettings).catch((e: unknown) => setWrong({ at: first, text: problemText(e) }));
    // eslint-disable-next-line react-hooks/exhaustive-deps -- read once, when the page opens
  }, []);
  /** Asks for a setting to be kept, and resolves to why it was not, or
   *  null. What it says is shown by whoever asked. */
  const keep = async (key: string, value: string | null): Promise<string | null> => {
    setSaving((now) => ({ ...now, [key]: value }));
    try {
      setSettings(await ipc.aiSettingSet(key, value));
      return null;
    } catch (e) {
      return problemText(e);
    } finally {
      setSaving((now) => Object.fromEntries(Object.entries(now).filter(([k]) => k !== key)));
    }
  };
  /** Resolves whether the setting was kept, so a step that depends on it
   *  is not taken after one that failed. */
  const setFrom = async (at: string, key: string, value: string | null): Promise<boolean> => {
    setWrong(null);
    const why = await keep(key, value);
    if (why !== null) setWrong({ at, text: why });
    return why === null;
  };
  /** One part of the page's view of the shared settings. */
  const part = (at: string) => ({
    problem: wrong?.at === at ? wrong.text : null,
    setProblem: (text: string | null) => setWrong(text === null ? null : { at, text }),
    set: (key: string, value: string | null) => setFrom(at, key, value),
  });
  /** A tick kept as a setting: shown as asked for from the moment it is
   *  pressed, marked busy until it is kept, and deaf to a second press
   *  meanwhile. Not kept, it goes back to what the settings say. */
  const tick = (at: string, key: string, kept: boolean, on = '1', off: string | null = null) => ({
    checked: key in saving ? saving[key] === on : kept,
    'aria-busy': key in saving ? (true as const) : undefined,
    onChange: (e: { target: { checked: boolean } }) => {
      if (!(key in saving)) void setFrom(at, key, e.target.checked ? on : off);
    },
  });
  return { settings, setSettings, part, tick, saving, keep };
}

/**
 * A setting that is typed. It shows the value kept, whenever and by whatever
 * that changes, until something else is typed over it. Leaving the field
 * saves only what differs from the value kept, so passing through it never
 * writes a value shown back as one chosen. A refusal is said right under the
 * field and stays, with what was typed, until this field is put right:
 * saving another setting does not take it away.
 */
function TypedSetting({ ai, setting, kept, label, className = 'cv-input', ...input }: { ai: Ai; setting: string; kept: string; label: string } & Omit<React.InputHTMLAttributes<HTMLInputElement>, 'value' | 'defaultValue' | 'onChange' | 'onBlur'> & { 'data-field': string }) {
  // What was typed over the value that was kept then, and why it was
  // refused. It lapses when the value kept becomes another.
  const [draft, setDraft] = useState<{ over: string; text: string; refused?: string } | null>(null);
  const own = draft?.over === kept ? draft : null;
  const refused = own?.refused;
  const leave = async () => {
    if (!own) return;
    const text = own.text.trim();
    if (text === kept) {
      setDraft(null);
      return;
    }
    const why = await ai.keep(setting, text || null);
    setDraft((now) => (now?.text !== own.text ? now : why === null ? null : { ...now, refused: why }));
  };
  return (
    <label className="cv-field">
      <span>{label}</span>
      <input
        {...input}
        className={className}
        value={own?.text ?? kept}
        aria-invalid={refused ? true : undefined}
        aria-describedby={refused ? `ai-refused-${setting}` : undefined}
        onChange={(e) => {
          const text = e.target.value;
          setDraft((now) => ({ over: kept, text, refused: now?.over === kept ? now.refused : undefined }));
        }}
        onBlur={() => void leave()}
      />
      {refused && <span id={`ai-refused-${setting}`} className="cv-help cv-update-problem" role="alert" data-hint="ai-providers-problem">{refused}</span>}
    </label>
  );
}

/**
 * The open project's workspace's two privacy switches: local only, and
 * whether an assistant may use its projects. They combine with this
 * computer's local-only switch (on the start screen), which holds in every
 * workspace. Only the open project's workspace can be written while a
 * project is open; each change is audited by Rust.
 */
function WorkspacePrivacySection() {
  const projectId = useStore((st) => st.meta?.id ?? '');
  const [ws, setWs] = useState<{ id: string; name: string } | null>(null);
  const [values, setValues] = useState<WorkspaceSettings>({});
  const [appOn, setAppOn] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const load = useCallback(async () => {
    const tree = await ipc.listWorkspaces();
    const id = workspaceOf(tree, projectId);
    const w = tree.workspaces.find((x) => x.id === id);
    setWs({ id, name: w?.name ?? id });
    setValues(await ipc.getWorkspaceSettings(id));
    setAppOn(!!(await ipc.aiSettings())?.localOnlyApp);
  }, [projectId]);
  useEffect(() => {
    let live = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    void load().catch((e: unknown) => live && setProblem(problemText(e)));
    return () => { live = false; };
  }, [load]);

  if (!ws) return problem ? <p className="cv-help cv-update-problem" role="alert">{problem}</p> : null;

  const change = async (key: WorkspaceKey, on: boolean) => {
    setBusy(true);
    setProblem(null);
    try {
      setValues(await ipc.setWorkspaceSetting(ws.id, key, on ? '1' : null));
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setBusy(false);
    }
  };
  const eff = workspacePrivacy(appOn, values);
  const allowNote = eff.assistantsIn ? 'aiSettings.ws.allowedOn' : eff.localOnly ? 'aiSettings.ws.allowedLocal' : 'aiSettings.ws.allowedOff';
  return (
    <div className="cv-ai-part" data-region="ai-workspace" data-workspace={ws.id} data-unassigned={ws.id === UNASSIGNED ? '1' : '0'}>
      <h3>{t('aiSettings.ws.title', { name: ws.name })}</h3>
      <p className="cv-help">{t('aiSettings.ws.intro')}</p>
      <label className="cv-check" title={t('aiSettings.ws.localOnlyHint')}>
        <input type="checkbox" data-field="ws-local-only" disabled={busy || appOn} checked={eff.localOnly} onChange={(e) => void change('aiLocalOnly', e.target.checked)} />
        {t('aiSettings.ws.localOnly')}
      </label>
      <p className="cv-help" data-hint="ws-local-only-note" data-by={eff.localOnlyBy}>{t(`aiSettings.ws.${eff.localOnlyBy === 'app' ? 'byApp' : eff.localOnlyBy === 'workspace' ? 'byWorkspace' : 'none'}`)}</p>
      <label className="cv-check" title={t('aiSettings.ws.allowHint')}>
        <input type="checkbox" data-field="ws-mcp-allowed" disabled={busy || appOn} checked={values.mcpAllowed === '1'} onChange={(e) => void change('mcpAllowed', e.target.checked)} />
        {t('aiSettings.ws.allow')}
      </label>
      <p className="cv-help" data-hint="ws-mcp-allowed-note">{t(allowNote)}</p>
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/**
 * Every workspace's two privacy switches, on the start screen: the same
 * values, written through the same commands, as a project's own Settings
 * shows for its workspace. No project is open here, so each workspace's
 * switches can be written. This computer's local-only switch holds in every
 * workspace and holds these controls while it is on.
 */
function EveryWorkspacePrivacy({ appOn }: { appOn: boolean }) {
  const [workspaces, setWorkspaces] = useState<Workspace[] | null>(null);
  const [values, setValues] = useState<Record<string, WorkspaceSettings>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const load = useCallback(async () => {
    const tree = await ipc.listWorkspaces();
    const read = await Promise.all(tree.workspaces.map(async (w) => [w.id, await ipc.getWorkspaceSettings(w.id)] as const));
    setWorkspaces(tree.workspaces);
    setValues(Object.fromEntries(read));
  }, []);
  useEffect(() => {
    let live = true;
    const reload = () => void load().catch((e: unknown) => live && setProblem(problemText(e)));
    reload();
    const off = onPrivacyChanged(reload);
    return () => { live = false; off(); };
  }, [load]);

  const change = async (workspaceId: string, key: WorkspaceKey, on: boolean) => {
    setBusy(workspaceId);
    setProblem(null);
    try {
      const now = await ipc.setWorkspaceSetting(workspaceId, key, on ? '1' : null);
      setValues((v) => ({ ...v, [workspaceId]: now }));
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="cv-ai-part" data-region="ai-every-workspace">
      <h3>{t('aiSettings.wsAll.title')}</h3>
      <p className="cv-help">{t('aiSettings.wsAll.intro')}</p>
      {appOn && <p className="cv-help" data-hint="ws-all-held">{t('aiSettings.wsAll.held')}</p>}
      {workspaces && (
        <table className="cv-table cv-ws-privacy">
          <thead>
            <tr><th>{t('aiSettings.wsAll.workspace')}</th><th>{t('aiSettings.wsAll.localOnly')}</th><th>{t('aiSettings.wsAll.allow')}</th></tr>
          </thead>
          <tbody>
            {workspaces.map((w) => {
              const own = values[w.id] ?? {};
              const eff = workspacePrivacy(appOn, own);
              const held = appOn || busy === w.id;
              return (
                <tr key={w.id} data-workspace={w.id} data-unassigned={w.id === UNASSIGNED ? '1' : '0'} data-state={eff.localOnly ? 'localOnly' : eff.assistantsIn ? 'assistantsAllowed' : 'assistantsOut'}>
                  <td>{w.id === UNASSIGNED ? t('aiSettings.wsAll.unassigned') : w.name}</td>
                  <td>
                    <input type="checkbox" data-field="ws-local-only" aria-label={t('aiSettings.wsAll.localOnlyFor', { name: w.name })}
                      disabled={held} checked={eff.localOnly} onChange={(e) => void change(w.id, 'aiLocalOnly', e.target.checked)} />
                  </td>
                  <td>
                    <input type="checkbox" data-field="ws-mcp-allowed" aria-label={t('aiSettings.wsAll.allowFor', { name: w.name })}
                      disabled={held} checked={own.mcpAllowed === '1'} onChange={(e) => void change(w.id, 'mcpAllowed', e.target.checked)} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/** On the start screen no workspace is open, so no documents folder is
 *  chosen there: it says where to choose one. */
function DocumentsNote() {
  return (
    <div data-region="ai-documents">
      <h3>{t('docs.title')}</h3>
      <p className="cv-help" data-hint="docs-per-workspace">{t('docs.perWorkspace')}</p>
    </div>
  );
}

/** The folders of the engineer's own documents the chat searches first:
 *  the project's, and its workspace's, shared by that customer's projects
 *  and by no other's. Rust reads them; this lists what it found. */
function DocumentsSection() {
  const projectId = useStore((s) => s.meta?.id ?? null);
  const [status, setStatus] = useState<LibraryStatusDto | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const refresh = useCallback(async () => {
    setBusy(true);
    try {
      setStatus(await ipc.libraryStatus());
      setProblem(null);
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setBusy(false);
    }
  }, []);
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    void refresh();
  }, [refresh, projectId]);
  const choose = async (scope: 'library' | 'project') => {
    const current = (scope === 'library' ? status?.folders.library : status?.folders.project) ?? undefined;
    const picked = await ipc.pickFolder(t('docs.chooseTitle'), current);
    if (!picked) return;
    setBusy(true);
    try {
      setStatus(await ipc.libraryFolderSet(scope, picked));
      setProblem(null);
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setBusy(false);
    }
  };
  const clear = async (scope: 'library' | 'project') => {
    try {
      setStatus(await ipc.libraryFolderSet(scope, null));
    } catch (e) {
      setProblem(problemText(e));
    }
  };
  const row = (scope: 'library' | 'project', label: string, hint: string, path: string | null | undefined, disabled: boolean) => (
    <div className="cv-docs-folder" data-region={`docs-folder-${scope}`}>
      <span className="cv-docs-folder-label">
        <strong>{label}</strong>
        <span className="cv-help">{disabled ? t('docs.noProject') : hint}</span>
      </span>
      <code className="cv-docs-path" data-field={`docs-path-${scope}`}>{path ?? t('docs.notSet')}</code>
      <span className="cv-row">
        <button type="button" className="cv-btn cv-btn-small" data-action={`docs-choose-${scope}`} disabled={disabled || busy || !isDesktop} onClick={() => void choose(scope)}>{t('docs.choose')}</button>
        <button type="button" className="cv-btn cv-btn-small" data-action={`docs-clear-${scope}`} disabled={disabled || !path} onClick={() => void clear(scope)}>{t('docs.clear')}</button>
      </span>
    </div>
  );
  const docs = status?.documents ?? [];
  const folder = status?.folders.project || status?.folders.library || docs.some((d) => d.attached);
  return (
    <div data-region="ai-documents">
      <h3>{t('docs.title')}</h3>
      <p className="cv-help">{t('docs.intro')}</p>
      <details className="cv-docs-tips" data-region="docs-tips">
        <summary>{t('docs.tips.title')}</summary>
        <ul className="cv-help">
          {(['where', 'kinds', 'best', 'pdf', 'runbook', 'ask'] as const).map((k) => (
            <li key={k}>{t(`docs.tips.${k}`)}</li>
          ))}
        </ul>
      </details>
      {row('project', t('docs.project'), t('docs.projectHint'), status?.folders.project, !projectId)}
      {row('library', t('docs.library'), t('docs.libraryHint'), status?.folders.library, !projectId)}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
      {folder && (
        <>
          <p className="cv-help cv-row" data-hint="docs-count">
            {docs.length === 0 ? t('docs.none') : t('docs.count', { count: docs.length })}
            <button type="button" className="cv-btn cv-btn-small" data-action="docs-refresh" disabled={busy} onClick={() => void refresh()}>{t('docs.refresh')}</button>
          </p>
          {docs.length > 0 && (
            <ul className="cv-docs-list" data-region="docs-list">
              {docs.map((d) => (
                <li key={`${d.project ? 'p' : 'l'}:${d.name}`} data-doc={d.name} data-kind={d.runbook ? 'runbook' : d.kind}>
                  <code>{d.name}</code>
                  <span className="cv-help"> · {t(d.attached ? 'docs.whose.attached' : d.project ? 'docs.whose.project' : 'docs.whose.library')}</span>
                  {d.runbook && <span className="cv-docs-badge"> {t('docs.runbook', { count: d.parts.length })}</span>}
                  {d.copyOf && <span className="cv-help"> · {t('docs.copyOf', { name: d.copyOf })}</span>}
                  {d.error && <span className="cv-help cv-update-problem"> · {t('docs.unreadable', { why: d.error })}</span>}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}

/** 1. The chat inside Corelens: on or off, which provider, which model. */
function ChatSection({ ai, listed }: { ai: Ai; listed: Partial<Record<AiProviderId, AiModel[]>> }) {
  const policy = useAdminPolicy();
  const aiOff = policy?.aiMode === 'off';
  const heldLocal = policy?.aiMode === 'local-only';
  const { settings } = ai;
  const { set, problem, setProblem } = ai.part('chat');
  const [result, setResult] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  // The chat being turned on or off: what was asked for, from the answer
  // to the question until both settings are kept. The box shows it at once
  // and takes no second press meanwhile.
  const [turning, setTurning] = useState<boolean | null>(null);
  if (!settings) return <div data-region="ai-chat-settings">{!isDesktop && <p className="cv-help">{t('ai.desktopOnly')}</p>}</div>;
  const p = settings.provider;
  // Nothing is turned on, and no other provider is chosen while it is on,
  // before the person has been told where questions go and has agreed.
  const turn = async (on: boolean) => {
    if (turning !== null) return;
    if (!on) {
      setTurning(false);
      try {
        await set('aiChatEnabled', null);
      } finally {
        setTurning(null);
      }
      return;
    }
    // What the question names, written down before it is asked: Rust keeps
    // the agreement only if that is still what is chosen when the answer
    // comes, and the chat is turned on only if it was kept.
    const named = agreementFor(settings, p);
    if (!(await agreeToSend(settings, p, t('aiAgree.yesOn')))) return;
    setTurning(true);
    try {
      if (!(await set('aiChatAgreed', named))) return;
      await set('aiChatEnabled', '1');
    } finally {
      setTurning(null);
    }
  };
  const choose = async (id: AiProviderId) => {
    if (!settings.chatEnabled) {
      await set('aiProvider', id);
      return;
    }
    const named = agreementFor(settings, id);
    if (!(await agreeToSend(settings, id, t('aiAgree.yesSwitch')))) return;
    // Agreed to only once it is the provider chosen; a choice that was not
    // kept leaves the agreement where it was.
    if (!(await set('aiProvider', id))) return;
    await set('aiChatAgreed', named);
  };
  const test = async () => {
    setTesting(true);
    setResult(null);
    setProblem(null);
    try {
      setResult(await ipc.aiTestConnection(p));
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setTesting(false);
    }
  };
  return (
    <div className="cv-ai-part" data-region="ai-chat-settings">
      <h3>{t('aiSettings.chatTitle')}</h3>
      <p className="cv-help">{t('aiSettings.chatIntro')}</p>
      <label className="cv-check">
        <input type="checkbox" data-field="ai-chat-enabled" checked={(turning ?? settings.chatEnabled) && !aiOff} disabled={aiOff} aria-busy={turning !== null ? true : undefined} onChange={(e) => void turn(e.target.checked)} />
        {t('aiSettings.chatEnable')}
        {turning !== null && <span className="cv-help" role="status" data-hint="ai-chat-saving">{t('aiSettings.saving')}</span>}
      </label>
      <div className="cv-ai-rule" data-region="ai-chat-rule">
        <strong>{t('aiSettings.chatRuleTitle')}</strong>
        <ul>
          <li data-rule="reads">{t('aiSettings.chatRuleReads')}</li>
          <li data-rule="changes">{t('aiSettings.chatRuleChanges')}</li>
          <li data-rule="never">{t('aiSettings.chatRuleNever')}</li>
          <li data-rule="kept">{t('aiSettings.chatRuleKept')}</li>
        </ul>
      </div>
      <ManagedNote policyKey="aiMode" />
      <label className="cv-check" title={t('aiSettings.localOnlyHint')}>
        <input type="checkbox" data-field="ai-local-only" {...ai.tick('chat', 'aiLocalOnly', heldLocal || (settings.localOnlyApp ?? !!settings.localOnly))} disabled={heldLocal || aiOff} />
        {t('aiSettings.localOnly')}
      </label>
      <p className="cv-help" data-hint="ai-local-only-every">{t('aiSettings.localOnlyEvery')}</p>
      {policy?.auditSyslog && <p className="cv-help" data-hint="ai-local-only-policy-syslog">{t('aiSettings.localOnlyPolicySyslog', { host: policy.auditSyslog.host })}</p>}
      <label className="cv-check" title={t('aiSettings.holdPersonalHint')}>
        <input type="checkbox" data-field="ai-hold-personal" {...ai.tick('chat', 'aiHoldPersonal', !!settings.holdPersonal)} />
        {t('aiSettings.holdPersonal')}
      </label>
      <label className="cv-check" title={t('aiSettings.connectedToolsHint')}>
        <input type="checkbox" data-field="ai-connected-tools" {...ai.tick('chat', 'aiConnectedTools', !!settings.connectedTools)} />
        {t('aiSettings.connectedTools')}
      </label>
      {settings.localOnly && <p className="cv-help" data-hint="ai-local-only-note">{t('aiSettings.localOnlyNote')}</p>}
      {settings.localOnly && settings.providerAfter && (
        <p className="cv-help" data-hint="ai-provider-after">{t('aiSettings.providerAfter', { name: PROVIDER_NAMES[settings.providerAfter] })}</p>
      )}
      <div className="cv-row">
        <label className="cv-field">
          <span>{t('aiSettings.provider')}</span>
          <select className="cv-input" data-field="ai-provider" value={p} onChange={(e) => void choose(e.target.value as AiProviderId)}>
            {(Object.keys(PROVIDER_NAMES) as AiProviderId[]).map((id) => (
              <option key={id} value={id} disabled={(!!settings.localOnly && !LOCAL_PROVIDERS.includes(id)) || !providerAllowed(policy, id)}>{PROVIDER_NAMES[id]}</option>
            ))}
          </select>
          <ManagedNote policyKey="aiProviders" />
        </label>
        <label className="cv-field">
          <span>{t('aiSettings.model')}</span>
          <ModelPicker provider={p} chosen={settings.models[p] ?? ''} listed={listed[p] ?? []} field="ai-chat-model" onChoose={(id) => void set(`aiModel.${p}`, id)} />
        </label>
        <button type="button" className="cv-btn" data-action="ai-test-connection" disabled={!settings.chatEnabled || testing} onClick={() => void test()}>
          {testing ? t('aiSettings.testing') : t('aiSettings.test')}
        </button>
      </div>
      {!settings.chatEnabled && <p className="cv-help" data-hint="ai-chat-off-note">{t('aiSettings.offNote')}</p>}
      {result && <p className="cv-help" role="status" data-hint="ai-test-result">{result}</p>}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
      <p className="cv-help">{t('aiSettings.data')}</p>
    </div>
  );
}

/** 2. Each provider: its key (kept in the system keychain), its address,
 *  its models. */
function ProvidersSection({ ai, listed: models, setListed: setModels }: { ai: Ai; listed: Partial<Record<AiProviderId, AiModel[]>>; setListed: (m: Partial<Record<AiProviderId, AiModel[]>>) => void }) {
  const { settings, setSettings } = ai;
  const { set, problem, setProblem } = ai.part('providers');
  const [lastRequest, setLastRequest] = useState<{ provider: AiProviderId; body: string } | null>(null);
  // One provider at a time; until one is chosen here, the chat's.
  const [picked, setPicked] = useState<AiProviderId | null>(null);
  // A local provider's context: what a chat needs against what it is set
  // to, worked out in Rust with nothing sent; and what a local AI server
  // said its model is loaded with, read only when Refresh models is pressed.
  const [contextCheck, setContextCheck] = useState<Partial<Record<AiProviderId, AiContextCheck>>>({});
  const [contextRead, setContextRead] = useState<AiContextCheck | null>(null);
  // LM Studio is loading the model, which takes minutes.
  const [loading, setLoading] = useState(false);
  // Sent here for this part alone (the chat, which has no key to ask with):
  // it is further down than the section's top.
  const part = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!settings || useStore.getState().appSettingsPart !== 'ai-providers') return;
    useStore.setState({ appSettingsPart: null });
    part.current?.scrollIntoView({ block: 'start' });
  }, [settings]);
  const shownNow = picked ?? settings?.provider;
  const contextKey = shownNow && settings ? `${shownNow}|${settings.models[shownNow] ?? ''}|${settings.contextTokens?.[shownNow] ?? ''}|${settings.mayChange?.[shownNow] ?? ''}` : '';
  useEffect(() => {
    if (shownNow !== 'ollama' && shownNow !== 'local') return;
    let live = true;
    void ipc.aiContextCheck(shownNow, false).then((c) => {
      if (live && c) setContextCheck((was) => ({ ...was, [shownNow]: c }));
    }).catch(() => undefined);
    return () => {
      live = false;
    };
    // contextKey stands for what the check depends on.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [contextKey]);
  if (!settings) return null;
  const shown = picked ?? settings.provider;
  // A provider the settings do not name is one the keychain could not be
  // read for: whether it has a key is not known, and is said so.
  const optionLabel = (p: AiProviderId) =>
    p === 'ollama' || p === 'local'
      ? t(isThisComputer((p === 'ollama' ? settings.ollamaBaseUrl : settings.localBaseUrl) ?? '') ? 'aiSettings.optLocal' : 'aiSettings.optAway', { name: PROVIDER_NAMES[p] })
      : t(settings.keys[p] === undefined ? 'aiSettings.optKeyUnread' : settings.keys[p] ? 'aiSettings.optKeyKept' : 'aiSettings.optNoKey', { name: PROVIDER_NAMES[p] });
  const run = async (f: () => Promise<void>) => {
    setProblem(null);
    try {
      await f();
    } catch (e) {
      setProblem(problemText(e));
    }
  };
  const refresh = (p: AiProviderId) => run(async () => {
    setModels({ ...models, [p]: await ipc.aiModels(p) });
    if (p === 'local') setContextRead(await ipc.aiContextCheck('local', true));
  });
  const contextPart = (p: 'ollama' | 'local', chosen: string) => {
    const value = settings.contextTokens?.[p] ?? (p === 'ollama' ? 65536 : 32768);
    const check = contextCheck[p];
    const read = p === 'local' && contextRead && contextRead.model === chosen && contextRead.loaded != null ? contextRead : null;
    const fix = read ? read.fix : check?.fix ?? '';
    const max = read?.max ?? (models[p] ?? []).find((m) => m.id === chosen)?.maxContext ?? null;
    const stops = contextStops(max);
    return (
      <>
        <label className="cv-field">
          <span>{t('aiSettings.contextSlider', { size: inK(value) })}</span>
          <input
            type="range"
            min={0}
            max={stops.length - 1}
            step={1}
            value={nearestStop(stops, value)}
            aria-valuetext={inK(value)}
            data-field={`ai-context-slider-${p}`}
            onChange={(e) => void set(`aiContext.${p}`, String(stops[Number(e.target.value)] ?? value))}
          />
          <span className="cv-help">{t('aiSettings.contextStops', { least: inK(stops[0]!), most: inK(stops[stops.length - 1]!) })}</span>
        </label>
        <TypedSetting
          key={p}
          ai={ai}
          setting={`aiContext.${p}`}
          kept={String(value)}
          label={t('aiSettings.contextLength')}
          data-field={`ai-context-${p}`}
          type="number"
          inputMode="numeric"
          min={2048}
          step={1024}
        />
        <p className="cv-help">{t(p === 'ollama' ? 'aiSettings.contextHintOllama' : 'aiSettings.contextHintLocal')}</p>
        {p === 'local' && (
          <div className="cv-row">
            <button type="button" className="cv-btn cv-btn-small" data-action="ai-context-load" disabled={!settings.chatEnabled || !chosen.trim() || loading} title={t('aiSettings.contextLoadHint')}
              onClick={() => {
                setLoading(true);
                void run(async () => setContextRead(await ipc.aiContextLoad())).finally(() => setLoading(false));
              }}>
              {loading ? t('aiSettings.contextLoading') : t('aiSettings.contextLoad', { size: inK(value) })}
            </button>
          </div>
        )}
        {read && (
          <p className="cv-help" data-hint={`ai-context-loaded-${p}`}>
            {read.max != null ? t('aiSettings.contextLoadedMax', { n: read.loaded ?? 0, max: read.max }) : t('aiSettings.contextLoaded', { n: read.loaded ?? 0 })}
          </p>
        )}
        {fix && check && (
          <p className="cv-help cv-update-problem" data-hint={`ai-context-short-${p}`}>{t('aiSettings.contextShort', { needed: (read ?? check).needed, fix })}</p>
        )}
      </>
    );
  };
  const card = (p: AiProviderId) => {
    const list = models[p] ?? [];
    const chosen = settings.models[p] ?? '';
    const known = list.find((m) => m.id === chosen);
    const mayChange = settings.mayChange?.[p];
    return (
      <div className="cv-ai-provider" key={p} data-provider={p}>
        {mayChange !== undefined && (
          <div className="cv-row">
            <label className="cv-check" title={t('aiSettings.mayChangeHint')}>
              <input type="checkbox" data-field={`ai-may-change-${p}`} {...ai.tick('providers', `aiMayChange.${p}`, mayChange, '1', '0')} />
              {t('aiSettings.mayChange')}
            </label>
            {!mayChange && <span className="cv-chip" data-hint={`ai-diagnose-only-${p}`}>{t('aiSettings.diagnoseOnly')}</span>}
          </div>
        )}
        {mayChange !== undefined && <p className="cv-help">{t('aiSettings.mayChangeHint')}</p>}
        {p !== 'ollama' && (
          <div className="cv-row">
            <span className="cv-help" data-hint={`ai-key-${p}`}>{t(settings.keys[p] === undefined ? 'keychain.unread' : settings.keys[p] ? 'aiSettings.keyKept' : 'aiSettings.keyNone')}</span>
            <button type="button" className="cv-btn cv-btn-small" data-action={`ai-key-import-${p}`} onClick={() => void run(async () => setSettings(await ipc.aiKeyImport(p)))}>
              {t('aiSettings.pasteKey')}
            </button>
            {settings.keys[p] && (
              <button type="button" className="cv-btn cv-btn-small is-danger" data-action={`ai-key-forget-${p}`} onClick={() => void run(async () => {
                if (!(await confirmInApp(t('aiSettings.forgetKeyAsk', { name: PROVIDER_NAMES[p] }), { yes: t('aiSettings.forgetKeyYes'), no: t('ask.keep'), danger: true }))) return;
                setSettings(await ipc.aiKeyForget(p));
              })}>
                {t('aiSettings.forgetKey')}
              </button>
            )}
          </div>
        )}
        {p !== 'ollama' && <p className="cv-help">{t(p === 'snowflake' ? 'aiSettings.snowflakeKeyHint' : p === 'local' ? 'aiSettings.localKeyHint' : 'aiSettings.keyHint')}</p>}
        {p === 'anthropic' && (
          <TypedSetting ai={ai} setting="aiAnthropicWorkspace" kept={settings.anthropicWorkspace ?? ''} label={t('aiSettings.anthropicWorkspace')} data-field="ai-anthropic-workspace" placeholder="wrkspc_…" spellCheck={false} />
        )}
        {p === 'anthropic' && <p className="cv-help">{t('aiSettings.anthropicWorkspaceHint')}</p>}
        {p === 'snowflake' && (
          <TypedSetting ai={ai} setting="aiSnowflakeAccount" kept={settings.snowflakeAccount ?? ''} label={t('aiSettings.snowflakeAccount')} data-field="ai-snowflake-account" placeholder="orgname-accountname" />
        )}
        {p === 'snowflake' && <p className="cv-help">{t('aiSettings.snowflakeHint')}</p>}
        {p === 'openai' && (
          <div className="cv-row">
            <TypedSetting ai={ai} setting="aiOpenAiBaseUrl" kept={settings.openaiBaseUrl} label={t('aiSettings.baseUrl')} data-field="ai-openai-base" className="cv-input cv-input-url" />
            <label className="cv-field">
              <span>{t('aiSettings.apiStyle')}</span>
              <select className="cv-input" data-field="ai-openai-style" value={settings.openaiStyle} onChange={(e) => void set('aiOpenAiStyle', e.target.value === 'chat' ? 'chat' : null)}>
                <option value="responses">{t('aiSettings.styleResponses')}</option>
                <option value="chat">{t('aiSettings.styleChat')}</option>
              </select>
            </label>
          </div>
        )}
        {p === 'ollama' && (
          <TypedSetting ai={ai} setting="aiOllamaBaseUrl" kept={settings.ollamaBaseUrl} label={t('aiSettings.baseUrl')} data-field="ai-ollama-base" className="cv-input cv-input-url" />
        )}
        {p === 'local' && (
          <TypedSetting ai={ai} setting="aiLocalBaseUrl" kept={settings.localBaseUrl ?? ''} label={t('aiSettings.baseUrl')} data-field="ai-local-base" placeholder="http://localhost:1234/v1" className="cv-input cv-input-url" />
        )}
        {p === 'local' && <p className="cv-help" data-hint="ai-local-server">{t('aiSettings.localServerHint')}</p>}
        {/* The model is chosen once, beside the chat's provider: the card
            says which this provider has, and lists what it offers. */}
        <p className="cv-help" data-hint={`ai-model-${p}`}>
          {t(p === settings.provider ? 'aiSettings.cardModel' : 'aiSettings.cardModelOther', { model: chosen.trim() || t('aiSettings.cardModelUnset') })}
        </p>
        <div className="cv-row">
          <button type="button" className="cv-btn cv-btn-small" data-action={`ai-models-${p}`} disabled={!settings.chatEnabled} onClick={() => void refresh(p)}>
            {t('aiSettings.refreshModels')}
          </button>
          <button type="button" className="cv-btn cv-btn-small" data-action={`ai-last-request-${p}`} onClick={() => void run(async () => setLastRequest({ provider: p, body: await ipc.aiLastRequest(p) }))}>
            {t('aiSettings.lastRequest')}
          </button>
        </div>
        {known?.tools === false && <p className="cv-help cv-update-problem">{t('aiSettings.modelNoTools', { model: chosen })}</p>}
        {p === 'ollama' && isOllamaCloudModel(chosen) && (
          settings.localOnly
            ? <p className="cv-help cv-update-problem" role="alert" data-hint="ai-cloud-model">{t('aiSettings.cloudModelLocalOnly', { model: chosen })}</p>
            : <p className="cv-help" data-hint="ai-cloud-model">{t('aiSettings.cloudModel', { model: chosen })}</p>
        )}
        {(p === 'ollama' || p === 'local') && contextPart(p, chosen)}
        {list.length > 0 && <p className="cv-help">{t('aiSettings.modelsListed', { count: list.length })}</p>}
        {lastRequest?.provider === p && (
          <details open className="cv-ai-last-request">
            <summary>{t('aiSettings.lastRequestTitle')}</summary>
            <p className="cv-help">{t('aiSettings.lastRequestHint')}</p>
            <pre className="cv-mono cv-ai-result" data-field={`ai-last-request-body-${p}`}>{lastRequest.body}</pre>
          </details>
        )}
      </div>
    );
  };
  return (
    <div className="cv-ai-part" data-region="ai-providers" ref={part}>
      <h3>{t('aiSettings.providersTitle')}</h3>
      {!settings.chatEnabled && <p className="cv-help">{t('aiSettings.providersOff')}</p>}
      <label className="cv-field">
        <span>{t('aiSettings.providerShown')}</span>
        <select className="cv-input" data-field="ai-provider-shown" value={shown} onChange={(e) => setPicked(e.target.value as AiProviderId)}>
          {(Object.keys(PROVIDER_NAMES) as AiProviderId[]).map((id) => (
            <option key={id} value={id}>{optionLabel(id)}</option>
          ))}
        </select>
      </label>
      {card(shown)}
      {problem && <p className="cv-help cv-update-problem" role="alert" data-hint="ai-providers-problem">{problem}</p>}
    </div>
  );
}

/** 4. How long the record, the chat and proposals are kept, and the log. */
function RetentionSection() {
  const times = useTimes();
  const own = useAiSettings('retention');
  const { settings } = own;
  const { set, problem, setProblem } = own.part('retention');
  const [log, setLog] = useState<AppLogInfo | null>(null);
  const [verbose, setVerbose] = useState(false);
  const [cleared, setCleared] = useState<number | null>(null);
  useEffect(() => {
    void ipc.appLogInfo().then((l) => {
      setLog(l);
      setVerbose(!!l && l.verboseUntilMs > Date.now());
    }).catch(() => undefined);
  }, []);
  if (!settings) return null;
  const days = (key: string, value: number, field: string) => (
    <select className="cv-input" data-field={field} value={value} onChange={(e) => void set(key, e.target.value)}>
      {[30, 90, 365].map((d) => (
        <option key={d} value={d}>{t('aiSettings.days', { n: d })}</option>
      ))}
    </select>
  );
  const verboseOn = verbose;
  const toggleVerbose = (on: boolean) => {
    // The box moves at once; Rust's answer then says until when.
    setVerbose(on);
    void ipc.appLogVerbose(on).then((l) => {
      setLog(l);
      setVerbose(l.verboseUntilMs > Date.now());
    }).catch((err: unknown) => {
      setVerbose(!on);
      setProblem(problemText(err));
    });
  };
  const clear = async () => {
    setProblem(null);
    if (!(await confirmInApp(t('aiSettings.clearAllChatsAsk'), { yes: t('aiSettings.clearAllChatsYes'), no: t('ask.keep'), danger: true }))) return;
    try {
      setCleared(await ipc.aiChatClear(true));
    } catch (e) {
      setProblem(problemText(e));
    }
  };
  return (
    <div className="cv-ai-part" data-region="ai-retention">
      <h3>{t('aiSettings.retentionTitle')}</h3>
      <div className="cv-row">
        <label className="cv-field">
          <span>{t('aiSettings.auditRetention')}</span>
          {days('aiAuditRetentionDays', settings.auditRetentionDays, 'ai-audit-retention')}
        </label>
        <label className="cv-field">
          <span>{t('aiSettings.chatRetention')}</span>
          {days('aiChatRetentionDays', settings.chatRetentionDays, 'ai-chat-retention')}
        </label>
        <label className="cv-field">
          <span>{t('aiSettings.proposalTimeout')}</span>
          <select className="cv-input" data-field="ai-proposal-timeout" value={settings.proposalTimeoutMinutes} onChange={(e) => void set('aiProposalTimeoutMinutes', e.target.value)}>
            {[5, 10, 15, 30, 60].map((m) => (
              <option key={m} value={m}>{t('aiSettings.minutes', { n: m })}</option>
            ))}
          </select>
        </label>
      </div>
      <p className="cv-help">{t('aiSettings.retentionHint')}</p>
      <div className="cv-row">
        <button type="button" className="cv-btn cv-btn-small is-danger" data-action="ai-chat-clear-all" onClick={() => void clear()}>{t('aiSettings.clearAllChats')}</button>
        {cleared !== null && <span className="cv-help" role="status">{t('aiSettings.cleared', { count: cleared })}</span>}
      </div>
      <h4>{t('aiSettings.logTitle')}</h4>
      <label className="cv-check">
        <input type="checkbox" data-field="ai-verbose-logging" checked={verboseOn} onChange={(e) => toggleVerbose(e.target.checked)} />
        {t('aiSettings.verbose')}
      </label>
      <p className="cv-help">{verboseOn && log && log.verboseUntilMs > 0 ? t('aiSettings.verboseUntil', { when: times.when(log.verboseUntilMs, false) }) : t('aiSettings.verboseHint')}</p>
      {log && (
        <p className="cv-help" data-hint="ai-log-size">
          {t('aiSettings.logSize', { size: (log.totalBytes / 1024 / 1024).toFixed(1), limit: Math.round(log.limitBytes / 1024 / 1024), folder: log.folder })}
        </p>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/** The change record: every proposal, what was decided and what happened. */
function ChangeHistory() {
  const times = useTimes();
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const live = useStore((s) => s.aiChanges);
  const openApproval = useStore((s) => s.openApproval);
  const [list, setList] = useState<Change[]>([]);
  const [plans, setPlans] = useState<Plan[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    void ipc.changeList(200).then(setList).catch((e: unknown) => setProblem(problemText(e)));
    void ipc.planList(100).then((p) => setPlans(p ?? [])).catch((e: unknown) => setProblem(problemText(e)));
  }, [live]);
  const [written, setWritten] = useState<string | null>(null);
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const exportAs = async (format: 'md' | 'csv') => {
    setProblem(null);
    setWritten(null);
    try {
      const text = await ipc.changeExport(format);
      setWritten(await saveExport(`${slug(projectName)}-config-changes-${fileStamp()}.${format}`, text, format === 'md' ? 'text/markdown' : 'text/csv', exportFolder));
    } catch (e) {
      setProblem(problemText(e));
    }
  };
  return (
    <div className="cv-ai-part" data-region="ai-changes">
      <h3>{t('changes.historyTitle')}</h3>
      <p className="cv-help">{t('changes.historyHint')}</p>
      <div className="cv-row">
        <button type="button" className="cv-btn cv-btn-small" data-action="changes-export-md" disabled={list.length === 0} onClick={() => void exportAs('md')}>{t('changes.exportMd')}</button>
        <button type="button" className="cv-btn cv-btn-small" data-action="changes-export-csv" disabled={list.length === 0} onClick={() => void exportAs('csv')}>{t('changes.exportCsv')}</button>
      </div>
      <SavedTo path={written} />
      {plans.length > 0 && (
        <ul className="cv-ai-activity" data-region="plans-list">
          {plans.map((p) => (
            <li key={p.id} data-plan={p.id} data-status={p.status}>
              <button type="button" className="cv-link-btn" onClick={() => useStore.setState({ planOpen: p.id })}>
                <span className="cv-mono">{times.when(p.createdMs)}</span> · {t('plan.inHistory', { title: p.title, count: p.steps.length })} · {t(`plan.status.${p.status}`)}
              </button>
            </li>
          ))}
        </ul>
      )}
      {list.length === 0 ? (
        <p className="cv-help" data-hint="changes-none">{t('changes.none')}</p>
      ) : (
        <ul className="cv-ai-activity" data-region="changes-list">
          {list.map((c) => (
            <li key={c.id} data-change={c.id} data-status={c.status}>
              <button type="button" className="cv-link-btn" onClick={() => openApproval(c.id)}>
                <span className="cv-mono">{times.when(c.createdMs)}</span> · {c.targets.map((x) => x.device).join(', ')} · {t(`changes.status.${c.status}`)}
                {c.targets.some((x) => canPlanRollback(x.status, c.kind)) ? ` · ${t('changes.rollbackAvailable')}` : ''}
              </button>
              <span className="cv-help"> {c.reason}</span>
            </li>
          ))}
        </ul>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/**
 * 3. Whether Claude (Claude Code or Claude Desktop, through MCP) may use
 * Corelens, how to connect it, and what it has been given.
 *
 * Off until switched on. While off nothing listens; while on, a client
 * started as `corelens-desktop-ai --mcp` can read the open project and run
 * read-only show commands through this window — and propose changes, which
 * only the approval dialog here can let through — and every call it makes
 * is listed here with exactly what it was given, already redacted.
 */
const CLIENT_KEY = 'corelens.ai.mcpClient';
function McpSection({ localOnly, ai }: { localOnly: boolean; ai: Ai }) {
  const managedOff = bridgeOff(useAdminPolicy());
  const [status, setStatus] = useState<McpStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [client, setClient] = useState<McpClientId>(() => {
    try {
      return (localStorage.getItem(CLIENT_KEY) as McpClientId | null) ?? 'claudeCode';
    } catch {
      return 'claudeCode';
    }
  });
  const chooseClient = (id: McpClientId) => {
    setClient(id);
    try {
      localStorage.setItem(CLIENT_KEY, id);
    } catch {
      // Remembering the choice is a convenience; the dropdown works without it.
    }
  };

  // Read again when local only changes above: it turns the bridge off.
  useEffect(() => {
    void ipc.mcpStatus().then(setStatus).catch((e: unknown) => setProblem(problemText(e)));
  }, [localOnly]);

  const toggle = async (on: boolean) => {
    // Asked first, in the window: what an assistant is given and where it
    // goes from there. Turning it off asks nothing.
    if (on && !(await agreeToAssistants())) return;
    // The switch moves at once; the reply then says what is really so.
    const before = status;
    setStatus((s) => (s ? { ...s, enabled: on } : s));
    setBusy(true);
    setProblem(null);
    try {
      setStatus(await ipc.mcpSetEnabled(on));
    } catch (e) {
      setStatus(before);
      setProblem(problemText(e));
    } finally {
      setBusy(false);
    }
  };

  // The notice after an upgrade: each workspace it names can be kept out
  // here, and the notice put away. Reached from the start screen, where no
  // project is open and so every workspace's switch can be written.
  const notice = status?.allowedNotice ?? [];
  const settle = async (step: () => Promise<McpStatus | null>) => {
    setBusy(true);
    setProblem(null);
    try {
      setStatus(await step());
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setBusy(false);
    }
  };
  const keepOut = (workspaceId: string) =>
    settle(async () => {
      await ipc.setWorkspaceSetting(workspaceId, 'mcpAllowed', null);
      return ipc.mcpStatus();
    });

  const copy = (which: string, text: string) => {
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(which);
      window.setTimeout(() => setCopied(null), 1500);
    });
  };

  // The one chosen, or the first if what was remembered is no longer offered.
  const setups = status?.setups ?? [];
  const setup = setups.find((x) => x.client === client) ?? setups[0];

  const state = !status
    ? null
    : status.localOnly
      ? { tone: 'off', text: t('ai.localOnlyOff') }
      : status.error
      ? { tone: 'problem', text: status.error }
      : status.listening
        ? { tone: 'on', text: t('ai.listening') }
        : { tone: 'off', text: t('ai.off') };

  return (
    <div className="cv-ai-part" data-region="ai-mcp">
      <h3>{t('aiSettings.mcpTitle')}</h3>
      <p className="cv-help">{t('ai.intro')}</p>
      {!isDesktop && <p className="cv-help">{t('ai.desktopOnly')}</p>}
      <label className="cv-check">
        <input type="checkbox" data-field="mcp-enabled" disabled={!status || busy || !!status.localOnly || managedOff} checked={!!status?.enabled && !status.localOnly && !managedOff} onChange={(e) => void toggle(e.target.checked)} />
        {t('ai.enable')}
      </label>
      {managedOff && <ManagedNote policyKey={['mcpBridge', 'aiMode', 'aiProviders']} />}
      {state && (
        <p className={state.tone === 'problem' ? 'cv-help cv-update-problem' : 'cv-help'} data-hint="mcp-state" data-tone={state.tone} role="status">
          {state.text}
        </p>
      )}
      {notice.length > 0 && (
        <div className="cv-ai-notice" data-region="mcp-allowed-notice" role="status">
          <p className="cv-help">{t('ai.allowedNotice', { count: notice.length })}</p>
          <ul>
            {notice.map((w) => (
              <li key={w.id} data-workspace={w.id}>
                <span>{w.name}</span>
                <button type="button" className="cv-btn cv-btn-small" data-action="mcp-keep-out" disabled={busy} onClick={() => void keepOut(w.id)}>
                  {t('ai.allowedNoticeOff')}
                </button>
              </li>
            ))}
          </ul>
          <button type="button" className="cv-btn cv-btn-small" data-action="mcp-allowed-notice-done" disabled={busy} onClick={() => void settle(() => ipc.mcpAllowedNoticeDismiss())}>
            {t('ai.allowedNoticeDone')}
          </button>
        </div>
      )}
      {/* What an assistant connected through the bridge may do beyond
          reading: only the bridge is held by these two, so they are here
          with its switch. Ask AI in the window needs neither. */}
      {ai.settings && (
        <>
          <label className="cv-check" title={t('aiSettings.discoveryToolsHint')}>
            <input type="checkbox" data-field="ai-discovery-tools" {...ai.tick('assistants', 'aiDiscoveryTools', !!ai.settings.discoveryTools)} />
            {t('aiSettings.discoveryTools')}
          </label>
          <label className="cv-check" title={t('aiSettings.diagramToolsHint')}>
            <input type="checkbox" data-field="ai-diagram-tools" {...ai.tick('assistants', 'aiDiagramTools', !!ai.settings.diagramTools)} />
            {t('aiSettings.diagramTools')}
          </label>
          {ai.part('assistants').problem && <p className="cv-help cv-update-problem" role="alert" data-hint="ai-assistant-tools-problem">{ai.part('assistants').problem}</p>}
        </>
      )}
      <p className="cv-help">{t('ai.data')}</p>
      {status?.enabled && setup && (
        <div className="cv-ai-setup" data-region="ai-setup" data-client={setup.client}>
          <label className="cv-field">
            <span>{t('ai.client')}</span>
            <select className="cv-input" data-field="mcp-client" value={setup.client} onChange={(e) => chooseClient(e.target.value as McpClientId)}>
              {setups.map((x) => (
                <option key={x.client} value={x.client}>{t(`ai.client.${x.client}`)}</option>
              ))}
            </select>
          </label>
          <p className="cv-help" data-hint="mcp-client-hint">{t(`ai.clientHint.${setup.client}`)}</p>
          <pre className="cv-mono" data-field="mcp-setup-text">{setup.text}</pre>
          <button type="button" className="cv-btn cv-btn-small" data-action="copy-mcp-setup" onClick={() => copy(setup.client, setup.text)}>
            {copied === setup.client ? t('ai.copied') : t('ai.copy')}
          </button>
        </div>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/** What Claude asked in the open project, with what Corelens returned. */
function McpActivitySection() {
  const times = useTimes();
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const [problem, setProblem] = useState<string | null>(null);
  const [activity, setActivity] = useState<McpActivity[]>([]);

  const refresh = useCallback(async () => {
    try {
      setActivity(await ipc.mcpActivity(false, 50));
    } catch (e) {
      setProblem(problemText(e));
    }
  }, []);

  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    void refresh();
    let stop: (() => void) | undefined;
    void ipc.onMcpActivity((e) => {
      if (!e.running) void ipc.mcpActivity(false, 50).then(setActivity).catch(() => {});
    }).then((s) => {
      stop = s;
    });
    return () => stop?.();
  }, [refresh]);

  const [written, setWritten] = useState<string | null>(null);
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const exportRecord = async () => {
    setProblem(null);
    setWritten(null);
    try {
      const md = await ipc.mcpChangeRecord();
      setWritten(await saveExport(`${slug(projectName)}-ai-change-record-${fileStamp()}.md`, md, 'text/markdown', exportFolder));
    } catch (e) {
      setProblem(problemText(e));
    }
  };

  const exportAs = async (format: 'jsonl' | 'csv') => {
    setProblem(null);
    setWritten(null);
    try {
      const text = await ipc.mcpActivityExport(format);
      setWritten(await saveExport(`${slug(projectName)}-ai-activity-${fileStamp()}.${format}`, text, format === 'csv' ? 'text/csv' : 'application/x-ndjson', exportFolder));
    } catch (e) {
      setProblem(problemText(e));
    }
  };

  // Clear is asked about first: it deletes the project's whole record of
  // what the AI asked for and ran, and it did so on one click.
  const clear = async () => {
    if (!(await confirmInApp(t('ai.clearAsk', { count: activity.length }), { yes: t('ai.clearYes'), no: t('ai.clearKeep'), danger: true }))) return;
    try {
      await ipc.mcpClearActivity(false);
      setActivity([]);
    } catch (e) {
      setProblem(problemText(e));
    }
  };

  return (
    <div className="cv-ai-part" data-region="ai-mcp-activity">
      <h3>{t('ai.activity')}</h3>
      <p className="cv-help">{t('ai.activityHint')}</p>
      <div className="cv-row">
        <button type="button" className="cv-btn cv-btn-small" data-action="ai-refresh" onClick={() => void refresh()}>{t('ai.refresh')}</button>
        <button type="button" className="cv-btn cv-btn-small" data-action="ai-export" disabled={activity.length === 0} onClick={() => void exportRecord()}>{t('ai.export')}</button>
        <button type="button" className="cv-btn cv-btn-small" data-action="ai-export-jsonl" disabled={activity.length === 0} onClick={() => void exportAs('jsonl')}>{t('ai.exportJsonl')}</button>
        <button type="button" className="cv-btn cv-btn-small" data-action="ai-export-csv" disabled={activity.length === 0} onClick={() => void exportAs('csv')}>{t('ai.exportCsv')}</button>
        <button type="button" className="cv-btn cv-btn-small cv-btn-danger" data-action="ai-clear" disabled={activity.length === 0} onClick={() => void clear()}>{t('ai.clear')}</button>
      </div>
      <SavedTo path={written} />
      {activity.length === 0 ? (
        <p className="cv-help" data-hint="ai-no-activity">{t('ai.noActivity')}</p>
      ) : (
        <ul className="cv-ai-activity" data-region="ai-activity">
          {activity.map((a) => (
            <li key={a.id} data-outcome={a.outcome} data-tool={a.tool}>
              <details>
                <summary>
                  <span className="cv-mono">{times.when(a.atMs)}</span>{' '}
                  <strong>{a.tool}</strong>
                  {a.device && <> {t('ai.on', { device: a.device })}</>}
                  {a.command && <> · <code>{a.command}</code></>} · {t(activityOutcomeKey(a.outcome))}
                  {activityInvestigation(a) && <> · <span className="cv-mono" data-field="ai-investigation">{t('ai.investigation', { id: activityInvestigation(a) ?? '' })}</span></>}
                </summary>
                <pre className="cv-mono cv-ai-result">{a.result}</pre>
              </details>
            </li>
          ))}
        </ul>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/** The open project's chat, cleared on request. */
function ProjectChatClear() {
  const [cleared, setCleared] = useState<number | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const clear = async () => {
    setProblem(null);
    if (!(await confirmInApp(t('aiSettings.clearChatAsk'), { yes: t('aiSettings.clearChatYes'), no: t('ask.keep'), danger: true }))) return;
    try {
      setCleared(await ipc.aiChatClear(false));
    } catch (e) {
      setProblem(problemText(e));
    }
  };
  return (
    <div className="cv-ai-part" data-region="ai-project-chat">
      <h3>{t('aiSettings.projectChatTitle')}</h3>
      <div className="cv-row">
        <button type="button" className="cv-btn cv-btn-small" data-action="ai-chat-clear" onClick={() => void clear()}>{t('aiSettings.clearChat')}</button>
        {cleared !== null && <span className="cv-help" role="status">{t('aiSettings.cleared', { count: cleared })}</span>}
      </div>
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/**
 * The status strip's sign that Claude is using Corelens right now: the
 * tool and the device, for as long as the call runs. Nothing when idle.
 */
export function AiActivity() {
  const [calls, setCalls] = useState<{ key: number; tool: string; device: string }[]>([]);
  useEffect(() => {
    let stop: (() => void) | undefined;
    let next = 0;
    void ipc.onMcpActivity((e) => {
      setCalls((now) => {
        if (e.running) return [...now, { key: next++, tool: e.tool, device: e.device }];
        const i = now.findIndex((c) => c.tool === e.tool);
        return i < 0 ? now : [...now.slice(0, i), ...now.slice(i + 1)];
      });
    }).then((s) => {
      stop = s;
    });
    return () => stop?.();
  }, []);
  const c = calls.at(-1);
  if (!c) return null;
  return (
    <span className="cv-ai-busy" role="status" aria-live="polite" data-region="ai-busy">
      {c.device ? t('ai.busyOn', { tool: c.tool, device: c.device }) : t('ai.busy', { tool: c.tool })}
    </span>
  );
}
