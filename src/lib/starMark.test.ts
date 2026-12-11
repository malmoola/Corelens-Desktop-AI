import { describe, expect, it } from 'vitest';

import { STAR_MIN_SCREEN, STAR_SIZE, starScale } from './starMark';
import { starMarkup } from '../themes/blueprint-classic';

describe('the star on a starred device', () => {
  it('is drawn large enough to be seen beside a device at full size', () => {
    expect(STAR_SIZE).toBeGreaterThanOrEqual(20);
  });

  it('is not enlarged at full size or closer', () => {
    for (const zoom of [1, 1.5, 4]) expect(starScale(zoom)).toBe(1);
  });

  it('keeps a readable size on screen however far the view is zoomed out', () => {
    for (const zoom of [0.9, 0.6, 0.4, 0.25, 0.16, 0.1, 0.05]) {
      expect(STAR_SIZE * zoom * starScale(zoom), `at ${zoom}`).toBeGreaterThanOrEqual(STAR_MIN_SCREEN);
    }
    // The yellow speck this replaced: 14 px at 16 % is two pixels.
    expect(STAR_SIZE * 0.16 * starScale(0.16)).toBeGreaterThanOrEqual(12);
  });

  it('changes size in a few steps rather than on every turn of the wheel', () => {
    const steps = new Set<number>();
    for (let zoom = 0.05; zoom <= 2; zoom += 0.005) steps.add(starScale(zoom));
    expect(steps.size).toBeLessThanOrEqual(10);
  });

  it('grows as the view goes out, never shrinks', () => {
    let last = 0;
    for (let zoom = 2; zoom >= 0.05; zoom -= 0.01) {
      const k = starScale(zoom);
      expect(k).toBeGreaterThanOrEqual(last);
      last = k;
    }
  });

  it('is written into a file at the same size, outlined', () => {
    const svg = starMarkup(10, 20);
    // The path is drawn on a radius of 7: 14 across before it is scaled.
    const scale = Number(/scale\(([\d.]+)\)/.exec(svg)?.[1] ?? 1);
    expect(14 * scale).toBeGreaterThanOrEqual(STAR_SIZE - 0.5);
    expect(Number(/stroke-width="([\d.]+)"/.exec(svg)![1])).toBeGreaterThanOrEqual(1);
  });
});
