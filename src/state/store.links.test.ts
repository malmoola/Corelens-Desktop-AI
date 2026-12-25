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

import { canvasShapeOf, layoutLinks } from '../lib/linkLayout';
import { setLinkLayout } from './linkLayoutStore';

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

describe('links let go to follow their devices', () => {
  const at = (id: string, x: number, y: number) => ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType: 'router', tags: [], addresses: [] } }) as never;
  const joined = (id: string, data: object) => ({ id, source: 'a', target: 'b', type: 'live', data: { label: '', pathType: 'bezier', ...data } }) as never;
  const drawn = (id: string) => {
    const page = useStore.getState().doc.pages[0]!;
    return layoutLinks(page.nodes as never, page.edges as never, { shapeOf: canvasShapeOf('glyph') as never }).get(id)!;
  };
  const dataOf = (id: string) => useStore.getState().doc.pages[0]!.edges.find((e) => e.id === id)!.data as Record<string, unknown>;

  it('every link whose end was placed or whose sides were held is on the facing sides at once, as one step', () => {
    // a stands under b; each link leaves a by the bottom or arrives at the top.
    page([at('a', 0, 400), at('b', 0, 0)], [
      joined('placed', { sourceAnchor: { x: 0.5, y: 1 }, pinnedSides: true }),
      joined('both', { sourceAnchor: { x: 0.5, y: 1 }, targetAnchor: { x: 0.5, y: 0 }, pinnedSides: true }),
      // An end placed with the hold on its sides since taken off.
      joined('left', { sourceAnchor: { x: 0.5, y: 1 }, pinnedSides: false }),
      joined('free', { label: 'free' }),
    ]);
    expect(drawn('placed').s.side).toBe('b');
    expect(useStore.getState().unpinLinks()).toBe(3);
    for (const id of ['placed', 'both', 'left', 'free']) {
      expect([drawn(id).s.side, drawn(id).t.side], id).toEqual(['t', 'b']);
      expect(dataOf(id).sourceAnchor).toBeUndefined();
      expect(dataOf(id).pinnedSides).toBeUndefined();
    }
    expect(useStore.getState().past.length).toBe(1);
    expect(useStore.getState().unpinLinks()).toBe(0);
    expect(useStore.getState().past.length).toBe(1);
    useStore.getState().undo();
    expect(dataOf('both').targetAnchor).toEqual({ x: 0.5, y: 0 });
  });

  it('a link is held to the sides it is on, and let go again with the ends placed on it', () => {
    page([at('a', 0, 0), at('b', 0, 400)], [joined('e', {})]);
    setLinkLayout(new Map([['e', drawn('e')]]));
    useStore.getState().holdLinkSides('e', true);
    expect([drawn('e').s.side, drawn('e').t.side]).toEqual(['b', 't']);
    // Moved to the other side of its neighbour, it stays on them.
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [at('a', 0, 800), at('b', 0, 400)] } : p)) } }));
    expect([drawn('e').s.side, drawn('e').t.side]).toEqual(['b', 't']);
    useStore.getState().holdLinkSides('e', false);
    expect([drawn('e').s.side, drawn('e').t.side]).toEqual(['t', 'b']);
    expect(useStore.getState().past.length).toBe(2);
    useStore.getState().updateEdgeData('e', { sourceAnchor: { x: 0.5, y: 1 }, pinnedSides: true });
    useStore.getState().holdLinkSides('e', false);
    expect(drawn('e').s.side).toBe('t');
  });
});
