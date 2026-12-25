/**
 * Drawing a crawl onto a page earlier draws left copies on.
 *
 * The copies are folded with the draw, in its one undo step, and the
 * action says how many went so that the status line can.
 */
import { afterEach, describe, expect, it } from 'vitest';

import type { Change } from '../lib/reconcile';
import { useStore } from './store';

const device = (id: string, label: string, over: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, width: 176, height: 96, data: { label, deviceType: 'access-switch', tags: ['discovered'], addresses: [], locked: false, maintenance: false, showDetails: true, ...over } }) as never;
const link = (id: string, source: string, target: string, data: Record<string, unknown> = {}) =>
  ({ id, source, target, type: 'live', data: { sourcePortLabel: '', targetPortLabel: '', label: '', enabled: true, maintenance: false, healthRule: { type: 'follow-source' }, ...data } }) as never;

/** SW1 with the unmanaged switch of its Gi0/5 drawn three times over, each
 *  copy cabled up to SW1 and down to the one host behind the port. */
function drawnThreeTimes() {
  const copies = [1, 2, 3].map((n) => device(`inferred-${n}`, 'Unmanaged switch on Gi0/5', { tags: ['inferred', 'attached'], switchPort: 'SW1 Gi0/5', discoveredVia: 'Inferred from the MAC table' }));
  const nodes = [device('sw1', 'SW1'), device('h1', 'host-1', { tags: ['seen-only', 'attached'] }), ...copies];
  const edges = [1, 2, 3].flatMap((n) => [link(`up-${n}`, 'sw1', `inferred-${n}`, { sourcePortLabel: 'Gi0/5' }), link(`down-${n}`, `inferred-${n}`, 'h1')]);
  useStore.setState((st) => ({
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)), probes: [] },
    past: [],
    future: [],
  }));
}
const page = () => useStore.getState().doc.pages[0]!;
const ids = (xs: readonly { id: string }[]) => xs.map((x) => x.id);
const serialOf = (id: string) => (page().nodes.find((n) => n.id === id)!.data as { serial?: string }).serial;

const change: Change = { id: 'update:sw1', kind: 'changed', subject: 'device', title: 'SW1', details: [], accept: true, patch: { id: 'sw1', data: { serial: 'FAKE0000001' } } };

afterEach(() => useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [], edges: [] } : p)), probes: [] }, past: [], future: [] })));

describe('a crawl drawn onto a page that earlier draws left copies on', () => {
  it('folds the copies with the draw and says how many, in one undo step', () => {
    drawnThreeTimes();
    const done = useStore.getState().applyCrawlChanges([change]);
    expect(done.added).toEqual([]);
    expect(done.tidied).toEqual({ devices: 2, links: 4 });
    expect(ids(page().nodes)).toEqual(['sw1', 'h1', 'inferred-1']);
    expect(ids(page().edges)).toEqual(['up-1', 'down-1']);
    expect(serialOf('sw1')).toBe('FAKE0000001');

    // One undo takes back the draw and the tidying together.
    expect(useStore.getState().past).toHaveLength(1);
    useStore.getState().undo();
    expect(page().nodes).toHaveLength(5);
    expect(page().edges).toHaveLength(6);
    expect(serialOf('sw1')).toBeUndefined();
  });

  it('keeps the copy that has a check on it, with the check', () => {
    drawnThreeTimes();
    useStore.setState((st) => ({ doc: { ...st.doc, probes: [{ id: 'p1', objectKind: 'node', objectId: 'inferred-2' }] as never } }));
    const done = useStore.getState().applyCrawlChanges([change]);
    expect(done.tidied.devices).toBe(2);
    expect(ids(page().nodes)).toEqual(['sw1', 'h1', 'inferred-2']);
    expect(useStore.getState().doc.probes.map((p) => p.objectId)).toEqual(['inferred-2']);
  });

  it('says nothing was tidied on a page with no copies', () => {
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [device('sw1', 'SW1')] as never, edges: [] } : p)) }, past: [], future: [] }));
    expect(useStore.getState().applyCrawlChanges([change]).tidied).toEqual({ devices: 0, links: 0 });
  });
});

