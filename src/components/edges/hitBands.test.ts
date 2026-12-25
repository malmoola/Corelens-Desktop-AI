import { describe, expect, it } from 'vitest';

import { hitBandWidth, nearestBand } from './hitBands';

describe("a link's band", () => {
  it('is twelve pixels on screen at any zoom a link is worked on at', () => {
    for (const zoom of [0.35, 0.5, 1, 2, 4]) expect(hitBandWidth(zoom) * zoom, `${zoom}`).toBeCloseTo(12);
  });

  it('is never as wide as half a device', () => {
    for (const zoom of [0.3, 0.1, 0.001, 0]) expect(hitBandWidth(zoom)).toBeLessThan(76 / 2);
  });
});

describe('the pointer on several bands', () => {
  const lanes = ['M0,0L200,0', 'M0,10L200,10', 'M0,20C60,20 140,20 200,20'];

  it('means the link whose line is nearest, wherever it is in the drawing', () => {
    expect([-3, 0, 4, 6, 10, 14, 16, 25].map((y) => nearestBand(lanes, 90, y))).toEqual([0, 0, 0, 1, 1, 1, 2, 2]);
    expect(nearestBand([...lanes].reverse(), 90, 0)).toBe(2);
  });

  it('is the one on top where two lines are all but one', () => {
    expect(nearestBand(['M0,0.3L200,0.3', 'M0,0L200,0', 'M0,12L200,12'], 90, 0.3)).toBe(1);
    expect(nearestBand(['M0,0.3L200,0.3', 'M0,0L200,0'], 90, 0.3, 0.1)).toBe(0);
  });

  it('is the one drawn last where two cross, and none where there is no line', () => {
    expect(nearestBand(['M0,0L100,100', 'M0,100L100,0'], 50, 50)).toBe(1);
    expect(nearestBand(['', 'M5,5'], 0, 0)).toBe(-1);
  });
});
