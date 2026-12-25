import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { SLIDE_BYTES, SLIDE_BYTES_MOST, SLIDE_ROOM, SLIDE_ROOM_LEAST, WHEEL_STEPS, slideBytes, slidePans, slideRoom, slideTo } from './panSlide';

type Transform = [number, number, number];

describe('the room a pan in WebKit slides in', () => {
  it('never makes a layer larger than its bound, whatever the window and the screen', () => {
    let made = 0;
    for (const ratio of [1, 1.25, 1.5, 2, 3]) {
      for (const width of [300, 970, 1600, 2560, 3840, 5120]) {
        for (const height of [200, 850, 1300, 2160, 2880]) {
          const room = slideRoom(width, height, ratio);
          const pane = width * height * ratio * ratio * 4;
          if (!room) {
            // None only where the pane alone leaves too little of the bound.
            const least = 1 + 2 * SLIDE_ROOM_LEAST;
            expect(pane * least * least).toBeGreaterThan(SLIDE_BYTES_MOST * 0.99);
            continue;
          }
          made++;
          const bytes = (width + 2 * room.x) * (height + 2 * room.y) * ratio * ratio * 4;
          expect(bytes, `${width} by ${height} at ${ratio}`).toBeLessThanOrEqual(slideBytes(pane));
          expect(room.x).toBeLessThanOrEqual(width * SLIDE_ROOM);
          expect(room.x).toBeGreaterThanOrEqual(Math.floor(width * SLIDE_ROOM_LEAST));
        }
      }
    }
    expect(made).toBeGreaterThan(50);
  });

  it('is the pane itself on each side in an ordinary window, and most of that on a screen of two pixels to one', () => {
    expect(slideRoom(970, 850, 1)).toEqual({ x: 970, y: 850 });
    expect(slideRoom(970, 850, 2)!.x).toBeGreaterThan(970 * 0.8);
  });

  it('takes up to its ordinary bound, twice a pane that is a large part of that, and never more than the most', () => {
    expect(slideBytes(3 * 1048576)).toBe(SLIDE_BYTES);
    expect(slideBytes(56 * 1048576)).toBe(112 * 1048576);
    expect(slideBytes(150 * 1048576)).toBe(SLIDE_BYTES_MOST);
    expect(slideBytes(1500 * 1048576)).toBe(SLIDE_BYTES_MOST);
  });

  it('is some hundreds of pixels in a window over the whole of a 5K or a 6K screen', () => {
    for (const [width, height] of [[2560, 1440], [2500, 1250], [3008, 1692]] as const) {
      const room = slideRoom(width, height, 2);
      expect(room?.x, `${width} by ${height}`).toBeGreaterThan(width * SLIDE_ROOM_LEAST);
      expect(room?.y, `${width} by ${height}`).toBeGreaterThan(250);
    }
  });

  it('is none for a pane that has no size', () => {
    expect(slideRoom(0, 0, 2)).toBeNull();
  });

  it('is used up at its edge, and the pane stands on the screen\'s own pixels', () => {
    const anchor = { at: [100, 100, 0.5] as Transform, room: { x: 50, y: 40 } };
    expect(slideTo(anchor, [150, 60, 0.5], 1)).toEqual({ x: 50, y: -40 });
    expect(slideTo(anchor, [151, 100, 0.5], 1)).toBeNull();
    expect(slideTo(anchor, [100, 59, 0.5], 1)).toBeNull();
    expect(slideTo(anchor, [110.3, 100.3, 0.5], 1)).toEqual({ x: 10, y: 0 });
    expect(slideTo(anchor, [110.3, 100.3, 0.5], 2)).toEqual({ x: 10.5, y: 0.5 });
  });
});

/** As much of an element as a slide touches: its marks, heard by whoever
 *  watches them, and what is written in its style. */