describe('what a crawl just added', () => {
  const adds = (...names: string[]): Change =>
    ({ id: `add:${names.join('+')}`, kind: 'added', subject: 'device', title: names.join(', '), details: [], accept: true, addNodes: names.map((n) => device(n.toLowerCase(), n)) });
  const onPage = (nodes: unknown[], edges: unknown[] = []) =>
    useStore.setState((st) => ({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)), probes: [] },
      selectedNodeId: null,
      selectedEdgeId: null,
      past: [],
      future: [],
    }));
  const selected = () => [...page().nodes, ...page().edges].filter((o) => o.selected).map((o) => o.id);
  // The canvas's part: it answers the request with the set it draws, every
  // device of the page unless a check says otherwise.
  const shown = (added: readonly string[], drawn: ReadonlySet<string> = new Set(ids(page().nodes))) => {
    const before = useStore.getState().showRequest.seq;
    useStore.getState().showAdded(added);
    const req = useStore.getState().showRequest;
    return req.seq === before ? 'not asked' : useStore.getState().selectShown(req.ids, drawn);
  };

  it('is selected, alone, and the canvas is asked to show the selection on a page that had a diagram', () => {
    // A device and a link were selected before the result was applied.
    onPage(
      [{ ...(device('sw1', 'SW1') as object), selected: true }, device('sw0', 'SW0')],
      [{ ...(link('l1', 'sw0', 'sw1') as object), selected: true }],
    );
    useStore.setState({ selectedNodeId: 'sw1' });

    const done = useStore.getState().applyCrawlChanges([adds('SW2', 'SW3')]);
    expect(shown(ids(done.added))).toBe('selection');

    expect(selected()).toEqual(['sw2', 'sw3']);
    expect(useStore.getState().selectedNodeId).toBeNull();
    // Selecting is no step of its own: one undo takes the additions back.
    expect(useStore.getState().past).toHaveLength(1);
    useStore.getState().undo();
    expect(ids(page().nodes)).toEqual(['sw1', 'sw0']);
  });

  it('is arranged with the rest of the page, since nobody selected it, and a selection a person makes alone', () => {
    const three = ['sw0', 'sw1', 'sw4'].map((id, i) => ({ ...(device(id, id.toUpperCase()) as object), position: { x: i * 37, y: 900 - i * 300 } }));
    const cabled = [link('l1', 'sw0', 'sw1'), link('l2', 'sw1', 'sw4')];
    const arrange = {
      layer: () => useStore.getState().flowLayout(),
      hub: () => useStore.getState().autoLayout('radial'),
      mesh: () => useStore.getState().autoLayout('force'),
    };
    for (const [name, press] of Object.entries(arrange)) {
      onPage(three, cabled);
      const done = useStore.getState().applyCrawlChanges([adds('SW2', 'SW3')]);
      shown(ids(done.added));
      expect(selected(), name).toEqual(['sw2', 'sw3']);
      // The page is what is arranged, and not only what is said of it: the
      // devices that were there before are laid out with the new ones.
      const stood = () => new Map(page().nodes.map((n) => [n.id, `${n.position.x},${n.position.y}`]));
      const before = stood();
      expect(press().scope, name).toBe('page');
      expect([...stood()].some(([id, at]) => ['sw0', 'sw1', 'sw4'].includes(id) && at !== before.get(id)), name).toBe(true);
      // Let go of, and the same two picked by hand: those two alone.
      useStore.getState().selectNone();
      useStore.getState().onNodesChange(['sw2', 'sw3'].map((id) => ({ type: 'select' as const, id, selected: true })));
      expect(press().scope, `${name}, picked by hand`).toBe('selection');
      // Added to by hand, it is the person's selection too.
      onPage(three, cabled);
      shown(ids(useStore.getState().applyCrawlChanges([adds('SW2', 'SW3')]).added));
      useStore.getState().onNodesChange([{ type: 'select', id: 'sw0', selected: true }]);
      expect(press().scope, `${name}, added to`).toBe('selection');
    }
  });

  it('is evened out with the rest of the page by Tidy', () => {
    const uneven = [0, 1, 2].map((i) => ({ ...(device(`sw${i}`, `SW${i}`) as object), position: { x: i * 400 + (i % 2) * 7, y: (i % 2) * 11 } }));
    onPage(uneven);
    shown(ids(useStore.getState().applyCrawlChanges([adds('SW7', 'SW8')]).added));
    useStore.getState().tidyLayout();
    const ys = page().nodes.filter((n) => /^sw[012]$/.test(n.id)).map((n) => n.position.y);
    expect(new Set(ys).size).toBe(1);
  });

  it('is, where it is one device, also the one the inspector shows, as after a click', () => {
    onPage(
      [{ ...(device('sw1', 'SW1') as object), selected: true }, device('sw0', 'SW0')],
      [{ ...(link('l1', 'sw0', 'sw1') as object), selected: true }],
    );
    useStore.setState({ selectedEdgeId: 'l1' });

    const done = useStore.getState().applyCrawlChanges([adds('SW2')]);
    expect(shown(ids(done.added))).toBe('selection');

    expect(selected()).toEqual(['sw2']);
    expect(useStore.getState().selectedNodeId).toBe('sw2');
    expect(useStore.getState().selectedEdgeId).toBeNull();
  });

  it('asks for the whole page where what was added is all that is on it', () => {
    onPage([]);

    const done = useStore.getState().applyCrawlChanges([adds('SW2', 'SW3')]);
    expect(shown(ids(done.added))).toBe('page');

    expect(selected()).toEqual(['sw2', 'sw3']);
  });

  it('leaves the selection and the view alone where a result added nothing', () => {
    onPage([{ ...(device('sw1', 'SW1') as object), selected: true }]);

    const done = useStore.getState().applyCrawlChanges([change]);
    expect(shown(ids(done.added))).toBe('not asked');

    expect(done.added).toEqual([]);
    expect(selected()).toEqual(['sw1']);
  });

  it('selects only what is on the open page', () => {
    onPage([device('sw1', 'SW1'), device('sw2', 'SW2')]);

    expect(shown(['sw2', 'not-on-this-page'])).toBe('selection');
    expect(selected()).toEqual(['sw2']);

    expect(shown(['not-on-this-page'])).toBeNull();
    expect(selected()).toEqual(['sw2']);
  });

  it('selects only what the canvas draws, never a device a view, a layer or a fold keeps off it', () => {
    onPage([{ ...(device('sw1', 'SW1') as object), selected: true }]);
    const done = useStore.getState().applyCrawlChanges([adds('SW2', 'SW3', 'SW4')]);
    // SW3 and SW4 are hidden or folded into a chip: only SW1 and SW2 are drawn.
    expect(shown(ids(done.added), new Set(['sw1', 'sw2']))).toBe('selection');
    expect(selected()).toEqual(['sw2']);
    expect(useStore.getState().selectedNodeId).toBe('sw2');
  });

  it('selects nothing, and leaves the selection and the view alone, where nothing added is drawn', () => {
    onPage([{ ...(device('sw1', 'SW1') as object), selected: true }]);
    useStore.setState({ selectedNodeId: 'sw1' });
    const done = useStore.getState().applyCrawlChanges([adds('SW2', 'SW3')]);
    expect(shown(ids(done.added), new Set(['sw1']))).toBeNull();
    expect(selected()).toEqual(['sw1']);
    expect(useStore.getState().selectedNodeId).toBe('sw1');
  });

  it('fits the whole page where what was added is all that is drawn, the rest hidden', () => {
    onPage([device('sw1', 'SW1')]);
    const done = useStore.getState().applyCrawlChanges([adds('SW2')]);
    expect(shown(ids(done.added), new Set(['sw2']))).toBe('page');
    expect(selected()).toEqual(['sw2']);
  });
});
