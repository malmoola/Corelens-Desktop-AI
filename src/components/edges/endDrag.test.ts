/**
 * Letting go of a link's end: what it changes, and that a line which is not
 * one of the page's links changes nothing.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore } from '../../state/store';
import { dropEnd } from './endDrag';

const dev = (id: string, x: number) =>
  ({ id, type: 'device', position: { x, y: 0 }, width: 76, height: 76, data: { label: id, deviceType: 'router', tags: [], addresses: [], serial: '', notes: '' } }) as never;
const link = (id: string) => ({ id, source: 'a', target: 'b', type: 'live', data: { label: '' } }) as never;

function page(nodes: unknown[], edges: unknown[]) {
  useStore.setState((st) => ({
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)) },
    past: [],
    future: [],
    dirty: false,
  }));
}
const shapeOf = (n: { position: { x: number; y: number } }) => ({ x: n.position.x, y: n.position.y, w: 76, h: 76, round: true });
/** Slid round device a to the top of it and let go there. */
const slid = { which: 'source' as const, x: 38, y: -6, side: 't' as const, snapTo: 'a', anchor: { x: 0.5, y: 0 } };

afterEach(() => page([], []));

describe('an end let go round its own device', () => {
  it('is kept where it was put, as one step', () => {
    page([dev('a', 0), dev('b', 300)], [link('e1'), link('e2'), link('e3')]);
    dropEnd({ edgeId: 'e1', which: 'source', source: 'a', target: 'b', final: slid as never, drawn: new Set(['a', 'b']), shapeOf: shapeOf as never });
    const s = useStore.getState();
    expect((s.doc.pages[0]!.edges.find((e) => e.id === 'e1')!.data as { sourceAnchor?: unknown }).sourceAnchor).toEqual({ x: 0.5, y: 0 });
    expect(s.past.length).toBe(1);
    expect(s.dirty).toBe(true);
  });

  it('changes nothing when the line is a fold of parallel links, not a link of the page', () => {
    page([dev('a', 0), dev('b', 300)], [link('e1'), link('e2'), link('e3')]);
    // Something to redo, which a step that changes nothing must not wipe.
    useStore.setState({ future: [useStore.getState().doc as never] });
    const before = useStore.getState().doc;
    dropEnd({ edgeId: 'fold:a|b', which: 'source', source: 'a', target: 'b', final: slid as never, drawn: new Set(['a', 'b']), shapeOf: shapeOf as never });
    const s = useStore.getState();
    expect(s.doc).toBe(before);
    expect(s.past.length, 'an empty undo step').toBe(0);
    expect(s.future.length, 'redo was wiped').toBe(1);
    expect(s.dirty, 'the project was marked changed').toBe(false);
  });
});
