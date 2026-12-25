/**
 * A rearrangement of the whole page is in the recovery slot before the
 * page is told of it.
 *
 * Drawing one is the heaviest thing the window does. A window that does not
 * survive it has nothing saved of it yet, and the slot's own watch writes
 * only seconds after a change: what the person is offered back when the project
 * opens again must be the arrangement they had just asked for.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';

import { activePage } from '../lib/pages';
import { useStore, type TopoEdge, type TopoNode } from './store';

const meta = { id: 'p-layout', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const slotKey = 'corelens.recovery.p-layout';

const dev = (id: string, x: number, y: number, deviceType: string) =>
  ({
    id,
    type: 'device',
    position: { x, y },
    width: 76,
    height: 76,
    data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
  }) as TopoNode;
const link = (id: string, source: string, target: string) =>
  ({
    id,
    source,
    target,
    type: 'live',
    // Bent by hand, so re-routing has something to put back.
    data: { sourcePortLabel: '', targetPortLabel: '', label: '', pathType: 'step', waypoints: [{ x: 5, y: 5 }], direction: 'none', width: 2, color: '#2fbf6b', enabled: true, maintenance: false, healthRule: { type: 'manual', manualStatus: 'unknown' } },
  }) as unknown as TopoEdge;

// Scattered the way a crawl leaves them, and unevenly spaced.
const nodes = () => [
  dev('fw', 703, 611, 'firewall'), dev('core', 118, 523, 'core-switch'),
  dev('d1', 897, 64, 'distribution-switch'), dev('d2', 61, 58, 'distribution-switch'),
  dev('s1', 422, 377, 'access-switch'), dev('s2', 644, 203, 'access-switch'), dev('s3', 301, 41, 'access-switch'),
];
const edges = () => [link('l1', 'fw', 'core'), link('l2', 'core', 'd1'), link('l3', 'core', 'd2'), link('l4', 'd1', 's1'), link('l5', 'd1', 's2'), { ...link('l6', 'd2', 's3'), data: { ...link('l6', 'd2', 's3').data, sourceAnchor: { x: 0.5, y: 1 }, pinnedSides: true } } as TopoEdge];

// The tests run without a browser; the slot is kept in the browser's
// storage, so one is stood in for it here.
const kept = new Map<string, string>();
const standIn = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) };
const had = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
beforeAll(() => Object.defineProperty(globalThis, 'localStorage', { value: standIn, configurable: true }));
afterAll(() => {
  if (had) Object.defineProperty(globalThis, 'localStorage', had);
  else delete (globalThis as { localStorage?: unknown }).localStorage;
});

const blank = useStore.getState().doc;
beforeEach(() => {
  kept.clear();
  useStore.setState((st) => ({
    meta,
    // Saved, and nothing drawn since: the slot's timer would have nothing to write.
    dirty: false,
    recovery: null,
    past: [],
    future: [],
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes(), edges: edges() } : p)) },
  }));
});
afterEach(() => useStore.setState({ meta: null, dirty: false, recovery: null, doc: blank, past: [], future: [] }));

const places = (doc: { pages: { nodes: TopoNode[] }[] }) => Object.fromEntries(doc.pages[0]!.nodes.map((n) => [n.id, n.position]));
const routes = (doc: { pages: { edges: TopoEdge[] }[] }) => doc.pages[0]!.edges.map((e) => [e.id, e.sourceHandle ?? null, e.targetHandle ?? null, (e.data as { pathType?: string }).pathType, (e.data as { waypoints?: unknown[] }).waypoints?.length ?? 0, (e.data as { sourceAnchor?: unknown }).sourceAnchor ?? null]);
const slot = () => {
  const raw = localStorage.getItem(slotKey);
  return raw ? (JSON.parse(raw) as { savedAt: number; document: { pages: { nodes: TopoNode[]; edges: TopoEdge[] }[] } }) : null;
};

/** Runs a rearrangement and gives back what the slot held at the moment
 *  the page was first told of the new document. */
function slotWhenToldOf(rearrange: () => unknown) {
  const before = useStore.getState().doc;
  let held: ReturnType<typeof slot> | undefined;
  const stop = useStore.subscribe((s) => {
    if (held === undefined && s.doc !== before) held = slot();
  });
  try {
    rearrange();
  } finally {
    stop();
  }
  return { before, held };
}

