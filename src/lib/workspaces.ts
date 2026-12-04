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
