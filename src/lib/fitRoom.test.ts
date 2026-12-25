import { afterEach, describe, expect, it } from 'vitest';

import { fitFor } from './farView';
import { fitFoot, fitPadding, openingPadding, setFitFolds, setFitFoot, setFitHead } from './fitRoom';

afterEach(() => {
  setFitFoot(0);
  setFitHead(0);
  setFitFolds(() => false);
});

/** Where the foot of a box of the page is in a view, in pixels from the top. */
const footOf = (box: { y: number; height: number }, v: { y: number; zoom: number }) => v.y + (box.y + box.height) * v.zoom;

describe('the room a fit leaves for the title block', () => {
  const page = { x: 0, y: 0, width: 4000, height: 9000 };

  it('is none where there is no block', () => {
    expect(fitPadding(0.1, 800, true)).toBe(0.1);
    expect(openingPadding(0.1, 800, false)).toBe(0.1);
  });

  it('is what the block says it takes, once it is drawn', () => {
    setFitFoot(65);
    expect(fitFoot()).toBe(65);
    expect(footOf(page, fitFor(page, 1200, 800, fitPadding(0.1, 800, true)))).toBeLessThanOrEqual(800 - 65);
    expect(openingPadding(0.1, 800, true)).toEqual(fitPadding(0.1, 800, true));
  });

  it('is kept by the fit a page opens at, before the block is drawn', () => {
    expect(footOf(page, fitFor(page, 1200, 800, openingPadding(0.1, 800, true)))).toBeLessThanOrEqual(800 - 65);
  });
});

describe('the room a fit leaves for the breadcrumb', () => {
  const page = { x: 0, y: 0, width: 4000, height: 9000 };
  const wide = { x: 0, y: 0, width: 9000, height: 2000 };
  const topOf = (box: { y: number }, v: { y: number; zoom: number }) => v.y + box.y * v.zoom;

  it('is how far down it reaches, while it is drawn', () => {
    setFitHead(54);
    for (const box of [page, wide]) {
      expect(topOf(box, fitFor(box, 1200, 800, fitPadding(0.08, 800)))).toBeGreaterThanOrEqual(54);
      expect(topOf(box, fitFor(box, 1200, 800, openingPadding(0.1, 800, false)))).toBeGreaterThanOrEqual(54);
      expect(topOf(box, fitFor(box, 1200, 800, openingPadding(0.1, 800, true)))).toBeGreaterThanOrEqual(54);
    }
  });

  it('is kept by the fit that folds the fans, before it is drawn', () => {
    setFitFolds(() => true);
    expect(topOf(page, fitFor(page, 1200, 800, fitPadding(0.08, 800)))).toBeGreaterThanOrEqual(54);
    setFitFoot(65);
    const view = fitFor(page, 1200, 800, fitPadding(0.08, 800));
    expect(topOf(page, view)).toBeGreaterThanOrEqual(54);
    expect(footOf(page, view)).toBeLessThanOrEqual(800 - 65);
  });
});