class Part {
  marks = new Map<string, string>();
  written = new Map<string, string>();
  heard: (() => void) | null = null;
  constructor(private parts: Record<string, Part> = {}) {}
  querySelector(selector: string) { return this.parts[selector] ?? null; }
  hasAttribute(name: string) { return this.marks.has(name); }
  getAttribute(name: string) { return this.marks.get(name) ?? null; }
  setAttribute(name: string, value: string) { this.marks.set(name, value); this.heard?.(); }
  removeAttribute(name: string) { this.marks.delete(name); this.heard?.(); }
  style = ((written: Map<string, string>) => ({
    setProperty: (name: string, value: string) => void written.set(name, value),
    removeProperty: (name: string) => void written.delete(name),
    getPropertyValue: (name: string) => written.get(name) ?? '',
    get transform() { return written.get('transform') ?? ''; },
    set transform(value: string) { if (value) written.set('transform', value); else written.delete('transform'); },
  }))(this.written);
}

describe('a pan in WebKit', () => {
  let flow: Part;
  let pane: Part;
  let drawing: Part;
  type Store = Parameters<typeof slidePans>[0];
  let state: ReturnType<Store['getState']>;
  let listeners: Set<Parameters<Store['subscribe']>[0]>;
  let end: () => void;
  const set = (part: Partial<typeof state>) => {
    const was = state;
    state = { ...state, ...part };
    for (const l of listeners) l(state, was);
  };
  const view = (x: number, y: number, zoom = 1) => set({ transform: [x, y, zoom] });
  /** The page's devices, 40 by 40, those named caught by a box. */
  const devices = (spots: Record<string, [number, number]>, ...caught: string[]) => {
    const made = Object.entries(spots).map(([id, [x, y]]) => ({ id, position: { x, y }, data: {}, selected: caught.includes(id), measured: { width: 40, height: 40 } }));
    set({
      nodes: made,
      nodeLookup: new Map(made.map((n) => [n.id, { ...n, internals: { positionAbsolute: n.position, z: 0, userNode: n } }])),
    });
  };
  /** Where the drawing is on the screen: the pane's place, less its room,
   *  and the drawing's own in it. */
  const seen = () => {
    const by = /translate\((-?[\d.]+)px, (-?[\d.]+)px\)/.exec(pane.style.transform)!;
    const at = /translate\((-?[\d.]+)px, (-?[\d.]+)px\) scale\((.+)\)/.exec(drawing.style.getPropertyValue('--slide-at'))!;
    const room = ['--slide-x', '--slide-y'].map((name) => parseFloat(pane.style.getPropertyValue(name)));
    return [Number(at[1]) + Number(by[1]) - room[0]!, Number(at[2]) + Number(by[2]) - room[1]!, Number(at[3])];
  };
  const slid = () => flow.hasAttribute('data-slid');

  beforeEach(() => {
    vi.stubGlobal('MutationObserver', class {
      constructor(private callback: () => void) {}
      observe(part: Part) { part.heard = this.callback; }
      disconnect() { flow.heard = null; }
    });
    drawing = new Part();
    pane = new Part({ '.react-flow__viewport': drawing });
    flow = new Part({ '.react-flow__pane': pane });
    state = { transform: [0, 0, 1], width: 1000, height: 800, domNode: flow as unknown as HTMLDivElement, nodes: [], nodeLookup: new Map(), userSelectionActive: false };
    listeners = new Set();
    end = slidePans({ getState: () => state, subscribe: (l) => { listeners.add(l); return () => listeners.delete(l); } }, () => 1);
  });
  afterEach(() => {
    end();
    vi.unstubAllGlobals();
  });

  it('slides the pane from the first step of a drag, and puts everything back when it ends', () => {
    flow.setAttribute('data-moving', '');
    view(10, 5);
    expect(slid()).toBe(true);
    expect(seen()).toEqual([10, 5, 1]);
    const still = drawing.style.getPropertyValue('--slide-at');
    view(200, -90);
    expect(pane.style.transform).toBe('translate(190px, -95px)');
    expect(drawing.style.getPropertyValue('--slide-at')).toBe(still);
    expect(seen()).toEqual([200, -90, 1]);
    flow.removeAttribute('data-moving');
    expect(slid()).toBe(false);
    expect([...pane.written, ...drawing.written]).toEqual([]);
  });

  it('starts again over the window when its room is used up, and shows the view where it is throughout', () => {
    flow.setAttribute('data-moving', '');
    let starts = 0;
    let at = '';
    for (let x = 0; x <= 5000; x += 100) {
      view(x + 1, x / 2);
      expect(seen()).toEqual([x + 1, x / 2, 1]);
      if (drawing.style.getPropertyValue('--slide-at') !== at) starts++;
      at = drawing.style.getPropertyValue('--slide-at');
    }
    expect(starts).toBeGreaterThan(3);
    expect(starts).toBeLessThan(8);
  });

  it('is not made for a move of the program\'s, and is for the hand held with space, whose steps are each such a move', () => {
    flow.setAttribute('data-gliding', '');
    view(10, 10);
    expect(slid()).toBe(false);
    flow.setAttribute('data-hand', '');
    view(20, 20);
    expect(slid()).toBe(true);
    flow.removeAttribute('data-gliding');
    expect(slid()).toBe(true);
    flow.removeAttribute('data-hand');
    expect(slid()).toBe(false);
  });

  it('is made for a wheel that goes on scrolling and not for one of a few steps', () => {
    flow.setAttribute('data-moving', 'wheel');
    for (let i = 1; i < WHEEL_STEPS; i++) view(i * 10, 0);
    expect(slid()).toBe(false);
    view(WHEEL_STEPS * 10, 0);
    expect(slid()).toBe(true);
  });

  it('is given up at a zoom, which paints at the new size', () => {
    flow.setAttribute('data-moving', '');
    view(10, 10);
    view(12, 12, 1.2);
    expect(slid()).toBe(false);
    view(20, 12, 1.2);
    expect(seen()).toEqual([20, 12, 1.2]);
  });

  it('is not made where the pane alone is most of what it may take', () => {
    state = { ...state, width: 10000, height: 5000 };
    flow.setAttribute('data-moving', '');
    view(10, 10);
    expect(slid()).toBe(false);
  });

  it('holds the frame round what a box caught still with the drawing, whatever is caught while it slides', () => {
    const frame = () => pane.style.getPropertyValue('--slide-frame');
    const at = { a: [30, 50], b: [200, 20], c: [-90, 400] } as Record<string, [number, number]>;
    devices(at, 'a', 'b');
    flow.setAttribute('data-moving', '');
    view(10, 5, 1);
    const held = `${drawing.style.getPropertyValue('--slide-at')} translate(30px, 20px)`;
    expect(frame()).toBe(held);
    view(200, -90);
    expect(frame()).toBe(held);
    devices(at, 'a', 'b', 'c');
    expect(frame()).toBe(`${drawing.style.getPropertyValue('--slide-at')} translate(-90px, 20px)`);
    devices(at);
    expect(frame()).toBe('');
    devices(at, 'b');
    view(5000, 0);
    expect(frame()).toBe(`${drawing.style.getPropertyValue('--slide-at')} translate(200px, 20px)`);
    flow.removeAttribute('data-moving');
    expect([...pane.written, ...drawing.written]).toEqual([]);
  });

  it('is over as soon as a selection box is drawn, which is placed from the pane\'s own corner', () => {
    flow.setAttribute('data-moving', 'wheel');
    for (let i = 1; i <= WHEEL_STEPS; i++) view(i * 10, 0);
    expect(slid()).toBe(true);
    set({ userSelectionActive: true });
    expect(slid()).toBe(false);
    view(500, 0);
    expect(slid()).toBe(false);
  });

  it('is put away when the canvas no longer slides', () => {
    flow.setAttribute('data-moving', '');
    view(10, 10);
    end();
    expect(slid()).toBe(false);
    expect(listeners.size).toBe(0);
  });
});
