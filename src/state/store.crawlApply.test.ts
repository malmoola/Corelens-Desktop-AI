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
