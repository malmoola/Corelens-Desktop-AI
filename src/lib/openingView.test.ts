/**
 * A page opens with all of it in sight: the lines under the lowest row above
 * the page tabs, and no device under the overview.
 */
import { describe, expect, it } from 'vitest';

import type { TopoEdge, TopoNode } from '../state/store';
import { drawnBoxes, openingView, type Box } from './openingView';

const device = (id: string, x: number, y: number, over: Record<string, unknown> = {}) => ({
  id, type: 'device', position: { x, y }, width: 76, height: 76,
  data: { label: id, deviceType: 'access-switch', tags: [], addresses: [{ id: `${id}-a`, label: 'Management', address: '192.0.2.10', isPrimary: true }], locked: false, maintenance: false, showDetails: true, ...over },
}) as unknown as TopoNode;
const link = (id: string, source: string, target: string) => ({ id, source, target, data: {} }) as unknown as TopoEdge;

const pane = { width: 740, height: 660 };
const overview = { width: 215, height: 171 };
const shown = (b: Box, v: { x: number; y: number; zoom: number }) => ({ left: b.x * v.zoom + v.x, right: (b.x + b.w) * v.zoom + v.x, top: b.y * v.zoom + v.y, bottom: (b.y + b.h) * v.zoom + v.y });

// Three rows, the last with a device at the right: where the overview is.
const nodes = [device('CORE-1', 120, 0), device('CORE-2', 320, 0), device('DIST-1', 120, 240), device('DIST-2', 320, 240), device('ACC-1', 20, 480), device('ACC-2', 220, 480), device('ACC-3', 420, 480)];
const edges = [link('a', 'CORE-1', 'CORE-2'), link('b', 'DIST-1', 'ACC-1')];

describe('the view a page opens at', () => {
  it('counts what is written under a device as part of it', () => {
    const [box] = drawnBoxes([device('CORE-1', 0, 0)], []);
    expect(box!.h).toBeGreaterThan(76 + 20);
  });

  it('has the whole page above the tabs', () => {
    const boxes = drawnBoxes(nodes, edges);
    const v = openingView(boxes, pane, null)!;
    for (const b of boxes) {
      const s = shown(b, v);
      expect(s.top).toBeGreaterThanOrEqual(0);
      expect(s.bottom).toBeLessThanOrEqual(pane.height);
      expect(s.left).toBeGreaterThanOrEqual(0);
      expect(s.right).toBeLessThanOrEqual(pane.width);
    }
  });

  it('has no device under the overview, and stays as large as it can', () => {
    const boxes = drawnBoxes(nodes, edges);
    const without = openingView(boxes, pane, null)!;
    const v = openingView(boxes, pane, overview)!;
    for (const b of boxes) {
      const s = shown(b, v);
      expect(s.right <= pane.width - overview.width || s.bottom <= pane.height - overview.height).toBe(true);
      expect(s.bottom).toBeLessThanOrEqual(pane.height);
    }
    expect(v.zoom).toBeLessThan(without.zoom);
    expect(v.zoom).toBeGreaterThan(without.zoom * 0.6);
  });

  it('gives nothing up where nothing is in that corner', () => {
    const boxes = drawnBoxes([device('CORE-1', 100, 0), device('ACC-1', 0, 480)], []);
    const tall = [...boxes];
    expect(openingView(tall, pane, overview)).toEqual(openingView(tall, pane, null));
  });

  it('is none for an empty page, and the whole one where the overview leaves no room', () => {
    expect(openingView([], pane, overview)).toBeNull();
    const boxes = drawnBoxes(nodes, edges);
    expect(openingView(boxes, { width: 200, height: 160 }, { width: 150, height: 120 })).toEqual(openingView(boxes, { width: 200, height: 160 }, null));
  });
});
