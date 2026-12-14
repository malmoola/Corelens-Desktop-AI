/**
 * Customer workspaces on the project screen: choosing one for a new
 * project, making one, moving a project between two, and deleting one
 * with its projects.
 */
import { useEffect, useState } from 'react';

import { useStore } from '../state/store';
import { ipc, isDesktop, type ImportTarget } from '../lib/ipc';
import { saveExport, slug } from '../lib/exports';
import { moveNotes, type MoveNote } from '../lib/startScreen';
import { UNASSIGNED, importNotes, sameNamed, type ImportNote, type Workspace, type WorkspaceSettings, type WorkspaceStamp, type WorkspaceTree } from '../lib/workspaces';
import type { ProjectMeta } from '../types/domain';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { t } from '../i18n';

const said = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The name a workspace is shown by; Unassigned in the page's own words. */
export function workspaceLabel(w: Workspace): string {
  return w.unassigned ? t('workspaces.unassigned') : w.name;
}

/** The value of the picker's "New workspace…" entry. */
export const NEW_WORKSPACE = '\u0000new';

/** Which workspace a new project goes in: one that exists, or one to make. */
export interface WorkspaceChoice {
  id: string;
  newName: string;
  localOnly: boolean;
}

export const choiceOf = (id: string | null | undefined): WorkspaceChoice => ({ id: id ?? UNASSIGNED, newName: '', localOnly: false });

/** A choice that can be acted on: a workspace, or a new one with a name. */
export const choiceReady = (c: WorkspaceChoice) => c.id !== NEW_WORKSPACE || c.newName.trim() !== '';

/**
 * The workspace a choice names, made first when it is a new one. A new
 * workspace is local only only when that was ticked; the bridge starts
 * not allowed for it, which the backend sees to.
 */
export async function workspaceFor(choice: WorkspaceChoice): Promise<string> {
  if (choice.id !== NEW_WORKSPACE) return choice.id;
  const w = await makeWorkspace(choice.newName, choice.localOnly);
  return w.id;
}

/**
 * A workspace that was made but could not be marked local only: the error
 * names it, so that trying again marks that one rather than making a
 * second of the same name.
 */
export class MadeNotLocalOnly extends Error {
  constructor(readonly workspace: Workspace, why: string) {
    super(`${workspace.name} was made, but not marked local only: ${why}`);
  }
}

async function makeWorkspace(name: string, localOnly: boolean): Promise<Workspace> {
  const w = await ipc.createWorkspace(name);
  if (localOnly) await markLocalOnly(w);
  return w;
}

/** Marks a workspace just made local only, or says it is not. */
export async function markLocalOnly(w: Workspace): Promise<void> {
  try {
    await ipc.setWorkspaceSetting(w.id, 'aiLocalOnly', '1');
  } catch (e) {
    // Made, but not as asked: said, so nothing goes into it thinking
    // it is local only.
    await useStore.getState().refreshProjects();
    throw new MadeNotLocalOnly(w, said(e));
  }
}

/** A new workspace's name and its local-only tick. */
function NewWorkspaceFields({ value, onChange, autoFocus }: { value: WorkspaceChoice; onChange: (c: WorkspaceChoice) => void; autoFocus?: boolean }) {
  return (
    <div className="cv-ws-new" data-region="workspace-new-fields">
      <label className="cv-field">
        <span className="cv-field-label">{t('workspaces.name')}</span>
        <input className="cv-input" data-field="workspace-name" maxLength={80} autoFocus={autoFocus} value={value.newName}
          onChange={(e) => onChange({ ...value, newName: e.target.value })} />
      </label>
      <label className="cv-check">
        <input type="checkbox" data-field="workspace-local-only" checked={value.localOnly} onChange={(e) => onChange({ ...value, localOnly: e.target.checked })} />
        {t('workspaces.localOnlyTick')}
      </label>
      <p className="cv-help">{t('workspaces.newNote')}</p>
    </div>
  );
}

/**
 * Which workspace a new project goes in. The browser build has only
 * Unassigned and cannot make another, so it shows nothing.
 */
export function WorkspacePicker({ tree, value, onChange }: { tree: WorkspaceTree; value: WorkspaceChoice; onChange: (c: WorkspaceChoice) => void }) {
  if (!isDesktop) return null;
  return (
    <div className="cv-ws-pick" data-region="workspace-pick">
      <label className="cv-field">
        <span className="cv-field-label">{t('workspaces.choose')}</span>
        <select className="cv-input" data-field="workspace" value={value.id} onChange={(e) => onChange({ ...value, id: e.target.value })}>
          {tree.workspaces.map((w) => <option key={w.id} value={w.id}>{workspaceLabel(w)}</option>)}
          <option value={NEW_WORKSPACE}>{t('workspaces.newOption')}</option>
        </select>
      </label>
      {value.id === NEW_WORKSPACE && <NewWorkspaceFields value={value} onChange={onChange} autoFocus />}
    </div>
  );
}

