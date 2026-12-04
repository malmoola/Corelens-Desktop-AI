import { afterEach, describe, expect, it } from 'vitest';

import type { Guide } from '../lib/alignment';
import { sameGuides, useDragOverlay } from './dragOverlay';

const line = (at: number): Guide => ({ orientation: 'vertical', at, from: 0, to: 100 });

describe('the alignment guides in the drag overlay', () => {
  afterEach(() => useDragOverlay.getState().showGuides([]));

  it('tells two lists that draw the same lines from two that do not', () => {
    expect(sameGuides([line(10)], [line(10)])).toBe(true);
    expect(sameGuides([], [])).toBe(true);
    expect(sameGuides([line(10)], [line(11)])).toBe(false);
    expect(sameGuides([line(10)], [{ ...line(10), orientation: 'horizontal' }])).toBe(false);
    expect(sameGuides([line(10)], [line(10), line(20)])).toBe(false);
  });

  it('tells its listeners only when the lines drawn change', () => {
    let told = 0;
    const stop = useDragOverlay.subscribe(() => (told += 1));
    const { showGuides } = useDragOverlay.getState();
    showGuides([]);
    expect(told).toBe(0);
    showGuides([line(10)]);
    expect(told).toBe(1);
    const shown = useDragOverlay.getState().guides;
    showGuides([line(10)]);
    expect(told).toBe(1);
    expect(useDragOverlay.getState().guides).toBe(shown);
    showGuides([line(12)]);
    expect(told).toBe(2);
    showGuides([]);
    expect(told).toBe(3);
    expect(useDragOverlay.getState().guides).toEqual([]);
    stop();
  });
});
