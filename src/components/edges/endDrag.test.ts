/**
 * Letting go of a link's end: what it changes, and that a line which is not
 * one of the page's links changes nothing.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { useStore } from '../../state/store';
import { dropEnd, endDragAt, leftOwnDevice, releaseEnd } from './endDrag';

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

describe('an end moved on to another device', () => {
  // a at 0, b at 300, c at 600, in a row: a link from a to b, its b end
  // taken to c.
  const three = () => [dev('a', 0), dev('b', 300), dev('c', 600)];
  const dataOf = (id: string) => useStore.getState().doc.pages[0]!.edges.find((e) => e.id === id)!.data as Record<string, unknown>;
  const edgeOf = (id: string) => useStore.getState().doc.pages[0]!.edges.find((e) => e.id === id)!;
  const at = (f: { x: number; y: number }, under?: string) =>
    endDragAt({ which: 'target', ownId: 'b', otherId: 'a', f, zoom: 1, shapeOf: shapeOf as never, under });

  it('held on its middle, is shown on the side facing the link\'s other end and keeps no point', () => {
    page(three(), [link('e1')]);
    const held = at({ x: 638, y: 38 });
    expect(held.snapTo).toBe('c');
    expect(held.anchor).toBeUndefined();
    expect(held.port).toBeUndefined();
    expect(held.side).toBe('l');
    expect(held.x).toBeCloseTo(600 - 6, 6);
    expect(held.y).toBeCloseTo(38, 6);
  });

  it('let go there, goes to that device and is left to the layout', () => {
    page(three(), [{ id: 'e1', source: 'a', target: 'b', type: 'live', data: { label: '', targetAnchor: { x: 1, y: 0.5 }, pinnedSides: true, targetPortLabel: 'Port 9' } }]);
    dropEnd({ edgeId: 'e1', which: 'target', source: 'a', target: 'b', final: at({ x: 638, y: 38 }), drawn: new Set(['a', 'b', 'c']), shapeOf: shapeOf as never });
    expect(edgeOf('e1').target).toBe('c');
    expect(dataOf('e1').targetAnchor).toBeUndefined();
    expect(dataOf('e1').targetPortLabel).toBe('');
    // The pin came with the placed end and goes with it: left on, it holds
    // both ends to the sides they were drawn from, whichever way they face.
    expect(dataOf('e1').pinnedSides).toBeUndefined();
    expect(useStore.getState().past.length).toBe(1);
  });

  it('keeps the pin while the other end is still placed', () => {
    page(three(), [{ id: 'e1', source: 'a', target: 'b', type: 'live', data: { label: '', sourceAnchor: { x: 1, y: 0.25 }, targetAnchor: { x: 0, y: 0.5 }, pinnedSides: true } }]);
    dropEnd({ edgeId: 'e1', which: 'target', source: 'a', target: 'b', final: at({ x: 638, y: 38 }), drawn: new Set(['a', 'b', 'c']), shapeOf: shapeOf as never });
    expect(dataOf('e1').sourceAnchor).toEqual({ x: 1, y: 0.25 });
    expect(dataOf('e1').pinnedSides).toBe(true);
  });

  it('let go on its ring, stays at that point of it', () => {
    page(three(), [link('e1')]);
    // The far side of c's ring, which is 44 from its middle.
    const held = at({ x: 638 + 43, y: 38 });
    expect(held.snapTo).toBe('c');
    expect(held.anchor).toEqual({ x: 1, y: 0.5 });
    dropEnd({ edgeId: 'e1', which: 'target', source: 'a', target: 'b', final: held, drawn: new Set(['a', 'b', 'c']), shapeOf: shapeOf as never });
    expect(edgeOf('e1').target).toBe('c');
    expect(dataOf('e1').targetAnchor).toEqual({ x: 1, y: 0.5 });
    expect(dataOf('e1').pinnedSides).toBe(true);
  });

  it('let go on its name, which lies outside it, goes to that device', () => {
    page(three(), [link('e1')]);
    // Below c's ring, where its name is painted.
    const held = at({ x: 638, y: 38 + 70 }, 'c');
    expect(held.snapTo).toBe('c');
    expect(held.anchor).toBeUndefined();
    expect(at({ x: 638, y: 38 + 70 }).snapTo).toBeUndefined();
  });

  it('let go on its name where the name is within reach of its ring, goes to that device and is placed for it', () => {
    page(three(), [link('e1')]);
    // The name hangs right under the ring, which is 44 from the middle.
    for (const y of [38 + 46, 38 + 50, 38 + 53]) {
      expect(at({ x: 638, y }).anchor, 'the fixture: the ring answers there').toBeDefined();
      const held = endDragAt({ which: 'target', ownId: 'b', otherId: 'a', f: { x: 638, y }, zoom: 1, shapeOf: shapeOf as never, under: 'c', named: 'c' });
      expect(held.snapTo).toBe('c');
      expect(held.anchor).toBeUndefined();
      expect(held.side).toBe('l');
    }
  });

  it('let go on the lower half of a flat drawing from above, is placed for it and takes no port round the back', () => {
    // An access switch is drawn flat, its forty-eight ports along the edge
    // of the drawing: the ones along the bottom are nearer than the middle.
    const sw = { id: 'c', type: 'device', position: { x: 0, y: 400 }, width: 76, height: 76, data: { label: 'c', deviceType: 'access-switch', tags: [], addresses: [], portCount: 48 } } as never;
    page([dev('a', 0), dev('b', 300), sw], [link('e1')]);
    const low = at({ x: 38, y: 438 + 23 });
    expect(low.snapTo).toBe('c');
    expect(low.port).toBeUndefined();
    expect(low.anchor).toBeUndefined();
    expect(low.side).toBe('t');
    // The ports on the side facing the link's other end are there to be taken.
    const high = at({ x: 38, y: 438 - 20 });
    expect(high.port).toBeDefined();
    expect(high.side).toBe('t');
    // Once the end is on that device, a port on any side of it answers.
    const own = endDragAt({ which: 'target', ownId: 'c', otherId: 'a', f: { x: 38, y: 438 + 20 }, zoom: 1, shapeOf: shapeOf as never });
    expect(own.port).toBeDefined();
    expect(own.side).toBe('b');
  });

  it('held over the link\'s other end, is not taken there', () => {
    page(three(), [link('e1')]);
    const held = endDragAt({ which: 'target', ownId: 'b', otherId: 'a', f: { x: 38, y: 38 }, zoom: 1, shapeOf: shapeOf as never });
    expect(held.snapTo).toBeUndefined();
    dropEnd({ edgeId: 'e1', which: 'target', source: 'a', target: 'b', final: held, drawn: new Set(['a', 'b', 'c']), shapeOf: shapeOf as never });
    expect(edgeOf('e1').target).toBe('b');
  });
});

describe('an end let go on the middle of its own device', () => {
  // a at 0, b at 300: a link from a to b whose b end was put on b's far side.
  const two = () => [dev('a', 0), dev('b', 300)];
  const held = (f: { x: number; y: number }) => endDragAt({ which: 'target', ownId: 'b', otherId: 'a', f, zoom: 1, shapeOf: shapeOf as never });
  const dataOf = (id: string) => useStore.getState().doc.pages[0]!.edges.find((e) => e.id === id)!.data as Record<string, unknown>;
  const drop = (f: { x: number; y: number }) =>
    dropEnd({ edgeId: 'e1', which: 'target', source: 'a', target: 'b', final: held(f), drawn: new Set(['a', 'b']), shapeOf: shapeOf as never });

  it('held there, is shown on the side facing the link\'s other end and keeps no point', () => {
    page(two(), [link('e1')]);
    // At the very middle, a little right of it and a little left: a bearing
    // read there put the end on the far side, the near one or under it.
    for (const f of [{ x: 338, y: 38 }, { x: 343, y: 36 }, { x: 331, y: 45 }]) {
      const at = held(f);
      expect(at.snapTo).toBe('b');
      expect(at.anchor).toBeUndefined();
      expect(at.side).toBe('l');
      expect(at.x).toBeCloseTo(300 - 6, 6);
      expect(at.y).toBeCloseTo(38, 6);
    }
  });

  it('let go there, is left to the layout, as one step, and stays on its device', () => {
    page(two(), [{ id: 'e1', source: 'a', target: 'b', type: 'live', data: { label: '', targetAnchor: { x: 1, y: 0.5 }, pinnedSides: true, targetPortLabel: 'Port 9' } }]);
    drop({ x: 343, y: 36 });
    const edge = useStore.getState().doc.pages[0]!.edges.find((e) => e.id === 'e1')!;
    expect(edge.target).toBe('b');
    expect(dataOf('e1').targetAnchor).toBeUndefined();
    expect(dataOf('e1').pinnedSides).toBeUndefined();
    // Its own device still: the port it names there is kept.
    expect(dataOf('e1').targetPortLabel).toBe('Port 9');
    expect(useStore.getState().past.length).toBe(1);
  });

  it('keeps the pin while the other end is still placed', () => {
    page(two(), [{ id: 'e1', source: 'a', target: 'b', type: 'live', data: { label: '', sourceAnchor: { x: 1, y: 0.25 }, targetAnchor: { x: 1, y: 0.5 }, pinnedSides: true } }]);
    drop({ x: 338, y: 38 });
    expect(dataOf('e1').targetAnchor).toBeUndefined();
    expect(dataOf('e1').sourceAnchor).toEqual({ x: 1, y: 0.25 });
    expect(dataOf('e1').pinnedSides).toBe(true);
  });

  it('changes nothing, and takes no step, when the end was the layout\'s already', () => {
    page(two(), [link('e1')]);
    useStore.setState({ future: [useStore.getState().doc as never] });
    const before = useStore.getState().doc;
    drop({ x: 338, y: 38 });
    const s = useStore.getState();
    expect(s.doc).toBe(before);
    expect(s.past.length).toBe(0);
    expect(s.future.length).toBe(1);
    expect(s.dirty).toBe(false);
  });

  it('round its ring, it still stays where it is let go', () => {
    page(two(), [link('e1')]);
    // On b's ring at its far side, and well inside the ring on the same bearing.
    for (const x of [338 + 43, 338 + 30]) {
      const at = held({ x, y: 38 });
      expect(at.snapTo).toBe('b');
      expect(at.anchor).toEqual({ x: 1, y: 0.5 });
    }
    drop({ x: 338 + 30, y: 38 });
    expect(dataOf('e1').targetAnchor).toEqual({ x: 1, y: 0.5 });
    expect(dataOf('e1').pinnedSides).toBe(true);
  });
});

describe('an end taken hold of through its device\'s ring, its link not selected', () => {
  // a at 0, b at 300, c at 600: the b end of a link from a to b.
  const three = () => [dev('a', 0), dev('b', 300), dev('c', 600)];
  const left = (f: { x: number; y: number }, zoom = 1) => {
    const at = endDragAt({ which: 'target', ownId: 'b', otherId: 'a', f, zoom, shapeOf: shapeOf as never });
    return leftOwnDevice(at, shapeOf({ position: { x: 300, y: 0 } }) as never, f, zoom, 'b');
  };

  it('is still on its device round its ring, a little off it, and in its middle', () => {
    page(three(), [link('e1')]);
    expect(left({ x: 338 + 44, y: 38 })).toBe(false);
    expect(left({ x: 338, y: 38 + 44 + 20 })).toBe(false);
    expect(left({ x: 338 + 20, y: 38 + 20 })).toBe(false);
    expect(left({ x: 338, y: 38 })).toBe(false);
  });

  it('has left it once it is further off than an end slid round it strays, or on another device', () => {
    page(three(), [link('e1')]);
    // Thirty units below b's ring; nearer on screen when zoomed out.
    expect(left({ x: 338, y: 38 + 44 + 30 })).toBe(true);
    expect(left({ x: 338, y: 38 + 44 + 30 }, 0.5)).toBe(false);
    expect(left({ x: 338, y: 38 + 44 + 60 }, 0.5)).toBe(true);
    // On c, on its ring and in its middle; and on a, the link's other end.
    expect(left({ x: 638 - 43, y: 38 })).toBe(true);
    expect(left({ x: 638, y: 38 })).toBe(true);
    expect(left({ x: 38, y: 38 })).toBe(true);
  });
});

describe('an end handed back to the layout', () => {
  const dataOf = (id: string) => useStore.getState().doc.pages[0]!.edges.find((e) => e.id === id)!.data as Record<string, unknown>;

  it('gives up the point it was placed at, and the held sides with the last placed end', () => {
    page([dev('a', 0), dev('b', 300)], [{ id: 'e1', source: 'a', target: 'b', type: 'live', data: { label: '', sourceAnchor: { x: 1, y: 0.25 }, targetAnchor: { x: 0, y: 0.5 }, pinnedSides: true } }]);
    expect(releaseEnd('e1', 'source')).toBe(true);
    expect(dataOf('e1').sourceAnchor).toBeUndefined();
    expect(dataOf('e1').pinnedSides).toBe(true);
    expect(releaseEnd('e1', 'target')).toBe(true);
    expect(dataOf('e1').targetAnchor).toBeUndefined();
    expect(dataOf('e1').pinnedSides).toBeUndefined();
    expect(useStore.getState().past.length).toBe(2);
  });

  it('lets go of sides held with no point placed, and after that takes no step', () => {
    page([dev('a', 0), dev('b', 300)], [{ id: 'e1', source: 'a', target: 'b', type: 'live', data: { label: '', pinnedSides: true } }]);
    expect(releaseEnd('e1', 'source')).toBe(true);
    expect(dataOf('e1').pinnedSides).toBeUndefined();
    expect(useStore.getState().past.length).toBe(1);
    expect(releaseEnd('e1', 'source')).toBe(false);
    expect(releaseEnd('gone', 'source')).toBe(false);
    expect(useStore.getState().past.length).toBe(1);
  });
});
