/**
 * A link joins two things that are on the page.
 *
 * A group folded into one box is drawn as a box with an id of its own that
 * the document does not have. A link drawn onto that box was stored against
 * that id: it showed while the group stayed folded, was gone from the
 * canvas the moment the group was opened or the project reopened, and
 * stayed in the file with one end nowhere.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore } from './store';

const dev = (id: string) => ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label: id, deviceType: 'router', tags: [], addresses: [] } }) as never;
const link = (id: string, source: string, target: string) => ({ id, source, target, type: 'live', data: {} }) as never;

function page(nodes: unknown[], edges: unknown[] = []) {
  useStore.setState((st) => ({
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)) },
    past: [],
    future: [],
    dirty: false,
  }));
}
const links = () => useStore.getState().doc.pages[0]!.edges.map((e) => e.id).join(',');

afterEach(() => page([]));

describe('a link drawn to a folded group\'s box', () => {
  it('is not stored against the box, which is not in the document', () => {
    page([dev('hq'), dev('branch-1')]);
    useStore.getState().addEdge(link('e-folded', 'hq', 'collapsed:branch'));
    useStore.getState().addEdge(link('e-from', 'collapsed:branch', 'hq'));
    expect(links()).toBe('');
    expect(useStore.getState().past.length, 'a step was taken for a link that was not made').toBe(0);
    expect(useStore.getState().dirty).toBe(false);
  });

  it('leaves a link between two devices as it always was', () => {
    page([dev('hq'), dev('branch-1')]);
    useStore.getState().addEdge(link('e1', 'hq', 'branch-1'));
    expect(links()).toBe('e1');
    expect(useStore.getState().past.length).toBe(1);
  });
});

describe('a link drawn with both ends placed', () => {
  it('keeps both anchors, and is one step to undo', () => {
    page([dev('a'), dev('b')]);
    const placed = { id: 'e2', source: 'a', target: 'b', type: 'live', data: { sourceAnchor: { x: 1, y: 0.25 }, targetAnchor: { x: 0, y: 0.75 }, pinnedSides: true } } as never;
    useStore.getState().addEdge(placed);
    const e = useStore.getState().doc.pages[0]!.edges[0]!;
    expect(e.data?.sourceAnchor).toEqual({ x: 1, y: 0.25 });
    expect(e.data?.targetAnchor).toEqual({ x: 0, y: 0.75 });
    expect(useStore.getState().past.length).toBe(1);
    useStore.getState().undo();
    expect(links()).toBe('');
  });
});
