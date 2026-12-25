/**
 * Customer workspaces, as the page reads them.
 *
 * A workspace owns projects: every project is in exactly one. The list is
 * kept by Rust in the local database, never in a project's document, and
 * arrives as the workspaces plus which workspace each project is in.
 * "Unassigned" always exists, is first, and is no customer's.
 */

/** The id of the workspace that is no customer's. */
export const UNASSIGNED = 'unassigned';

export interface Workspace {
  id: string;
  name: string;
  createdMs: number;
  /** Unassigned: neither renamed nor deleted. */
  unassigned: boolean;
}

export interface WorkspaceTree {
  workspaces: Workspace[];
  /** Project id → workspace id. */
  placement: Record<string, string>;
}

export const EMPTY_WORKSPACES: WorkspaceTree = {
  workspaces: [{ id: UNASSIGNED, name: 'Unassigned', createdMs: 0, unassigned: true }],
  placement: {},
};

/** The workspace a project is in; Unassigned when it names one that is gone. */
export function workspaceOf(tree: WorkspaceTree, projectId: string): string {
  const id = tree.placement[projectId];
  return id && tree.workspaces.some((w) => w.id === id) ? id : UNASSIGNED;
}

/** What the backend sent, kept only where it has the shape it should. */
export function readWorkspaces(raw: unknown): WorkspaceTree {
  const r = (raw ?? {}) as { workspaces?: unknown; placement?: unknown };
  const workspaces = Array.isArray(r.workspaces)
    ? r.workspaces
        .filter((w): w is { id: string; name: string; createdMs?: unknown; unassigned?: unknown } => typeof w?.id === 'string' && typeof w?.name === 'string')
        .map((w) => ({ id: w.id, name: w.name, createdMs: typeof w.createdMs === 'number' ? w.createdMs : 0, unassigned: w.id === UNASSIGNED }))
    : [];
  const placement: Record<string, string> = {};
  if (r.placement && typeof r.placement === 'object' && !Array.isArray(r.placement)) {
    for (const [project, workspace] of Object.entries(r.placement as Record<string, unknown>)) {
      if (typeof workspace === 'string') placement[project] = workspace;
    }
  }
  if (!workspaces.some((w) => w.unassigned)) workspaces.unshift(EMPTY_WORKSPACES.workspaces[0]!);
  return { workspaces, placement };
}

/**
 * One workspace's own settings, apart from this computer's and each
 * project's. A switch is on as "1" and absent when off; the folder is
 * absent when none is chosen. Kept by Rust and never merged into the
 * application's settings: the computer's local-only switch and the
 * workspace's are separate values.
 */
export interface WorkspaceSettings {
  /** Local only for this workspace's projects. */
  aiLocalOnly?: string;
  /** Whether a connected assistant may use this workspace's projects. */
  mcpAllowed?: string;
  /** The workspace's own documents folder. */
  aiLibraryFolder?: string;
}

/** Every key the workspace tier stores. */
export const WORKSPACE_KEYS = ['aiLocalOnly', 'mcpAllowed', 'aiLibraryFolder'] as const;
export type WorkspaceKey = (typeof WORKSPACE_KEYS)[number];

/** What the backend sent, keeping only the keys this tier has, as text. */
export function readWorkspaceSettings(raw: unknown): WorkspaceSettings {
  const out: WorkspaceSettings = {};
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  for (const key of WORKSPACE_KEYS) {
    const value = (raw as Record<string, unknown>)[key];
    if (typeof value === 'string' && value !== '') out[key] = value;
  }
  return out;
}

/**
 * What a workspace's two privacy switches come to, with this computer's
 * local-only switch: local only is on where either is; assistants are let
 * in only where the workspace allows it and local only is off.
 */
export interface WorkspacePrivacy {
  /** Local only holds for the workspace's projects. */
  localOnly: boolean;
  /** Which switch holds it: this computer's, the workspace's, or neither. */
  localOnlyBy: 'app' | 'workspace' | 'none';
  /** An assistant can use the workspace's projects. */
  assistantsIn: boolean;
}

/** What the top bar's sign says of the open project's workspace. */
export interface WorkspaceSign {
  state: 'localOnly' | 'assistantsAllowed' | 'assistantsOut';
  /** Which switch holds local only, when it is what is shown. */
  by: WorkspacePrivacy['localOnlyBy'];
}

export function workspaceSign(p: WorkspacePrivacy): WorkspaceSign {
  if (p.localOnly) return { state: 'localOnly', by: p.localOnlyBy };
  return { state: p.assistantsIn ? 'assistantsAllowed' : 'assistantsOut', by: 'none' };
}

const privacyListeners = new Set<() => void>();

/** Tells whoever shows a workspace's privacy that a switch moved or a
 *  project went to another workspace, so it reads them again. */
export function privacyChanged(): void {
  for (const f of [...privacyListeners]) f();
}

export function onPrivacyChanged(listener: () => void): () => void {
  privacyListeners.add(listener);
  return () => {
    privacyListeners.delete(listener);
  };
}

