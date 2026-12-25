/**
 * After the trial or the licence ends a project can be looked at and not
 * changed, whichever way the change comes.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { answerQuestion } from '../lib/ask';
import { saveExport } from '../lib/exports';
import { ipc } from '../lib/ipc';
import { emptyDocument, useStore, type TopoNode } from './store';

const meta = { id: 'p-view', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
let made = 0;
const device = (x: number, y: number) => ({ id: `n${++made}`, type: 'device', position: { x, y }, data: { label: 'R1', deviceType: 'router' } }) as unknown as TopoNode;
const refused = t('licence.viewOnly.refused');
const s = () => useStore.getState();

beforeEach(() => {
  vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  useStore.setState({ viewOnly: false, meta, doc: emptyDocument(), dirty: false, past: [], future: [], statusMessage: null });
  s().addNode(device(100, 100));
  useStore.setState({ dirty: false, past: [], future: [] });
});

afterEach(() => {
  useStore.setState({ viewOnly: false, meta: null, dirty: false });
  vi.restoreAllMocks();
});

describe('view only', () => {
  it('refuses every kind of edit, and says why', async () => {
    await s().setViewOnly(true);
    const doc = s().doc;
    const id = doc.pages[0]!.nodes[0]!.id;
    for (const [what, edit] of Object.entries({
      add: () => s().addNode(device(0, 0)),
      page: () => s().addPage('Another'),
      move: () => s().onNodesChange([{ type: 'position', id, position: { x: 5, y: 5 } }]),
      remove: () => s().onNodesChange([{ type: 'remove', id }]),
      details: () => s().updateMeta({ name: 'Renamed' }),
      outside: () => useStore.setState((x) => ({ doc: { ...x.doc, probes: [] }, dirty: true })),
      undo: () => s().commit(),
    })) {
      useStore.setState({ statusMessage: null });
      edit();
      expect(s().doc, what).toBe(doc);
      expect(s().dirty, what).toBe(false);
      expect(s().meta?.name, what).toBe('Site A');
      expect(s().past, what).toHaveLength(0);
      if (what !== 'undo') expect(s().statusMessage, what).toBe(refused);
    }
  });

  it('keeps the reason over what the action says it did', async () => {
    await s().setViewOnly(true);
    s().addNode(device(0, 0));
    s().setStatusMessage('Added a router.');
    expect(s().statusMessage).toBe(refused);
    await new Promise((r) => setTimeout(r, 5));
    s().setStatusMessage('Something later.');
    expect(s().statusMessage).toBe('Something later.');
  });

  it('keeps the reason over what rearranging the page says it did', async () => {
    const [a, b] = [device(300, 0), device(300, 300)];
    s().addNode(a);
    s().addNode(b);
    s().addEdge({ id: 'e1', source: a.id, target: b.id, data: { pinnedSides: true, sourceAnchor: { x: 1, y: 0.5 } } } as never);
    useStore.setState({ dirty: false });
    await s().setViewOnly(true);
    const doc = s().doc;
    for (const [what, act] of Object.entries({
      release: () => s().unpinLinks(),
      reroute: () => s().rerouteAll(),
      sides: () => s().routeLinks(),
      layers: () => s().flowLayout(),
      tidy: () => s().tidyLayout(),
    })) {
      useStore.setState({ statusMessage: null });
      await new Promise((r) => setTimeout(r, 5));
      act();
      s().setStatusMessage('3 links released.');
      expect(s().doc, what).toBe(doc);
      // An action that found nothing to do was refused nothing.
      if (what === 'release' || what === 'reroute' || what === 'layers') expect(s().statusMessage, what).toBe(refused);
    }
    await new Promise((r) => setTimeout(r, 5));
    s().setStatusMessage('Something later.');
    expect(s().statusMessage).toBe('Something later.');
  });

  it('still selects', async () => {
    await s().setViewOnly(true);
    const id = s().doc.pages[0]!.nodes[0]!.id;
    s().selectOnly(id, null);
    expect(s().selectedNodeId).toBe(id);
    expect(s().statusMessage).toBeNull();
  });

  it('saves what was drawn before the licence ended, once, and nothing after', async () => {
    s().addPage('Drawn before');
    expect(s().dirty).toBe(true);
    await s().setViewOnly(true);
    expect(ipc.saveProject).toHaveBeenCalledTimes(1);
    expect(s().dirty).toBe(false);
    await s().saveProject();
    expect(ipc.saveProject).toHaveBeenCalledTimes(1);
    expect(s().statusMessage).toBe(refused);
  });

  it('starts no check, makes no project and exports nothing', async () => {
    const start = vi.spyOn(ipc, 'startValidation');
    await s().setViewOnly(true);
    await s().startValidation();
    expect(start).not.toHaveBeenCalled();
    await expect(s().createProject({ name: 'New' })).rejects.toThrow(refused);
    await expect(saveExport('a.csv', 'x', 'text/csv', null)).rejects.toThrow(refused);
    expect(ipc.saveProject).not.toHaveBeenCalled();
  });

  it('leaves work on offer after a crash where it is', async () => {
    useStore.setState({ recovery: { savedAt: 5 } });
    await s().setViewOnly(true);
    s().restoreRecovery();
    expect(s().recovery).toEqual({ savedAt: 5 });
    expect(s().statusMessage).toBe(refused);
    useStore.setState({ recovery: null });
  });

  it('does not close over work it could neither save nor keep aside', async () => {
    vi.spyOn(ipc, 'saveProject').mockRejectedValue(new Error('disk'));
    s().addPage('Drawn before');
    await s().setViewOnly(true);
    // No browser storage here, so nothing can be kept aside: closing it
    // loses the work, which is asked first.
    const closing = s().closeProject();
    await new Promise((r) => setTimeout(r, 5));
    answerQuestion(false);
    await closing;
    expect(s().meta?.id).toBe('p-view');
    expect(s().doc.pages).toHaveLength(2);
  });

  it('is not left unsaved by looking around during the last save', async () => {
    let finish: () => void = () => undefined;
    vi.spyOn(ipc, 'saveProject').mockImplementation(() => new Promise<number | null>((r) => { finish = () => r(null); }));
    s().addPage('Drawn before');
    const locking = s().setViewOnly(true);
    await new Promise((r) => setTimeout(r, 5));
    s().setActivePage(s().doc.pages[0]!.id);
    finish();
    await locking;
    expect(s().dirty).toBe(false);
  });

  it('still changes how the page is looked at, and saves none of it', async () => {
    await s().setViewOnly(true);
    s().setCanvas({ colourBy: 'site' });
    expect(s().doc.pages[0]!.canvas.colourBy).toBe('site');
    expect(s().dirty).toBe(false);
    expect(s().statusMessage).toBeNull();
    s().setCanvas({ colourBy: 'health', nodeStyle: 'card' });
    expect(s().doc.pages[0]!.canvas.nodeStyle).not.toBe('card');
  });

  it('gives everything back when a licence is loaded', async () => {
    await s().setViewOnly(true);
    await s().setViewOnly(false);
    s().addPage('After');
    expect(s().doc.pages).toHaveLength(2);
    expect(s().dirty).toBe(true);
  });
});
