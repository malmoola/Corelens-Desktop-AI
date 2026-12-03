/**
 * Pulling a corner is not a move.
 *
 * A section pulled wider by its top or left edge has a new corner, which
 * React Flow reports as a new position beside the new size. Taken for a
 * move, it carried everything standing in the section along with the
 * corner, and a grouped device pulled the same way dragged its companions.
 * And a resize was no step to undo: Ctrl+Z went back past it.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { moveGroups, useStore } from './store';

const dev = (id: string, x: number, y: number, over: Record<string, unknown> = {}, data: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType: 'access-switch', tags: [], addresses: [], ...data }, ...over }) as never;
const section = (id: string, x: number, y: number, width: number, height: number) => dev(id, x, y, { width, height }, { deviceType: 'zone' });

/** The corner at the top left pulled out by 100 each way: a new position
 *  and a new size, together, as the resizer sends them. */
const pulled = (id: string, x: number, y: number, width: number, height: number, resizing: boolean) => [
  { type: 'position' as const, id, position: { x, y } },
  { type: 'dimensions' as const, id, dimensions: { width, height }, resizing, setAttributes: true },
];

describe('a corner pulled', () => {
  const page = () => [section('dmz', 100, 100, 400, 300), dev('fw1', 160, 160), dev('fw2', 320, 240), dev('out', 700, 700)] as never[];
  const where = (nodes: { id: string; position: { x: number; y: number } }[], id: string) => nodes.find((n) => n.id === id)!.position;

  it('leaves what stands in the section where it was', () => {
    const after = moveGroups(pulled('dmz', 0, 0, 500, 400, true) as never, page() as never) as never[];
    expect(where(after, 'dmz')).toEqual({ x: 0, y: 0 });
    expect(where(after, 'fw1'), 'a device in the section went with the corner').toEqual({ x: 160, y: 160 });
    expect(where(after, 'fw2')).toEqual({ x: 320, y: 240 });
  });

  it('is told from a move, which still carries them', () => {
    const after = moveGroups([{ type: 'position', id: 'dmz', position: { x: 150, y: 130 } }] as never, page() as never) as never[];
    expect(where(after, 'fw1')).toEqual({ x: 210, y: 190 });
    expect(where(after, 'out'), 'what stands outside stays').toEqual({ x: 700, y: 700 });
  });

  it('leaves a grouped device\'s companions where they were', () => {
    const grouped = [dev('a', 0, 0, {}, { groupId: 'g' }), dev('b', 200, 0, {}, { groupId: 'g' })] as never[];
    const after = moveGroups(pulled('a', -40, -40, 116, 116, true) as never, grouped as never) as never[];
    expect(where(after, 'b'), 'a companion went with the corner').toEqual({ x: 200, y: 0 });
  });
});

describe('a resize', () => {
  const set = (nodes: unknown[]) =>
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: [] } : p)) }, past: [], future: [] }));
  const box = (id: string) => {
    const n = useStore.getState().doc.pages[0]!.nodes.find((x) => x.id === id)!;
    return { x: n.position.x, y: n.position.y, w: n.width, h: n.height };
  };
  afterEach(() => set([]));

  it('is one step to undo, however far the corner was pulled', () => {
    set([section('dmz', 100, 100, 400, 300), dev('fw1', 160, 160)]);
    const before = box('dmz');
    const { onNodesChange } = useStore.getState();
    // The corner on its way, then let go.
    onNodesChange(pulled('dmz', 80, 80, 420, 320, true) as never);
    onNodesChange(pulled('dmz', 40, 40, 460, 360, true) as never);
    onNodesChange(pulled('dmz', 0, 0, 500, 400, true) as never);
    onNodesChange([{ type: 'dimensions', id: 'dmz', dimensions: { width: 500, height: 400 }, resizing: false }] as never);
    expect(box('dmz')).toEqual({ x: 0, y: 0, w: 500, h: 400 });
    expect(useStore.getState().past.length, 'a resize took no step, or one for every movement of the corner').toBe(1);
    useStore.getState().undo();
    expect(box('dmz'), 'undo did not put the section back as it was').toEqual(before);
    expect(box('fw1')).toEqual({ x: 160, y: 160, w: 76, h: 76 });
  });

  it('takes no step for a size the canvas merely measured', () => {
    set([dev('a', 0, 0)]);
    useStore.getState().onNodesChange([{ type: 'dimensions', id: 'a', dimensions: { width: 76, height: 76 } }] as never);
    expect(useStore.getState().past.length).toBe(0);
  });
});

describe('a size the canvas measured', () => {
  const set = (nodes: unknown[]) =>
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: [] } : p)) }, past: [], future: [], dirty: false }));
  const node = (id: string) => useStore.getState().doc.pages[0]!.nodes.find((x) => x.id === id)! as { measured?: { width: number; height: number } };
  afterEach(() => set([]));

  it('is written into the node without marking the project changed', () => {
    set([dev('a', 0, 0)]);
    useStore.getState().onNodesChange([{ type: 'dimensions', id: 'a', dimensions: { width: 76, height: 96 } }] as never);
    expect(node('a').measured, 'the measured size was not kept for the canvas').toEqual({ width: 76, height: 96 });
    expect(useStore.getState().dirty, 'measuring a device on open made the project look edited').toBe(false);
    expect(useStore.getState().past.length).toBe(0);
  });

  it('keeps the node as it was when the size has not changed', () => {
    set([dev('a', 0, 0, { measured: { width: 76, height: 96 } })]);
    const before = node('a');
    const doc = useStore.getState().doc;
    useStore.getState().onNodesChange([{ type: 'dimensions', id: 'a', dimensions: { width: 76, height: 96 } }] as never);
    expect(node('a'), 'the same measurement gave the node a new object').toBe(before);
    expect(useStore.getState().doc, 'the same measurement rewrote the document').toBe(doc);
    expect(useStore.getState().dirty).toBe(false);
  });

  it('is told from a resize, which still takes a step and marks the project changed', () => {
    set([section('dmz', 100, 100, 400, 300)]);
    useStore.getState().onNodesChange(pulled('dmz', 100, 100, 500, 400, true) as never);
    useStore.getState().onNodesChange([{ type: 'dimensions', id: 'dmz', dimensions: { width: 500, height: 400 }, resizing: false }] as never);
    expect(useStore.getState().past.length).toBe(1);
    expect(useStore.getState().dirty).toBe(true);
  });
});