export function workspacePrivacy(appLocalOnly: boolean, settings: WorkspaceSettings): WorkspacePrivacy {
  const own = settings.aiLocalOnly === '1';
  const localOnly = appLocalOnly || own;
  return {
    localOnly,
    localOnlyBy: appLocalOnly ? 'app' : own ? 'workspace' : 'none',
    assistantsIn: !localOnly && settings.mcpAllowed === '1',
  };
}

/**
 * What an export says of the workspace it came from: its name (none for
 * Unassigned) and whether local only held and assistants could use the
 * project there. Nothing else of the workspace travels.
 */
export interface WorkspaceStamp {
  name: string | null;
  localOnly: boolean;
  assistants: boolean;
}

/**
 * A stamp as a file carries it, read as Rust reads it: none where the
 * file has none (an export from before workspaces), and never towards
 * less — a switch present but not `false` counts as local only on and
 * assistants out.
 */
export function readStamp(raw: unknown): WorkspaceStamp | null {
  if (raw === undefined || raw === null) return null;
  if (typeof raw !== 'object' || Array.isArray(raw)) return { name: null, localOnly: true, assistants: false };
  const r = raw as { name?: unknown; localOnly?: unknown; assistants?: unknown };
  const name = typeof r.name === 'string' ? r.name.trim() : '';
  // eslint-disable-next-line no-control-regex
  const nameOk = name !== '' && [...name].length <= 80 && !/[\u0000-\u001f\u007f-\u009f]/.test(name);
  const localOnly = r.localOnly !== false;
  return { name: nameOk ? name : null, localOnly, assistants: !localOnly && r.assistants === true };
}

/**
 * Where several projects brought in together come from, for the one
 * question asked about them all. Where their files all say the same, that:
 * one stamp, or none for files from before workspaces. Where they differ,
 * `mixed`, with the name of the first file that names a workspace and the
 * strictest of what any of them says: each project is held to its own
 * stamp as it joins, so the workspace chosen ends up as strict as the
 * strictest. `unstamped` counts the files that say nothing.
 */
export function importOrigin(stamps: readonly (WorkspaceStamp | null)[]): { stamp: WorkspaceStamp | null; mixed: boolean; unstamped: number } {
  const stamped = stamps.filter((s): s is WorkspaceStamp => s !== null);
  const unstamped = stamps.length - stamped.length;
  const first = stamped[0];
  if (!first) return { stamp: null, mixed: false, unstamped };
  const same = unstamped === 0 && stamped.every((s) => s.name === first.name && s.localOnly === first.localOnly && s.assistants === first.assistants);
  if (same) return { stamp: first, mixed: false, unstamped };
  const named = stamped.find((s) => s.name !== null) ?? first;
  return {
    stamp: { name: named.name, localOnly: stamped.some((s) => s.localOnly), assistants: stamped.every((s) => s.assistants) },
    mixed: true,
    unstamped,
  };
}

/** The workspace of the same name, ignoring case and surrounding space: the one an import proposes. */
export function sameNamed(tree: WorkspaceTree, name: string | null): Workspace | null {
  if (!name) return null;
  const key = name.trim().toLowerCase();
  return tree.workspaces.find((w) => !w.unassigned && w.name.trim().toLowerCase() === key) ?? null;
}

/** What bringing a project into a workspace does, and what that workspace then allows. */
export type ImportNote = 'noStamp' | 'madeLocalOnly' | 'keptAssistantsOut' | 'notLocalOnly' | 'appLocalOnly' | 'assistantsIn' | 'settingsUnknown';

/**
 * The notes the import question shows for one choice. `target` is the
 * chosen workspace's settings, `{}` for one about to be made and null
 * when they could not be read. Joining never relaxes what the project
 * came from: the backend makes the workspace local only, and keeps
 * assistants out of it, where the stamp says so; these say it first.
 */
export function importNotes(stamp: WorkspaceStamp | null, target: WorkspaceSettings | null, appLocalOnly: boolean): ImportNote[] {
  const notes: ImportNote[] = [];
  if (!stamp) notes.push('noStamp');
  if (!target) {
    notes.push('settingsUnknown');
    return notes;
  }
  const ownLocal = target.aiLocalOnly === '1';
  const allowed = target.mcpAllowed === '1';
  const madeLocal = Boolean(stamp?.localOnly) && !ownLocal;
  const keptOut = stamp !== null && !stamp.assistants && allowed;
  if (madeLocal) notes.push('madeLocalOnly');
  if (keptOut) notes.push('keptAssistantsOut');
  const after = workspacePrivacy(appLocalOnly, {
    aiLocalOnly: ownLocal || madeLocal ? '1' : undefined,
    mcpAllowed: allowed && !keptOut ? '1' : undefined,
  });
  if (!after.localOnly) notes.push('notLocalOnly');
  else if (after.localOnlyBy === 'app' && !madeLocal) notes.push('appLocalOnly');
  if (after.assistantsIn) notes.push('assistantsIn');
  return notes;
}
