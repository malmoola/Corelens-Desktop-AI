/**
 * A change to a whole selection's size, text or style is one step to undo,
 * and leaves every shape it did not change as the object it was, so the
 * canvas draws again only what changed.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore, type TopoNode } from './store';

const dev = (id: string, over: Record<string, unknown> = {}) =>
  ({
    id,
    type: 'device',
    position: { x: 100, y: 100 },
    width: 176,
    height: 96,
    data: { label: id, deviceType: 'access-switch', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...over },
  }) as TopoNode;
const note = (id: string) =>
  ({ id, type: 'note', position: { x: 0, y: 0 }, width: 260, height: 160, data: { title: id, body: '', variant: 'plain', fontSize: 13, locked: false } }) as TopoNode;

function page(nodes: TopoNode[]) {
  useStore.setState((st) => ({
    doc: {
      ...st.doc,
      pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes, edges: [], canvas: { ...p.canvas, nodeStyle: 'card' as const } } : p)),
    },
    past: [],
    future: [],
    dirty: false,
    copiedStyle: null,
  }));
}
const nodes = () => useStore.getState().doc.pages[0]!.nodes;
const byId = (id: string) => nodes().find((n) => n.id === id)!;
const steps = () => useStore.getState().past.length;

afterEach(() => page([]));

describe('a bulk change', () => {
  it('resizes twenty-three devices as one step, and one undo puts them all back', () => {
    const ids = Array.from({ length: 23 }, (_, i) => `d${i}`);
    page(ids.map((id) => dev(id)));
    const got = useStore.getState().resizeNodes(ids, { kind: 'set', width: 240, height: 120 });
    expect(got).toEqual({ changed: 23, skipped: 0 });
    expect(steps()).toBe(1);
    expect(nodes().every((n) => n.width === 240 && n.height === 120)).toBe(true);
    expect(useStore.getState().dirty).toBe(true);
    useStore.getState().undo();
    expect(nodes().every((n) => n.width === 176 && n.height === 96 && n.position.x === 100)).toBe(true);
    useStore.getState().redo();
    expect(nodes().every((n) => n.width === 240)).toBe(true);
  });

  it('skips a locked device, says so, and leaves the shapes it did not change as they were', () => {
    page([dev('a'), dev('b', { locked: true }), dev('c')]);
    const untouched = byId('b');
    const got = useStore.getState().resizeNodes(['a', 'b'], { kind: 'step', direction: 1 });
    expect(got).toEqual({ changed: 1, skipped: 1 });
    expect(byId('b')).toBe(untouched);
    expect(byId('c')).toBe(nodes()[2]);
    expect(byId('c').width).toBe(176);
  });

  it('takes no step when nothing changes', () => {
    page([dev('a')]);
    expect(useStore.getState().resizeNodes(['a'], { kind: 'set', width: 176 }).changed).toBe(0);
    expect(useStore.getState().styleNodesText(['a'], { bold: false })).toBe(0);
    expect(steps()).toBe(0);
  });

  it('changes the text of devices and notes together as one step', () => {
    page([dev('a'), dev('b'), note('n')]);
    expect(useStore.getState().styleNodesText(['a', 'b', 'n'], { font: 'serif', size: 18 })).toBe(3);
    expect(steps()).toBe(1);
    expect(byId('a').data).toMatchObject({ labelStyle: { font: 'serif', size: 18 } });
    expect(byId('n').data).toMatchObject({ font: 'serif', fontSize: 18 });
    useStore.getState().undo();
    expect('labelStyle' in byId('a').data).toBe(false);
    expect(byId('n').data).toMatchObject({ fontSize: 13 });
    expect((byId('n').data as { font?: string }).font).toBeUndefined();
  });

  it('takes a colour dragged across the picker as one step, as the single inspector does', () => {
    page([dev('a'), dev('b'), note('n')]);
    const ids = ['a', 'b', 'n'];
    for (const c of ['#110000', '#220000', '#330000', '#440000']) useStore.getState().styleNodesText(ids, { color: c });
    expect(steps(), 'one drag of the colour is one step').toBe(1);
    expect(byId('a').data).toMatchObject({ labelStyle: { color: '#440000' } });
    for (const c of ['#001100', '#002200']) useStore.getState().styleNodesText(['a', 'b'], { background: c });
    expect(steps(), 'another field is another step').toBe(2);
    useStore.getState().undo();
    expect(byId('a').data).toMatchObject({ labelStyle: { color: '#440000' } });
    useStore.getState().undo();
    expect('labelStyle' in byId('a').data).toBe(false);
    expect((byId('n').data as { textColor?: string }).textColor).toBeUndefined();
  });

  it('takes a bulk icon colour dragged across the picker as one step', () => {
    page([dev('a'), dev('b')]);
    for (const c of ['#110000', '#220000', '#330000']) {
      useStore.getState().mapManyNodeData(['a', 'b'], (d) => ({ style: { ...d.style, iconColor: c } }), 'Set iconColor', 'bulk-colour:iconColor');
    }
    expect(steps()).toBe(1);
    useStore.getState().undo();
    expect('style' in byId('a').data).toBe(false);
  });

  it('copies one shape’s style and pastes it on the rest, size too, as one step', () => {
    page([dev('src', { style: { background: '#000000' }, labelStyle: { bold: true, font: 'mono' } }), dev('a'), dev('b')]);
    useStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, i) => (i === 0 ? { ...p, nodes: p.nodes.map((n) => (n.id === 'src' ? ({ ...n, width: 300, height: 150 } as TopoNode) : n)) } : p)) } }));
    expect(useStore.getState().copyStyle('src')).toBe(true);
    expect(steps(), 'copying is not an edit').toBe(0);
    const got = useStore.getState().pasteStyle(['a', 'b'], true);
    expect(got).toEqual({ changed: 2, skipped: 0 });
    expect(steps()).toBe(1);
    for (const id of ['a', 'b']) {
      expect(byId(id).data).toMatchObject({ style: { background: '#000000' }, labelStyle: { bold: true, font: 'mono' } });
      expect([byId(id).width, byId(id).height]).toEqual([300, 150]);
    }
    useStore.getState().undo();
    for (const id of ['a', 'b']) {
      expect('style' in byId(id).data).toBe(false);
      expect(byId(id).width).toBe(176);
    }
  });

  it('with the grid on, leaves resized shapes on the grid', () => {
    page([dev('a', { deviceType: 'rectangle' })]);
    useStore.setState((s) => ({ doc: { ...s.doc, gridSnap: true } }));
    try {
      useStore.getState().resizeNodes(['a'], { kind: 'step', direction: 1 });
      expect(byId('a').position).toEqual({ x: 96, y: 96 });
      expect(byId('a').width).toBe(220);
    } finally {
      useStore.setState((s) => ({ doc: { ...s.doc, gridSnap: false } }));
    }
  });

  it('pastes nothing when nothing was copied', () => {
    page([dev('a')]);
    expect(useStore.getState().pasteStyle(['a'], true)).toEqual({ changed: 0, skipped: 0 });
    expect(steps()).toBe(0);
  });
});

describe('a bulk change to links', () => {
  const link = (id: string, data: Record<string, unknown> = {}) => ({ id, source: 'a', target: 'b', type: 'live', data: { enabled: true, ...data } });
  const withLinks = (edges: ReturnType<typeof link>[]) =>
    useStore.setState((st) => ({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [dev('a'), dev('b')], edges: edges as never } : p)) },
      past: [],
      future: [],
    }));
  const edge = (id: string) => useStore.getState().doc.pages[0]!.edges.find((e) => e.id === id)!.data as Record<string, unknown>;

  it('sets the label font and text size of every selected link as one step each, keeping each one’s own style', () => {
    withLinks([link('l1', { labelStyle: { bold: true, color: '#112233' } }), link('l2'), link('l3', { labelStyle: { size: 9 } }), link('other')]);
    expect(useStore.getState().styleEdgesText(['l1', 'l2', 'l3'], { font: 'mono' })).toBe(3);
    expect(useStore.getState().styleEdgesText(['l1', 'l2', 'l3'], { size: 16 })).toBe(3);
    expect(steps()).toBe(2);
    expect(edge('l1').labelStyle).toEqual({ bold: true, color: '#112233', font: 'mono', size: 16 });
    expect(edge('l2').labelStyle).toEqual({ font: 'mono', size: 16 });
    expect(edge('l3').labelStyle).toEqual({ font: 'mono', size: 16 });
    expect(edge('other').labelStyle).toBeUndefined();
    useStore.getState().undo();
    expect(edge('l3').labelStyle).toEqual({ font: 'mono', size: 9 });
    useStore.getState().undo();
    expect(edge('l1').labelStyle).toEqual({ bold: true, color: '#112233' });
    expect(edge('l2').labelStyle).toBeUndefined();
  });

  it('puts the font and size back to the default, and takes no step when nothing changes', () => {
    withLinks([link('l1', { labelStyle: { font: 'serif', size: 14 } }), link('l2', { labelStyle: { font: 'serif' } })]);
    expect(useStore.getState().styleEdgesText(['l1', 'l2'], { font: 'serif' })).toBe(0);
    expect(steps()).toBe(0);
    expect(useStore.getState().styleEdgesText(['l1', 'l2'], { font: null, size: null })).toBe(2);
    expect(steps()).toBe(1);
    expect('labelStyle' in edge('l1')).toBe(false);
    expect('labelStyle' in edge('l2')).toBe(false);
  });
});
