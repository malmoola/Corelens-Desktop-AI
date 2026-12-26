import { describe, expect, it } from 'vitest';
import { CULL_MIN_NODES, LONG_LINK, ROUTE_MARGIN, SIGHT_MARGIN, hopWindow, isLongLink, hopsInWindow, leavesItsEnds, lineInSight, linksLeavingTheirEnds, sideHandles, sizeHints, sightLineOf, straysToDraw } from './flowCull';
import { canvasShapeOf, layoutLinks } from './linkLayout';
import { readText } from './sourceText.fixture';

describe('drawing only what is in sight', () => {
  it('is for a large page and never for paper, whatever links are on it', () => {
    expect(CULL_MIN_NODES).toBe(500);
    const src = readText(new URL('../components/CanvasFlow.tsx', import.meta.url));
    expect(src).toContain('const inSight = !printing && nodes.length >= CULL_MIN_NODES;');
    expect(src).toContain('onlyRenderVisibleElements={inSight}');
    expect(src.match(/onlyRenderVisibleElements/g)).toHaveLength(1);
    expect(src).toContain('<StrayLinks strays={strays.current}');
  });
});

describe('the links drawn while React Flow does not draw them', () => {
  const node = (x: number, y: number) => ({ measured: { width: 76, height: 76 }, internals: { positionAbsolute: { x, y } } });
  const held = new Map([['a', node(0, 0)], ['b', node(600, 0)]]);
  const stray = { id: 'e', source: 'a', target: 'b', reach: { x1: 38, y1: -2000, x2: 638, y2: 38 } };
  const at = (x: number, y: number, zoom = 1, lookup = held) => straysToDraw([stray], lookup, [-x * zoom, -y * zoom, zoom], 400, 300);

  it('are those with the line in the window and the box round the two devices out of it', () => {
    expect(at(100, -1500)).toEqual(['e']);
    expect(at(100, -1500, 0.5)).toEqual(['e']);
  });

  it('are never one React Flow draws, nor one out of the window altogether', () => {
    expect(at(100, -100)).toEqual([]);
    expect(at(100, -3000)).toEqual([]);
    expect(at(1200, -1500)).toEqual([]);
  });

  it('meet React Flow\'s own rule exactly at the edge of the box', () => {
    // The window's lower edge on the devices' upper edge: no overlap, so
    // React Flow has let the link go.
    expect(at(100, -300)).toEqual(['e']);
    expect(at(100, -299.5)).toEqual([]);
  });

  it('are none while the pane has no size or a device is not held', () => {
    expect(straysToDraw([stray], held, [0, 0, 1], 0, 0)).toEqual([]);
    expect(at(100, -1500, 1, new Map())).toEqual([]);
  });
});