/** Making a workspace from the rail. */
export function NewWorkspaceDialog({ onClose, onMade }: { onClose: () => void; onMade: (w: Workspace) => void }) {
  const [value, setValue] = useState<WorkspaceChoice>({ id: NEW_WORKSPACE, newName: '', localOnly: false });
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const make = async () => {
    if (!choiceReady(value) || busy) return;
    setBusy(true);
    setProblem(null);
    try {
      const w = await makeWorkspace(value.newName, value.localOnly);
      await useStore.getState().refreshProjects();
      onMade(w);
    } catch (e) {
      setProblem(said(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-label={t('workspaces.new')} data-region="workspace-create"
        onKeyDown={(e) => {
          if (e.key === 'Enter' && (e.target as HTMLElement).tagName === 'INPUT' && (e.target as HTMLInputElement).type !== 'checkbox') void make();
          if (e.key === 'Escape') onClose();
        }}>
        <h2>{t('workspaces.new')}</h2>
        <NewWorkspaceFields value={value} onChange={setValue} autoFocus />
        {problem && <p className="cv-error" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" onClick={onClose}>{t('workspaces.cancel')}</button>
          <button type="button" className="cv-btn cv-btn-start" data-action="workspace-create" disabled={!choiceReady(value) || busy} onClick={() => void make()}>
            {t('workspaces.create')}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * Moving a project to another workspace, asked first: what it leaves
 * behind and what the workspace it joins allows are said before it moves.
 */
export function MoveToWorkspaceDialog({ project, from, to, onClose }: { project: ProjectMeta; from: Workspace; to: Workspace; onClose: () => void }) {
  const [notes, setNotes] = useState<MoveNote[] | null>(null);
  const [unread, setUnread] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    void (async () => {
      const read = (id: string) => ipc.getWorkspaceSettings(id).then((s): [WorkspaceSettings | null, string] => [s, ''], (e: unknown): [null, string] => [null, said(e)]);
      const count = (w: Workspace) => (w.unassigned ? Promise.resolve(0) : ipc.workspaceLoginCount(w.id).catch(() => null));
      const [[fromSettings], [toSettings, why], ai, fromLogins, toLogins] = await Promise.all([read(from.id), read(to.id), ipc.aiSettings().catch(() => null), count(from), count(to)]);
      if (!live) return;
      setUnread(why);
      setNotes(moveNotes({ from, to, fromSettings, toSettings, fromLogins, toLogins, appLocalOnly: Boolean(ai?.localOnlyApp) }));
    })();
    return () => {
      live = false;
    };
  }, [from, to]);
  const names = { from: workspaceLabel(from), to: workspaceLabel(to), problem: unread };
  const move = async () => {
    setBusy(true);
    setProblem(null);
    try {
      await ipc.moveProjectToWorkspace(project.id, to.id);
      await useStore.getState().refreshProjects();
      onClose();
    } catch (e) {
      setProblem(said(e));
      setBusy(false);
    }
  };
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-label={t('workspaces.moveDialog')} data-region="workspace-move"
        onKeyDown={(e) => e.key === 'Escape' && onClose()}>
        <h2>{t('workspaces.moveTitle', { name: project.name, to: names.to })}</h2>
        <p>{t('workspaces.moveBody', { from: names.from })}</p>
        {notes === null ? (
          <p className="cv-help" role="status">{t('workspaces.moveReading', { to: names.to })}</p>
        ) : (
          notes.length > 0 && (
            <ul className="cv-ws-notes">
              {notes.map((n) => (
                <li key={n} data-note={n} className={n === 'notLocalOnly' || n === 'bridgeAllowed' || n === 'leavesLocalOnly' ? 'is-warn' : undefined}>
                  {t(`workspaces.note.${n}`, names)}
                </li>
              ))}
            </ul>
          )
        )}
        {problem && <p className="cv-error" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" autoFocus onClick={onClose}>{t('workspaces.moveKeep')}</button>
          <button type="button" className="cv-btn cv-btn-start" data-action="workspace-move-confirm" disabled={notes === null || busy} onClick={() => void move()}>
            {t('workspaces.moveConfirm', { to: names.to })}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * Deleting a workspace with every project in it. Each project's chain of
 * the ledger stays with its content erased, so the workspace's ledger can
 * be saved first, as one file; what the deletion does not reach is said,
 * and the name is typed.
 */
export function DeleteWorkspaceDialog({ workspace, projects, onClose, onDeleted }: {
  workspace: Workspace;
  projects: ProjectMeta[];
  onClose: () => void;
  onDeleted: (count: number) => void;
}) {
  const [saved, setSaved] = useState(false);
  const [typed, setTyped] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const exportLedger = async () => {
    setProblem(null);
    try {
      const text = await ipc.auditExportWorkspace(workspace.id);
      if (await saveExport(`${slug(workspace.name)}-workspace-ledger.jsonl`, text, 'application/x-ndjson')) setSaved(true);
    } catch (e) {
      setProblem(said(e));
    }
  };
  // Typed only where projects go with it.
  const confirmed = projects.length === 0 || typed.trim().toLowerCase() === workspace.name.trim().toLowerCase();
  const remove = async () => {
    setBusy(true);
    setProblem(null);
    try {
      const count = await useStore.getState().deleteWorkspace(workspace.id);
      onDeleted(count);
    } catch (e) {
      setProblem(said(e));
      setBusy(false);
    }
  };
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-label={t('workspaces.deleteDialog')} data-region="workspace-delete"
        onKeyDown={(e) => e.key === 'Escape' && onClose()}>
        <h2>{t('workspaces.deleteTitle', { name: workspace.name })}</h2>
        <p>{projects.length > 0 ? t('workspaces.deleteBody', { projects: t('workspaces.projectCount', { count: projects.length }) }) : t('workspaces.deleteEmpty')}</p>
        {projects.length > 0 && isDesktop && (
          <>
            <p className="cv-help" data-hint="workspace-delete-ledger">{t('workspaces.deleteLedger')}</p>
            <div className="cv-row cv-ws-ledgers" data-region="workspace-delete-ledger">
              {saved ? (
                <span className="cv-help" role="status">{t('workspaces.ledgerSaved')}</span>
              ) : (
                <button type="button" className="cv-btn cv-btn-small" data-action="workspace-delete-export-ledger" onClick={() => void exportLedger()}>
                  {t('workspaces.saveLedger')}
                </button>
              )}
            </div>
            <p className="cv-help" data-hint="workspace-delete-ledger-holds">{t('workspaces.ledgerHolds')}</p>
          </>
        )}
        <div className="cv-help" data-hint="workspace-delete-not-reached">
          {t('workspaces.notReached')}
          <ul>
            <li>{t('workspaces.notReached.shared')}</li>
            <li>{t('workspaces.notReached.folders')}</li>
            <li>{t('workspaces.notReached.exports')}</li>
          </ul>
        </div>
        {projects.length > 0 && (
          <label className="cv-field">
            <span className="cv-field-label">{t('workspaces.typeName')}</span>
            <input className="cv-input" data-field="workspace-delete-name" autoComplete="off" value={typed} onChange={(e) => setTyped(e.target.value)} />
          </label>
        )}
        {problem && <p className="cv-error" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" autoFocus onClick={onClose}>{t('workspaces.keep')}</button>
          <button type="button" className="cv-btn is-danger" data-action="workspace-delete-confirm" disabled={!confirmed || busy} onClick={() => void remove()}>
            {t('workspaces.deleteConfirm')}
          </button>
        </div>
      </div>
    </div>
  );
}

/** Where the import question starts: the workspace of the same name, else
 *  a new one of that name, else Unassigned. */
export function proposedChoice(tree: WorkspaceTree, stamp: WorkspaceStamp | null): { id: string; newName: string } {
  const same = sameNamed(tree, stamp?.name ?? null);
  if (same) return { id: same.id, newName: '' };
  if (stamp?.name) return { id: NEW_WORKSPACE, newName: stamp.name };
  return { id: UNASSIGNED, newName: '' };
}

/**
 * Asked before a project from a file or from the shared folder joins a
 * workspace: nothing joins one silently. The workspace of the name the
 * export carries is proposed; any other, or a new one, can be chosen.
 * What joining does is said first: a workspace is made local only, or
 * closed to assistants, where the project came from one that was, and
 * what the chosen workspace then allows is said as a move says it.
 */
export function ImportWorkspaceDialog({ projectName, title, stamp, onCancel, bring }: {
  projectName: string;
  /** The question, where it is about several projects rather than one. */
  title?: string;
  stamp: WorkspaceStamp | null;
  onCancel: () => void;
  /** Brings the project in to the workspace chosen; a failure is shown here. */
  bring: (target: ImportTarget) => Promise<void>;
}) {
  const tree = useStore((s) => s.workspaceTree);
  const [choice, setChoice] = useState(() => proposedChoice(tree, stamp));
  const [notes, setNotes] = useState<ImportNote[] | null>(null);
  const [unread, setUnread] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const making = choice.id === NEW_WORKSPACE;
  const chosen = making ? null : (tree.workspaces.find((w) => w.id === choice.id) ?? null);
  const to = making ? choice.newName.trim() : chosen ? workspaceLabel(chosen) : '';
  useEffect(() => {
    let live = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    setNotes(null);
    void (async () => {
      const read: [WorkspaceSettings | null, string] = making
        ? [{}, '']
        : await ipc.getWorkspaceSettings(choice.id).then((s): [WorkspaceSettings, string] => [s, ''], (e: unknown): [null, string] => [null, said(e)]);
      const ai = await ipc.aiSettings().catch(() => null);
      if (!live) return;
      setUnread(read[1]);
      setNotes(importNotes(stamp, read[0], Boolean(ai?.localOnlyApp)));
    })();
    return () => {
      live = false;
    };
  }, [choice.id, making, stamp]);
  const ready = notes !== null && !busy && (!making || choice.newName.trim() !== '') && (making || chosen !== null);
  const confirm = async () => {
    if (!ready) return;
    setBusy(true);
    setProblem(null);
    try {
      await bring(making ? { newName: choice.newName.trim() } : { workspaceId: choice.id });
    } catch (e) {
      setProblem(said(e));
      setBusy(false);
    }
  };
  const proposed = sameNamed(tree, stamp?.name ?? null);
  const warn = (n: ImportNote) => n === 'madeLocalOnly' || n === 'keptAssistantsOut' || n === 'notLocalOnly' || n === 'assistantsIn';
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal" role="dialog" aria-modal="true" aria-label={t('workspaces.import.dialog')} data-region="import-workspace"
        onKeyDown={(e) => e.key === 'Escape' && !busy && onCancel()}>
        <h2>{title ?? t('workspaces.import.title', { name: projectName })}</h2>
        {stamp && (
          <p data-region="import-workspace-from">
            {stamp.name ? t('workspaces.import.from', { from: stamp.name }) : t('workspaces.import.fromUnassigned')}{' '}
            {stamp.localOnly
              ? t('workspaces.import.fromLocalOnly')
              : stamp.assistants
                ? t('workspaces.import.fromAssistants')
                : t('workspaces.import.fromAssistantsOut')}
          </p>
        )}
        {proposed && <p className="cv-help" data-hint="import-proposed">{t('workspaces.import.proposed')}</p>}
        {!proposed && stamp?.name && <p className="cv-help" data-hint="import-new-proposed">{t('workspaces.import.newProposed')}</p>}
        <label className="cv-field">
          <span className="cv-field-label">{t('workspaces.choose')}</span>
          <select className="cv-input" data-field="import-workspace" value={choice.id} disabled={busy}
            onChange={(e) => setChoice({ id: e.target.value, newName: e.target.value === NEW_WORKSPACE ? (choice.newName || (proposed ? '' : stamp?.name ?? '')) : '' })}>
            {tree.workspaces.map((w) => <option key={w.id} value={w.id}>{workspaceLabel(w)}</option>)}
            <option value={NEW_WORKSPACE}>{t('workspaces.newOption')}</option>
          </select>
        </label>
        {making && (
          <label className="cv-field">
            <span className="cv-field-label">{t('workspaces.import.newName')}</span>
            <input className="cv-input" data-field="import-workspace-name" maxLength={80} value={choice.newName} disabled={busy}
              onChange={(e) => setChoice({ ...choice, newName: e.target.value })} />
          </label>
        )}
        {notes === null ? (
          <p className="cv-help" role="status">{t('workspaces.import.reading', { to })}</p>
        ) : (
          notes.length > 0 && (
            <ul className="cv-ws-notes" data-region="import-workspace-notes">
              {notes.map((n) => (
                <li key={n} data-note={n} className={warn(n) ? 'is-warn' : undefined}>
                  {t(`workspaces.import.note.${n}`, { to, problem: unread })}
                </li>
              ))}
            </ul>
          )
        )}
        {problem && <p className="cv-error" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" autoFocus disabled={busy} onClick={onCancel}>{t('workspaces.import.cancel')}</button>
          <button type="button" className="cv-btn cv-btn-start" data-action="import-workspace-confirm" disabled={!ready} onClick={() => void confirm()}>
            {making ? t('workspaces.import.confirmNew', { to }) : t('workspaces.import.confirm', { to })}
          </button>
        </div>
      </div>
    </div>
  );
}
