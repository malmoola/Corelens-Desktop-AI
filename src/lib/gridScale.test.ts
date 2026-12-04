import { describe, expect, it } from 'vitest';

import { GRID_ZOOM_STEPS, gridSpacing, gridZoom, snapStep } from './gridScale';

describe('a grid that follows the zoom', () => {
  it('is 12 and 60 at 100 %', () => {
    expect(gridSpacing(1)).toEqual({ minor: 12, major: 60, level: 0 });
  });

  it('doubles as the zoom falls so the lines stay at least 8 px apart on screen', () => {
    expect(gridSpacing(0.5)).toEqual({ minor: 24, major: 120, level: 1 });
    expect(gridSpacing(0.25)).toEqual({ minor: 48, major: 240, level: 2 });
    expect(gridSpacing(0.1)).toEqual({ minor: 96, major: 480, level: 3 });
    // Never under 8 px, never 16 or over, across the whole range.
    // Up to the finest level; past it the gap is held at 1.5 (below).
    for (let z = 0.02; z <= 10; z *= 1.17) {
      const px = gridSpacing(z).minor * z;
      expect(px).toBeGreaterThanOrEqual(8);
      expect(px).toBeLessThan(16);
    }
  });

  it('halves as the zoom rises, to a limit, and the major stays every fifth', () => {
    expect(gridSpacing(2)).toEqual({ minor: 6, major: 30, level: -1 });
    expect(gridSpacing(4)).toEqual({ minor: 3, major: 15, level: -2 });
    expect(gridSpacing(8)).toEqual({ minor: 1.5, major: 7.5, level: -3 });
    expect(gridSpacing(40).minor).toBe(1.5);
  });

  it('snaps to the gap that is drawn, and shrugs at nonsense', () => {
    expect(snapStep(1)).toBe(12);
    expect(snapStep(0.3)).toBe(48);
    expect(gridSpacing(NaN)).toEqual(gridSpacing(1));
    expect(gridSpacing(0)).toEqual(gridSpacing(1));
  });
});

describe('the zoom the grid is drawn at', () => {
  it('is the same band as the zoom itself, at the band edges and either side of them', () => {
    // A band changes where the minor gap is 8 px on screen: 8 / 12 = 2/3 at
    // the base gap, halved or doubled for each level.
    for (let level = -6; level <= 6; level++) {
      const edge = (2 / 3) * 2 ** level;
      for (const z of [edge, edge * (1 - 1e-9), edge * (1 + 1e-9), edge * 0.999, edge * 1.001, edge * 1.4]) {
        expect(gridSpacing(gridZoom(z)), `at ${z}`).toEqual(gridSpacing(z));
      }
    }
  });

  it('keeps the spacing of the raw zoom across the whole range', () => {
    for (let z = 0.02; z <= 20; z *= 1.013) expect(gridSpacing(gridZoom(z)), `at ${z}`).toEqual(gridSpacing(z));
  });

  it('moves in a few steps per band, so a wheel tick usually leaves it as it was', () => {
    const seen = new Set<number>();
    // One band: from one edge to the next.
    for (let z = 2 / 3; z < 4 / 3; z *= 1.01) seen.add(gridZoom(z));
    expect(seen.size).toBeLessThanOrEqual(GRID_ZOOM_STEPS);
    expect(seen.size).toBeGreaterThan(1);
  });

  it('stays within a step of the zoom, so a line or a dot keeps its size on screen', () => {
    for (let z = 0.05; z <= 10; z *= 1.07) {
      const ratio = gridZoom(z) / z;
      expect(ratio).toBeGreaterThan(2 ** (-1 / GRID_ZOOM_STEPS));
      expect(ratio).toBeLessThan(2 ** (1 / GRID_ZOOM_STEPS));
    }
  });

  it('shrugs at nonsense as the spacing does', () => {
    expect(gridZoom(NaN)).toBe(1);
    expect(gridZoom(0)).toBe(1);
    expect(gridZoom(-2)).toBe(1);
  });
});