describe('a link that runs far from its two ends', () => {
  // React Flow keeps a link while the box round its two devices is in the
  // window, wherever the line itself runs.
  const glyph = (id: string, x: number, y: number) => ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType: 'access-switch' } });
  const a = { x: 0, y: 0, width: 76, height: 76 };
  const b = { x: 600, y: 0, width: 76, height: 76 };
  const pair = [glyph('a', 0, 0), glyph('b', 600, 0)];
  const strays = (data: Record<string, unknown>, nodes = pair) => {
    const edges = [{ id: 'e', source: 'a', target: 'b', data }];
    return linksLeavingTheirEnds(nodes, edges, layoutLinks(nodes, edges, { shapeOf: canvasShapeOf('glyph') })).length > 0;
  };

  it('is one whose line leaves the box round them by more than the margin', () => {
    expect(ROUTE_MARGIN).toBe(40);
    expect(leavesItsEnds([{ x: 76, y: 38 }, { x: 600, y: 38 }], a, b)).toBe(false);
    // A little outside, as a routed link passing a device's ring is.
    expect(leavesItsEnds([{ x: 38, y: 0 }, { x: 38, y: -15 }, { x: 638, y: -15 }, { x: 638, y: 0 }], a, b)).toBe(false);
    expect(leavesItsEnds([{ x: 38, y: 0 }, { x: 38, y: -40 }, { x: 638, y: -40 }, { x: 638, y: 0 }], a, b)).toBe(false);
    expect(leavesItsEnds([{ x: 38, y: 0 }, { x: 38, y: -41 }, { x: 638, y: -41 }, { x: 638, y: 0 }], a, b)).toBe(true);
    // On each side of the box.
    expect(leavesItsEnds([{ x: 38, y: 76 }, { x: 300, y: 200 }, { x: 638, y: 76 }], a, b)).toBe(true);
    expect(leavesItsEnds([{ x: 0, y: 38 }, { x: -60, y: 38 }, { x: 600, y: 38 }], a, b)).toBe(true);
    expect(leavesItsEnds([{ x: 76, y: 38 }, { x: 740, y: 38 }, { x: 676, y: 38 }], a, b)).toBe(true);
  });

  it('a link drawn by the page between two devices is not one, whatever its kind', () => {
    for (const pathType of ['smoothstep', 'step', 'straight', 'bezier', 'auto']) {
      expect(strays({ pathType }), pathType).toBe(false);
      expect(strays({ pathType }, [glyph('a', 0, 0), glyph('b', 600, 900)]), pathType).toBe(false);
    }
  });

  it('a link bent by hand through a point far from both devices is one', () => {
    for (const pathType of ['straight', 'bezier']) {
      expect(strays({ pathType, waypoints: [{ x: 300, y: -250 }] }), pathType).toBe(true);
      // Bent, but between its two devices.
      expect(strays({ pathType, waypoints: [{ x: 300, y: 60 }] }), pathType).toBe(false);
    }
    // A link of square runs keeps its end runs square, so its detour is the corners between them.
    expect(strays({ pathType: 'smoothstep', waypoints: [{ x: 200, y: 38 }, { x: 200, y: -250 }, { x: 400, y: -250 }, { x: 400, y: 38 }] })).toBe(true);
    expect(strays({ pathType: 'smoothstep', waypoints: [{ x: 200, y: 38 }, { x: 200, y: 20 }, { x: 400, y: 20 }, { x: 400, y: 38 }] })).toBe(false);
  });

  it('a curve is measured along its bow, not by its two ends', () => {
    // Both ends leave upward, one device well below the other: the curve
    // bows above the upper one, further the more it is curved.
    const up = { pathType: 'bezier', sourceAnchor: { x: 0.5, y: 0 }, targetAnchor: { x: 0.5, y: 0 }, pinnedSides: true };
    const stepped = [pair[0]!, glyph('b', 600, 300)];
    expect(strays({ ...up, curvature: 0.02 }, stepped)).toBe(false);
    expect(strays({ ...up, curvature: 1.5 }, stepped)).toBe(true);
  });

  it('a link whose device is not drawn, or that the page has not laid out, is not one', () => {
    const edges = [{ id: 'e', source: 'a', target: 'gone', data: { pathType: 'straight', waypoints: [{ x: 300, y: -250 }] } }];
    expect(linksLeavingTheirEnds(pair, edges, new Map())).toEqual([]);
    expect(linksLeavingTheirEnds(pair, [{ ...edges[0]!, target: 'b' }], new Map())).toEqual([]);
  });
});

describe('what React Flow is told about an object it has not drawn', () => {
  it('a device has one handle, at the middle of its top, named as its element names it', () => {
    const h = sideHandles(76, 76);
    expect(h.map((x) => x.id)).toEqual(['t']);
    expect(h.map((x) => [x.x, x.y])).toEqual([[38, 0]]);
    // A source: links are looked for among sources at both ends.
    expect(h[0]!.type).toBe('source');
    // The device's own element has it first in both of its forms, before
    // any handle a theme adds, since a link ends on the first.
    const device = readText(new URL('../components/nodes/DeviceNode.tsx', import.meta.url));
    const first = '<Handle type="source" position={Position.Top} id="t" className="cv-handle" isConnectable={false} />';
    const forms = device.split(first);
    expect(forms).toHaveLength(3);
    expect(forms[1]!.trimStart().startsWith('{theme === BLUEPRINT_THEME && <OtherHandles />}')).toBe(true);
    expect(forms[2]!.trimStart().startsWith('{theme === BLUEPRINT_THEME && <OtherHandles />}')).toBe(true);
  });

  it('a link is handed to React Flow with no handle named, whatever side the page names for it', () => {
    // A link that names a handle its device does not have is not drawn at all.
    const canvas = readText(new URL('../components/CanvasFlow.tsx', import.meta.url));
    expect(canvas).toContain('const plain = { ...e, sourceHandle: null, targetHandle: null, ariaLabel, zIndex };');
    expect(canvas).toContain('const out = dimmed ? { ...plain,');
  });

  it('one list per size, however many devices are that size', () => {
    expect(sideHandles(76, 76)).toBe(sideHandles(76, 76));
    expect(sideHandles(168, 92)).not.toBe(sideHandles(76, 76));
  });

  it('an object with a size of its own is known without being drawn', () => {
    const hints = sizeHints({ width: 76, height: 76 }, true)!;
    expect(hints.measured).toEqual({ width: 76, height: 76 });
    expect(hints.handles).toBe(sideHandles(76, 76));
  });

  it('a size the canvas has measured is kept over the one asked for', () => {
    const measured = { width: 80, height: 91 };
    expect(sizeHints({ width: 76, height: 76, measured }, true)!.measured).toBe(measured);
    expect(sizeHints({ width: 76, height: 76, measured: {} }, true)!.measured).toEqual({ width: 76, height: 76 });
  });

  it('text and notes have a size and no handles', () => {
    const hints = sizeHints({ width: 168, height: 44 }, false)!;
    expect(hints.handles).toEqual([]);
    expect(hints.measured).toEqual({ width: 168, height: 44 });
  });

  it('an object that takes the size of what it holds is left to be drawn and measured', () => {
    expect(sizeHints({}, true)).toBeNull();
    expect(sizeHints({ width: 120 }, true)).toBeNull();
    expect(sizeHints({ width: 0, height: 0 }, true)).toBeNull();
  });
});

