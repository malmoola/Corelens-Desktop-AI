/**
 * Opening a project is reading it.
 *
 * Whatever it takes to draw a stored document (an older shape, a symbol
 * stored at a card's footprint, the selection a window left on it), none of
 * it is a change somebody made: the project opens saved and nothing is
 * written, so a project kept where other people open it is not rewritten by
 * everyone who looks. What is selected in a window, and what its canvas
 * measured, are not written with the document either.
 */
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

import { ipc, type ProjectPackage } from '../lib/ipc';
import { loadHistory } from '../lib/historyStore';
import type { DocumentChange } from '../lib/recoveryChange';
import { useStore, type HistoryEntry, type ProjectDocument, type TopoNode } from './store';

vi.mock('../lib/historyStore', async (original) => ({
  ...(await original<typeof import('../lib/historyStore')>()),
  loadHistory: vi.fn(async () => null),
  saveHistory: vi.fn(async () => undefined),
}));

const meta = { id: 'p-open', name: 'Branch', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 700, archived: false };

/** A device as adding a discovery to the page stored it: the footprint of a
 *  card, on a page drawn as symbols, still selected. */
const discovered = (id: string, x: number, y: number, label = id) => ({
  id, type: 'device', position: { x, y }, width: 176, height: 96, selected: true, dragging: false, measured: { width: 176, height: 96 },
  data: { label, deviceType: 'core-switch', tags: ['discovered'], addresses: [], locked: false, maintenance: false, showDetails: true, placedBy: 'layout' },
});
const link = { id: 'l1', source: 'a', target: 'b', type: 'live', selected: true, data: { label: '' } };
const stored = (nodes: unknown[] = [discovered('a', 732, 80), discovered('b', 432, 300)]): ProjectPackage => ({
  meta,
  documentVersion: 1,
  document: { pages: [{ id: 'p1', name: 'Page 1', nodes, edges: [link], canvas: { gridEnabled: true, snapEnabled: true } }], activePageId: 'p1', probes: [] } as never,
});

function backend(pkg: ProjectPackage) {
  const saved: ProjectPackage[] = [];
  vi.spyOn(ipc, 'loadProject').mockImplementation(async (id) => (id === pkg.meta.id ? JSON.parse(JSON.stringify(pkg)) : null));
  vi.spyOn(ipc, 'saveProject').mockImplementation(async (p) => {
    saved.push(JSON.parse(JSON.stringify(p)));
    return null;
  });
  vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  return { saved };
}

