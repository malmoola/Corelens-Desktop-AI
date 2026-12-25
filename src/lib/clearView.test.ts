import { describe, expect, it } from 'vitest';

import { boxesWithNames, clearView, type Box } from './clearView';
import { AUTO_FOLD_ZOOM } from './clusters';
import { fitFor } from './farView';
import { SAMPLES } from './samples';

const sample = SAMPLES.find((s) => /Guided tour/.test(s.name))!.build();
const page = sample.pages[0]!;
const sampleBoxes = boxesWithNames(page.nodes, page.edges);
/** A page as wide as it is high, which fitted to a window lies under the
 *  card: devices as they are drawn, each with its name, and a note. */
const boxes: Box[] = [
  ...([[320, 0], [320, 120], [320, 250], [320, 380], [120, 510], [520, 510], [400, 640], [620, 640], [120, 640]] as const).map(([x, y]) => ({ x: x + 50, y: y + 10, w: 76, h: 126 })),
  { x: 720, y: 40, w: 300, h: 210 },
];
/** Where the tour's card lies on the canvas, and the overview in its corner. */
const card: Box = { x: 12, y: 44, w: 300, h: 240 };
const corner = (pane: { width: number; height: number }): Box => ({ x: pane.width - 216, y: pane.height - 166, w: 216, h: 166 });
const over = (v: { x: number; y: number; zoom: number }, f: Box, on = boxes) =>
  on.filter((b) => b.x * v.zoom + v.x < f.x + f.w && (b.x + b.w) * v.zoom + v.x > f.x && b.y * v.zoom + v.y < f.y + f.h && (b.y + b.h) * v.zoom + v.y > f.y).length;
const fitted = (pane: { width: number; height: number }, boxesOf = boxes) => {
  const boxes = boxesOf;
  const x = Math.min(...boxes.map((b) => b.x));
  const y = Math.min(...boxes.map((b) => b.y));
  return fitFor({ x, y, width: Math.max(...boxes.map((b) => b.x + b.w)) - x, height: Math.max(...boxes.map((b) => b.y + b.h)) - y }, pane.width, pane.height, 0.1, 2);
};

describe('the view the guided sample opens at', () => {
  for (const pane of [{ width: 990, height: 850 }, { width: 836, height: 750 }, { width: 700, height: 610 }]) {
    it(`has none of the sample under the tour's card in a pane of ${pane.width} by ${pane.height}, and all of it in sight`, () => {
      // As the tour asks: clear of its card, and of the overview as well
      // where there is room for both.
      const now = fitted(pane, sampleBoxes);
      const v = clearView(sampleBoxes, pane, [card, corner(pane)], now) ?? clearView(sampleBoxes, pane, [card], now) ?? now;
      expect(over(v, card, sampleBoxes)).toBe(0);
      for (const b of sampleBoxes) {
        expect(b.x * v.zoom + v.x).toBeGreaterThanOrEqual(0);
        expect(b.y * v.zoom + v.y).toBeGreaterThanOrEqual(0);
        expect((b.x + b.w) * v.zoom + v.x).toBeLessThanOrEqual(pane.width);
        expect((b.y + b.h) * v.zoom + v.y).toBeLessThanOrEqual(pane.height);
      }
    });
  }
});

describe('a page fitted to a window with the tour\'s card on it', () => {
  for (const pane of [{ width: 990, height: 850 }, { width: 836, height: 750 }, { width: 700, height: 610 }]) {
    it(`leaves the tour's card a place of its own in a pane of ${pane.width} by ${pane.height}`, () => {
      const now = fitted(pane);
      expect(over(now, card), 'the page fitted to the whole pane has devices under the card').toBeGreaterThan(0);
      const v = clearView(boxes, pane, [card, corner(pane)], now)!;
      expect(over(v, card)).toBe(0);
      expect(over(v, corner(pane))).toBe(0);
      for (const b of boxes) {
        expect(b.x * v.zoom + v.x).toBeGreaterThanOrEqual(0);
        expect(b.y * v.zoom + v.y).toBeGreaterThanOrEqual(0);
        expect((b.x + b.w) * v.zoom + v.x).toBeLessThanOrEqual(pane.width);
        expect((b.y + b.h) * v.zoom + v.y).toBeLessThanOrEqual(pane.height);
      }
      expect(v.zoom, 'and is no smaller than it has to be').toBeGreaterThan(now.zoom * 0.5);
    });
  }

  it('is left alone where nothing is under the card', () => {
    expect(clearView([{ x: 500, y: 500, w: 76, h: 76 }], { width: 1000, height: 800 }, [card], { x: 0, y: 0, zoom: 1 })).toBeNull();
  });

  it('is not made so small that the page folds its fans into chips', () => {
    const many: Box[] = Array.from({ length: 84 }, (_, i) => ({ x: (i % 12) * 170, y: Math.floor(i / 12) * 190, w: 76, h: 110 }));
    const pane = { width: 1000, height: 760 };
    const now = { x: 40, y: 80, zoom: 0.46 };
    const v = clearView(many, pane, [card], now);
    expect(v === null || v.zoom >= AUTO_FOLD_ZOOM).toBe(true);
    expect(clearView(many, pane, [{ x: 0, y: 0, w: 1000, h: 330 }], now), 'where only a smaller one would do').toBeNull();
  });

  it('and where there is no room for both', () => {
    const pane = { width: 330, height: 300 };
    expect(clearView(boxes, pane, [card], fitted(pane))).toBeNull();
  });
});