describe('a link kept for the box round its two far devices', () => {
  // A window of 1500 by 950 at 100 %, showing the page from (2000, 1500).
  const view = [-2000, -1500, 1] as const;
  const seen = (line: ReturnType<typeof sightLineOf>, v: readonly [number, number, number] = view) => lineInSight(line, v, 1500, 950);
  const end = (x: number, y: number, side: 't' | 'b' | 'l' | 'r') => ({ x, y, side });

  it('is not drawn while its line is nowhere near the window, though the window is inside that box', () => {
    // From the foot of the page up its left edge and along the top to the far corner.
    const corners = [{ x: 118, y: 4000 }, { x: 118, y: 100 }, { x: 5000, y: 100 }];
    const line = sightLineOf('smoothstep', { s: end(118, 4000, 't'), t: end(5000, 100, 'l'), points: corners });
    expect(line.runs).toBe(true);
    expect(seen(line)).toBe(false);
    // The same link is in sight where the window is over one of its runs.
    expect(seen(line, [0, -1500, 1])).toBe(true);
    expect(seen(line, [-2000, 0, 1])).toBe(true);
  });

  it('is drawn when a run of it crosses the window and no corner is in it', () => {
    const line = sightLineOf('straight', { s: end(0, 0, 'b'), t: end(5000, 4000, 't'), points: null });
    expect(seen(line)).toBe(true);
    // The other diagonal of the same box passes the window by.
    expect(seen(sightLineOf('straight', { s: end(0, 6000, 't'), t: end(8000, 0, 'b'), points: null }), [-200, -200, 1])).toBe(false);
  });

  it('is drawn while its line is within the margin of the window, at any zoom', () => {
    const down = (x: number) => sightLineOf('straight', { s: end(x, 0, 'b'), t: end(x, 9000, 't'), points: null });
    expect(seen(down(2000 - SIGHT_MARGIN + 1))).toBe(true);
    expect(seen(down(2000 - SIGHT_MARGIN - 1))).toBe(false);
    // At a quarter the margin is as many pixels of the screen.
    const far = [-500, -375, 0.25] as const;
    expect(seen(down(2000 - 4 * SIGHT_MARGIN + 4), far)).toBe(true);
    expect(seen(down(2000 - 4 * SIGHT_MARGIN - 4), far)).toBe(false);
    // Zoomed in it is never less than as much of the page.
    const near = [-4000, -3000, 2] as const;
    expect(seen(down(2000 - SIGHT_MARGIN + 1), near)).toBe(true);
    expect(seen(down(2000 - SIGHT_MARGIN - 1), near)).toBe(false);
  });

  it('follows a curve along its bow', () => {
    const curve = sightLineOf('bezier', { s: end(0, 0, 'b'), t: end(6000, 5000, 't'), points: null });
    expect(curve.runs).toBe(true);
    expect(curve.points.length).toBeGreaterThan(8);
    const somewhere = curve.points[8]!;
    expect(seen(curve, [-(somewhere.x - 700), -(somewhere.y - 400), 1])).toBe(true);
    expect(seen(curve, [-4000, -200, 1])).toBe(false);
  });

  it('is kept by the box round its points where it bows between them', () => {
    const bent = sightLineOf('bezier', { s: end(0, 0, 'b'), t: end(6000, 0, 'b'), points: null }, [{ x: 3000, y: 4000 }]);
    expect(bent.runs).toBe(false);
    expect(seen(bent)).toBe(true);
    expect(seen(bent, [-2000, -5000, 1])).toBe(false);
    const over = sightLineOf('bezier', { s: end(0, 0, 't'), t: end(6000, 0, 't'), points: [{ x: 0, y: 0 }, { x: 0, y: -3000 }, { x: 6000, y: -3000 }, { x: 6000, y: 0 }] });
    expect(over.runs).toBe(false);
    expect(seen(over, [-2000, 2000, 1])).toBe(true);
  });

  it('is drawn in a window that has no size yet', () => {
    expect(lineInSight(sightLineOf('straight', { s: end(0, 0, 'b'), t: end(10, 10, 't'), points: null }), [-9000, -9000, 1], 0, 0)).toBe(true);
  });
});

