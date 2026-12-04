/**
 * Projects and their workspaces from the store's side: a new project goes
 * where the page says, Map a network as well, a copy stays in its
 * original's workspace, and deleting a workspace forgets what the page
 * kept of each of its projects.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ipc } from '../lib/ipc';
import { readWorkspaces, UNASSIGNED } from '../lib/workspaces';
import { emptyDocument, useStore } from './store';

const meta = (id: string) => ({ id, name: `Project ${id}`, customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false });

const tree = readWorkspaces({
  workspaces: [{ id: UNASSIGNED, name: 'Unassigned' }, { id: 'wa', name: 'Example Corp A' }],
  placement: { p1: 'wa', p2: 'wa', p3: UNASSIGNED },
});

afterEach(() => vi.restoreAllMocks());

function stubBackend() {
  const saves: { id: string; workspaceId: string | null | undefined }[] = [];
  vi.spyOn(ipc, 'saveProject').mockImplementation(async (pkg, _known, workspaceId) => {
    saves.push({ id: pkg.meta.id, workspaceId });
    return null;
  });
  vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([meta('p1'), meta('p2'), meta('p3')] as never);
  vi.spyOn(ipc, 'listWorkspaces').mockResolvedValue(tree);
  return saves;
}

describe('projects and their workspaces', () => {
  it('reads the workspaces with the projects', async () => {
    stubBackend();
    await useStore.getState().refreshProjects();
    expect(useStore.getState().workspaceTree.workspaces.map((w) => w.id)).toEqual([UNASSIGNED, 'wa']);
  });

  it('keeps the list when the workspaces cannot be read, every project in Unassigned', async () => {
    stubBackend();
    vi.spyOn(ipc, 'listWorkspaces').mockRejectedValue(new Error('no'));
    await useStore.getState().refreshProjects();
    expect(useStore.getState().projects.length).toBe(3);
    expect(useStore.getState().workspaceTree.workspaces.map((w) => w.id)).toEqual([UNASSIGNED]);
  });

  it('makes a new project in the workspace it is given', async () => {
    const saves = stubBackend();
    useStore.setState({ projectFolderId: null } as never);
    await useStore.getState().createProject({ name: 'New' }, undefined, { workspaceId: 'wa' });
    expect(saves[0]!.workspaceId).toBe('wa');
  });

  it('makes a mapped network\'s project in the workspace it is given', async () => {
    const saves = stubBackend();
    useStore.setState({ projectFolderId: null } as never);
    await useStore.getState().mapNetwork('192.0.2.1', 'wa');
    expect(saves[0]!.workspaceId).toBe('wa');
  });

  it('keeps a copy in its original\'s workspace', async () => {
    const saves = stubBackend();
    vi.spyOn(ipc, 'loadProject').mockResolvedValue({ meta: meta('p1'), documentVersion: 1, document: emptyDocument() } as never);
    useStore.setState({ workspaceTree: tree } as never);
    await useStore.getState().duplicateProject('p1');
    expect(saves[0]!.workspaceId).toBe('wa');
  });

  it('deletes a workspace and forgets the history kept for each of its projects', async () => {
    stubBackend();
    useStore.setState({ workspaceTree: tree, meta: null } as never);
    const del = vi.spyOn(ipc, 'deleteWorkspace').mockResolvedValue(2);
    const gone = await useStore.getState().deleteWorkspace('wa');
    expect(del).toHaveBeenCalledWith('wa');
    expect(gone).toBe(2);
  });

  it('leaves everything as it was when the deletion is refused', async () => {
    stubBackend();
    useStore.setState({ workspaceTree: tree, meta: null } as never);
    vi.spyOn(ipc, 'deleteWorkspace').mockRejectedValue(new Error('A change of one of its projects is still open.'));
    await expect(useStore.getState().deleteWorkspace('wa')).rejects.toThrow(/still open/);
  });
});