// The tests run without a browser. A project being opened listens for the
// window closing and keeps its crash copy in the browser's storage, so a
// window and a storage are stood in for them here.
const kept = new Map<string, string>();
const stoodIn = {
  window: { addEventListener: () => undefined, removeEventListener: () => undefined },
  localStorage: { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) },
};
const had = Object.fromEntries(Object.keys(stoodIn).map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
beforeAll(() => {
  for (const [k, value] of Object.entries(stoodIn)) Object.defineProperty(globalThis, k, { value, configurable: true });
});
afterAll(() => {
  for (const k of Object.keys(stoodIn)) {
    if (had[k]) Object.defineProperty(globalThis, k, had[k]!);
    else delete (globalThis as Record<string, unknown>)[k];
  }
});

afterEach(async () => {
  useStore.setState({ dirty: false, saveConflict: null });
  await useStore.getState().closeProject();
  vi.mocked(loadHistory).mockReset().mockResolvedValue(null);
  vi.restoreAllMocks();
  kept.clear();
});

const nodes = () => useStore.getState().doc.pages[0]!.nodes;
const viewFields = (o: object) => ['selected', 'dragging', 'resizing', 'measured'].filter((f) => f in o);

describe('a project whose devices a discovery placed, opened and only looked at', () => {
  it('opens saved, with nothing written', async () => {
    const b = backend(stored());
    await useStore.getState().openProject('p-open');
    expect(useStore.getState().dirty, 'opening it marked it changed').toBe(false);
    expect(b.saved, 'opening it wrote it').toEqual([]);
  });

  it('draws each device as its symbol about the middle it was stored around', async () => {
    backend(stored());
    await useStore.getState().openProject('p-open');
    expect(nodes().map((n) => [n.id, n.position.x, n.position.y, n.width, n.height])).toEqual([['a', 782, 90, 76, 76], ['b', 482, 310, 76, 76]]);
  });

  it('opens with nothing selected, whatever was selected when it was saved', async () => {
    backend(stored());
    await useStore.getState().openProject('p-open');
    const page = useStore.getState().doc.pages[0]!;
    expect(page.nodes.filter((n) => n.selected).map((n) => n.id)).toEqual([]);
    expect(page.edges.filter((e) => e.selected).map((e) => e.id)).toEqual([]);
    expect(page.nodes.flatMap(viewFields)).toEqual([]);
    expect(useStore.getState().selectedNodeId).toBeNull();
  });

  it('stays saved when a device is selected, or measured by the canvas', async () => {
    const b = backend(stored());
    await useStore.getState().openProject('p-open');
    const s = useStore.getState();
    s.onNodesChange([{ type: 'select', id: 'a', selected: true }]);
    s.onNodesChange([{ type: 'dimensions', id: 'a', dimensions: { width: 76, height: 76 } }]);
    s.onEdgesChange([{ type: 'select', id: 'l1', selected: true }]);
    expect(useStore.getState().dirty).toBe(false);
    expect(useStore.getState().past, 'looking at it took an undo step').toEqual([]);
    expect(b.saved).toEqual([]);
  });

  it('stays saved when the size of its sheet is kept with the page', async () => {
    // A page stored without its sheet has one worked out from where its
    // devices stand, a moment after it is first drawn.
    const b = backend(stored());
    await useStore.getState().openProject('p-open');
    useStore.getState().keepSheet({ x: 0, y: 0, w: 1584, h: 1056 });
    expect(useStore.getState().doc.pages[0]!.canvas.sheetRect).toEqual({ x: 0, y: 0, w: 1584, h: 1056 });
    expect(useStore.getState().dirty).toBe(false);
    expect(useStore.getState().past).toEqual([]);
    expect(b.saved).toEqual([]);
    // And goes with the next change somebody makes.
    useStore.getState().editNodeData('a', { label: 'CORE-1' });
    await useStore.getState().saveProject();
    expect((b.saved[0]!.document as ProjectDocument).pages[0]!.canvas.sheetRect).toEqual({ x: 0, y: 0, w: 1584, h: 1056 });
  });

  it('goes on from the undo history kept with the save, each step read the way the document was', async () => {
    backend(stored([discovered('a', 732, 80, 'CORE-RENAMED'), discovered('b', 432, 300)]));
    // The step before the last change: the same page, the first device under its earlier name.
    const before = stored().document as ProjectDocument;
    const step: HistoryEntry = { pages: before.pages, activePageId: 'p1', probes: [] };
    vi.mocked(loadHistory).mockResolvedValue({ past: [step], future: [] });
    await useStore.getState().openProject('p-open');
    expect(useStore.getState().past).toHaveLength(1);
    const opened = nodes().map((n) => [n.id, n.position.x, n.position.y, n.width, n.height]);
    useStore.getState().undo();
    // The name goes back; nothing moves and nothing changes size.
    expect((nodes()[0]!.data as { label: string }).label).toBe('a');
    expect(nodes().map((n) => [n.id, n.position.x, n.position.y, n.width, n.height])).toEqual(opened);
    expect(nodes().flatMap(viewFields)).toEqual([]);
  });
});

describe('an older document given another shape as it is read', () => {
  it('opens saved too, and is not written until somebody changes it', async () => {
    // From before pages: its devices and links at the top of the document.
    const flat = { meta, documentVersion: 1, document: { nodes: [discovered('a', 0, 0)], edges: [], probes: [], canvas: {} } as never };
    const b = backend(flat);
    vi.mocked(loadHistory).mockResolvedValue({ past: [{ pages: [], activePageId: 'x', probes: [] }], future: [] });
    await useStore.getState().openProject('p-open');
    expect(useStore.getState().doc.pages).toHaveLength(1);
    expect(useStore.getState().dirty).toBe(false);
    expect(b.saved).toEqual([]);
    // It is not the document any kept history was taken from.
    expect(useStore.getState().past).toEqual([]);
    // The first change is what writes it, in the shape it was read into.
    useStore.getState().updateNodeData('a', { label: 'EDGE-1' });
    expect(useStore.getState().dirty).toBe(true);
    await useStore.getState().saveProject();
    expect((b.saved[0]!.document as ProjectDocument).pages[0]!.nodes[0]).toMatchObject({ width: 76, height: 76, data: { label: 'EDGE-1' } });
  });
});

describe('what is written when a project is saved', () => {
  const open = async () => {
    const b = backend(stored([{ ...discovered('a', 0, 0), width: 76, height: 76, selected: undefined, measured: undefined, dragging: undefined }, { ...discovered('b', 300, 0), width: 76, height: 76, selected: undefined, measured: undefined, dragging: undefined }]));
    await useStore.getState().openProject('p-open');
    const s = useStore.getState();
    // Selected, measured and part-way through a resize in this window.
    s.onNodesChange([{ type: 'select', id: 'a', selected: true }, { type: 'select', id: 'b', selected: true }]);
    s.onNodesChange([{ type: 'dimensions', id: 'a', dimensions: { width: 76, height: 76 } }]);
    s.onEdgesChange([{ type: 'select', id: 'l1', selected: true }]);
    s.updateNodeData('a', { label: 'EDGE-1' });
    return b;
  };

  it('has no selection and no measured size in it', async () => {
    const b = await open();
    await useStore.getState().saveProject();
    const written = (b.saved.at(-1)!.document as ProjectDocument).pages[0]!;
    expect(written.nodes.flatMap(viewFields)).toEqual([]);
    expect(written.edges.filter((e) => 'selected' in e)).toEqual([]);
    expect((written.nodes[0]!.data as { label: string }).label).toBe('EDGE-1');
  });

  it('leaves the window its selection', async () => {
    await open();
    await useStore.getState().saveProject();
    expect(nodes().filter((n: TopoNode) => n.selected).map((n) => n.id)).toEqual(['a', 'b']);
    expect(useStore.getState().dirty).toBe(false);
  });

  it('is what the copy kept against a crash holds as well', async () => {
    await open();
    // A re-routing of the page is in the slot before the page draws it.
    expect(useStore.getState().rerouteAll()).toBe(1);
    const raw = kept.get('corelens.recovery.p-open');
    expect(raw, 'nothing was kept').toBeTruthy();
    // What differs from the saved copy and no more: the device renamed and
    // the link routed again, nothing of what this window selected or
    // measured.
    const page = (JSON.parse(raw!) as { change: DocumentChange }).change.pages[0]!;
    expect(page.nodes!.put.map((n) => [n.id, Object.keys(n.set ?? {})])).toEqual([['a', ['data']]]);
    expect((page.nodes!.put[0]!.set as { data: { label: string } }).data.label).toBe('EDGE-1');
    expect(page.edges!.put.map((e) => e.id)).toHaveLength(1);
    expect(Object.keys(page.edges!.put[0]!.set ?? {})).not.toContain('selected');
    expect(page.edges!.put[0]!.gone ?? []).not.toContain('selected');
  });
});