describe('the hops drawn on a link of a large page', () => {
  it('are cut to the window on a long link only: one that runs further than a window, across or down', () => {
    // From one row of an arranged page to the next.
    expect(isLongLink(400, 300, 640, 520)).toBe(false);
    expect(isLongLink(0, 0, LONG_LINK, LONG_LINK)).toBe(false);
    expect(isLongLink(0, 0, LONG_LINK + 1, 0)).toBe(true);
    expect(isLongLink(5000, 3000, 5000, 200)).toBe(true);
  });

  const box = (key: string) => key.split(',').map(Number) as [number, number, number, number];

  it('are those in the window and round it, out to the lines of a grid', () => {
    // 1500 by 950 at 100 %, showing the page from (2000, 1500).
    const [x1, y1, x2, y2] = box(hopWindow([-2000, -1500, 1], 1500, 950));
    expect(x1).toBeLessThanOrEqual(2000 - SIGHT_MARGIN);
    expect(y1).toBeLessThanOrEqual(1500 - SIGHT_MARGIN);
    expect(x2).toBeGreaterThanOrEqual(3500 + SIGHT_MARGIN);
    expect(y2).toBeGreaterThanOrEqual(2450 + SIGHT_MARGIN);
    // And no further out than half a window more.
    expect(x1).toBeGreaterThan(2000 - SIGHT_MARGIN - 750);
    expect(x2).toBeLessThan(3500 + SIGHT_MARGIN + 750);
    expect(y1).toBeGreaterThan(1500 - SIGHT_MARGIN - 750);
    expect(y2).toBeLessThan(2450 + SIGHT_MARGIN + 750);
  });

  it('are the same while the view moves a little, and others once it has moved far', () => {
    const at = (x: number, y: number) => hopWindow([-x, -y, 1], 1500, 950);
    const seen = new Set<string>();
    for (let i = 0; i <= 60; i++) seen.add(at(2000 + i * 6, 1500 + i * 3));
    // 360 px there: at most one line of the grid crossed each way.
    expect(seen.size).toBeLessThanOrEqual(3);
    expect(at(2000, 1500)).not.toBe(at(4000, 1500));
  });

  it('follow the zoom: the whole of a fitted page, a part of it zoomed in', () => {
    const fitted = box(hopWindow([0, 0, 0.1], 1500, 950));
    expect(fitted[0]).toBeLessThanOrEqual(-SIGHT_MARGIN / 0.1);
    expect(fitted[2]).toBeGreaterThanOrEqual(15000 + SIGHT_MARGIN / 0.1);
    const close = box(hopWindow([-8000, -6000, 2], 1500, 950));
    expect(close[0]).toBeLessThanOrEqual(4000 - SIGHT_MARGIN);
    expect(close[2] - close[0]).toBeLessThan(750 + 2 * SIGHT_MARGIN + 2 * 375);
  });

  it('leave out the hops far from the window, and keep the list when none is', () => {
    const window = hopWindow([-2000, -1500, 1], 1500, 950);
    const near = [{ x: 2100, y: 1600 }, { x: 3400, y: 2400 }];
    expect(hopsInWindow(near, window)).toBe(near);
    const mixed = [{ x: 120, y: 993 }, ...near, { x: 9000, y: 1600 }];
    expect(hopsInWindow(mixed, window)).toEqual(near);
    // No window, on a page drawn whole: every hop.
    expect(hopsInWindow(mixed, '')).toBe(mixed);
    expect(hopWindow([0, 0, 1], 0, 0)).toBe('');
  });
});
