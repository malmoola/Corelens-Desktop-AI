import { afterEach, describe, expect, it } from 'vitest';

import { buildLink, createLink } from './createLink';
import { useStore } from '../state/store';

const dev = (id: string, deviceType = 'router') =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label: id, deviceType, tags: [], addresses: [] } }) as never;
const note = (id: string) => ({ id, type: 'note', position: { x: 0, y: 0 }, data: { text: '' } }) as never;

function page(nodes: unknown[]) {
  useStore.setState((st) => ({
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: [] } : p)) },
    past: [],
    future: [],
    dirty: false,
    statusMessage: null,
  }));
}
const edges = () => useStore.getState().doc.pages[0]!.edges;

afterEach(() => page([]));

describe('a link drawn by hand', () => {
  it('from a device to itself makes nothing', () => {
    page([dev('a')]);
    expect(createLink({ id: 'a' }, { id: 'a' })).toBeNull();
    expect(edges()).toHaveLength(0);
    expect(useStore.getState().past).toHaveLength(0);
  });

  it('to a folded group is refused, and says why', () => {
    page([dev('a')]);
    expect(createLink({ id: 'a' }, { id: 'collapsed:x' })).toBeNull();
    expect(edges()).toHaveLength(0);
    expect(useStore.getState().statusMessage).toMatch(/folded group/);
  });

  it('from text, a callout or a note is a straight leader with no health', () => {
    for (const from of [dev('t', 'text'), dev('c', 'callout'), note('n')]) {
      const made = buildLink({ id: (from as { id: string }).id }, { id: 'a' }, [from, dev('a')], 'e1');
      expect(made).not.toBe('self');
      const data = (made as { data: Record<string, unknown> }).data;
      expect(data.kind).toBe('leader');
      expect(data.pathType).toBe('straight');
      expect(data.healthRule).toEqual({ type: 'manual' });
    }
    const cable = buildLink({ id: 'a' }, { id: 'b' }, [dev('a'), dev('b')], 'e2') as { data: Record<string, unknown> };
    expect(cable.data.kind).toBeUndefined();
    expect(cable.data.healthRule).toEqual({ type: 'both-endpoints' });
  });

  it('is selected once made, with both placed ends and the port named, in one step to undo', () => {
    page([dev('a'), dev('b')]);
    const id = createLink({ id: 'a', anchor: { x: 1, y: 0.2 } }, { id: 'b', anchor: { x: 0, y: 0.9 }, port: 'Gi0/3' });
    expect(id).toBeTruthy();
    const e = edges()[0]!;
    expect(e.data?.sourceAnchor).toEqual({ x: 1, y: 0.2 });
    expect(e.data?.targetAnchor).toEqual({ x: 0, y: 0.9 });
    expect(e.data?.targetPortLabel).toBe('Gi0/3');
    expect(e.data?.pinnedSides).toBe(true);
    expect(useStore.getState().selectedEdgeId).toBe(id);
    expect(useStore.getState().past).toHaveLength(1);
    useStore.getState().undo();
    expect(edges()).toHaveLength(0);
  });

  it('dropped on a device\'s middle leaves that end to the layout', () => {
    page([dev('a'), dev('b')]);
    createLink({ id: 'a', anchor: { x: 1, y: 0.5 } }, { id: 'b' });
    const e = edges()[0]!;
    expect(e.data?.sourceAnchor).toEqual({ x: 1, y: 0.5 });
    expect(e.data?.targetAnchor).toBeUndefined();
  });
});
