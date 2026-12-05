import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import * as portLabels from '../../lib/portLabels';
import { chipPush, chipVersion, registerChip, resetChips, setChipObstacles } from './chipRegistry';

vi.mock('../../lib/portLabels', async (importOriginal) => {
  const real = await importOriginal<typeof import('../../lib/portLabels')>();
  return { ...real, pushChips: vi.fn(real.pushChips) };
});
const pushChips = vi.mocked(portLabels.pushChips);

beforeEach(() => {
  vi.useFakeTimers();
  resetChips();
  pushChips.mockClear();
});
afterEach(() => {
  resetChips();
  vi.useRealTimers();
});

/** One chip whose box lies on a device at (100, 100), 40 wide. */
const chip = { key: 'e1:s', x: 100, y: 100, w: 30, h: 12, ux: 1, uy: 0 };
const device = (x: number) => [{ x, y: 100, w: 40, h: 40 }];

describe('the devices port chips keep off', () => {
  it('handed again unchanged, as a selection hands them, push nothing again', () => {
    registerChip(chip);
    setChipObstacles(device(100));
    vi.runAllTimers();
    chipPush(chip.key);
    expect(pushChips).toHaveBeenCalledTimes(1);
    const version = chipVersion();

    // The same boxes in a new list: nothing about the chips changed.
    setChipObstacles(device(100));
    chipPush(chip.key);
    vi.runAllTimers();
    chipPush(chip.key);
    expect(pushChips).toHaveBeenCalledTimes(1);
    expect(chipVersion()).toBe(version);
  });

  it('moved, are pushed round once the register settles, not in the frame that moved them', () => {
    registerChip(chip);
    setChipObstacles(device(1000));
    vi.runAllTimers();
    expect(chipPush(chip.key)).toEqual({ dx: 0, dy: 0 });
    expect(pushChips).toHaveBeenCalledTimes(1);

    // A device dropped onto the chip: the frame it lands in keeps the
    // chip where it was and works nothing out.
    setChipObstacles(device(100));
    expect(chipPush(chip.key)).toEqual({ dx: 0, dy: 0 });
    expect(pushChips).toHaveBeenCalledTimes(1);

    vi.runAllTimers();
    expect(chipPush(chip.key)).not.toEqual({ dx: 0, dy: 0 });
    expect(pushChips).toHaveBeenCalledTimes(2);
  });
});