describe('the recovery slot after a rearrangement', () => {
  const arrangements: [string, () => unknown][] = [
    ['Arrange by layer', () => useStore.getState().flowLayout()],
    ['Tidy the layout', () => useStore.getState().tidyLayout()],
    ['Hub and spoke', () => useStore.getState().autoLayout('radial')],
    ['a force-directed layout', () => useStore.getState().autoLayout('force')],
  ];
  for (const [name, arrange] of arrangements) {
    it(`holds the devices where ${name} put them before the page draws them`, () => {
      const { before, held } = slotWhenToldOf(arrange);
      const now = useStore.getState().doc;
      expect(places(now), `${name} moved nothing, so the test proves nothing`).not.toEqual(places(before));
      expect(held, 'nothing was in the slot when the page was told').toBeTruthy();
      expect(places(held!.document)).toEqual(places(now));
      expect(held!.savedAt).toBeGreaterThan(meta.updatedAt);
    });
  }

  const reroutes: [string, () => unknown][] = [
    ['Re-route links', () => useStore.getState().routeLinks()],
    ['Re-route all links', () => useStore.getState().rerouteAll()],
    ['Let every link follow its devices', () => useStore.getState().unpinLinks()],
  ];
  for (const [name, reroute] of reroutes) {
    it(`holds the links as ${name} left them before the page draws them`, () => {
      const { before, held } = slotWhenToldOf(reroute);
      const now = useStore.getState().doc;
      expect(routes(now), `${name} changed nothing, so the test proves nothing`).not.toEqual(routes(before));
      expect(held, 'nothing was in the slot when the page was told').toBeTruthy();
      expect(routes(held!.document)).toEqual(routes(now));
    });
  }

  it('is left alone while unsaved work from before is still on offer', () => {
    const offered = JSON.stringify({ savedAt: 50, document: { ...blank, pages: blank.pages.map((p, n) => (n === 0 ? { ...p, name: 'What was being drawn' } : p)) } });
    localStorage.setItem(slotKey, offered);
    useStore.setState({ recovery: { savedAt: 50 } });
    useStore.getState().flowLayout();
    expect(activePage(useStore.getState().doc).nodes.find((n) => n.id === 'fw')?.position).not.toEqual({ x: 703, y: 611 });
    expect(localStorage.getItem(slotKey), 'the offer was written over').toBe(offered);
  });

  it('holds a page of devices drawn with stencils, whose pictures written once per device would not fit', () => {
    // Storage that takes what a browser's does: five million characters.
    const roomy = standIn.setItem;
    standIn.setItem = (k: string, v: string) => {
      if (v.length > 5_000_000) throw new Error('QuotaExceededError');
      kept.set(k, v);
    };
    try {
      // Four hundred devices, each carrying one of four pictures of twenty
      // thousand characters: eight million characters written device by device.
      const arts = ['QUJD', 'REVG', 'R0hJ', 'SktM'].map((four) => `data:image/svg+xml;base64,${four.repeat(5000)}`);
      const many = Array.from({ length: 400 }, (_, i) => {
        const d = dev(`a${i}`, (i * 37) % 900, (i * 53) % 700, 'access-switch');
        return { ...d, data: { ...d.data, imageDataUrl: arts[i % 4], ownArtwork: true } } as TopoNode;
      });
      const links = Array.from({ length: 399 }, (_, i) => link(`m${i}`, `a${Math.floor(i / 4)}`, `a${i + 1}`));
      useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: many, edges: links } : p)) } }));
      expect(JSON.stringify(useStore.getState().doc).length, 'the test proves nothing unless the plain text is too long').toBeGreaterThan(5_000_000);

      useStore.getState().flowLayout();
      const arranged = useStore.getState().doc;
      const raw = localStorage.getItem(slotKey);
      expect(raw, 'the slot was not written: nothing would be offered back').not.toBeNull();
      expect(raw!.length).toBeLessThan(1_000_000);

      // And what is offered back is the arrangement, pictures and all.
      useStore.setState((st) => ({ recovery: { savedAt: 2 }, dirty: false, doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [], edges: [] } : p)) } }));
      useStore.getState().restoreRecovery();
      const back = activePage(useStore.getState().doc);
      expect(back.nodes).toEqual(activePage(arranged).nodes);
      expect(back.edges).toEqual(activePage(arranged).edges);
      expect((back.nodes[5]!.data as { imageDataUrl?: string }).imageDataUrl).toBe(arts[1]);
    } finally {
      standIn.setItem = roomy;
    }
  });

  it('is not written out again while it holds the very document that is open', async () => {
    let writes = 0;
    const plain = standIn.setItem;
    standIn.setItem = (k: string, v: string) => {
      writes += 1;
      kept.set(k, v);
    };
    const saving = useStore.getState().saveProject;
    try {
      useStore.getState().flowLayout();
      expect(writes).toBe(1);
      // The licence ending saves what there is and, where that fails, keeps
      // it in the slot: the same document as the one the slot has.
      let asked = 0;
      useStore.setState({
        saveProject: () => {
          asked += 1;
          return Promise.reject(new Error('the disk is full'));
        },
      });
      await useStore.getState().setViewOnly(true);
      expect(asked, 'the save was not tried, so the slot was not asked for').toBe(1);
      expect(writes, 'the same document was written out a second time').toBe(1);
      expect(localStorage.getItem(slotKey)).not.toBeNull();
      // Something drawn since is another document, and is written.
      useStore.setState({ viewOnly: false });
      useStore.getState().autoLayout('radial');
      expect(writes).toBe(2);
    } finally {
      standIn.setItem = plain;
      useStore.setState({ saveProject: saving, viewOnly: false });
    }
  });

  it('is not written when there was nothing to rearrange', () => {
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [], edges: [] } : p)) } }));
    expect(useStore.getState().flowLayout().moved).toBe(0);
    expect(useStore.getState().rerouteAll()).toBe(0);
    expect(localStorage.getItem(slotKey)).toBeNull();
  });
});
