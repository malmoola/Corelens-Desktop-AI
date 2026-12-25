import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import * as portLabels from '../../lib/portLabels';
import { chipPush, chipVersion, crowdedLinks, registerChip, resetChips, setChipObstacles } from './chipRegistry';
import { registerPath, resetPaths } from './pathRegistry';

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
  resetPaths();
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

describe('the lines port chips keep off', () => {
  // A chip beside its own upright line, which may go further down it.
  const own = { ...chip, key: 'e1:s', link: 'e1', track: [{ x: 100, y: 160 }] };

  it('a link without port labels, moved to where a chip is, pushes it along its own', () => {
    registerPath('e1', 'M 80 0 L 80 300');
    registerPath('e2', 'M 400 0 L 400 300');
    registerChip(own);
    vi.runAllTimers();
    expect(chipPush(own.key)).toEqual({ dx: 0, dy: 0 });
    registerPath('e2', 'M 60 100 L 300 100');
    vi.runAllTimers();
    expect(chipPush(own.key)).toEqual({ dx: 0, dy: 60 });
    expect(crowdedLinks()).toBe(0);
    // And one that takes the whole of its track leaves it undrawn.
    registerPath('e2', 'M 110 0 L 110 300');
    vi.runAllTimers();
    expect(chipPush(own.key).hidden).toBe(true);
    expect(crowdedLinks()).toBe(1);
  });

  it('settling along with the chips, are one pass', () => {
    registerPath('e1', 'M 80 0 L 80 300');
    registerChip(own);
    vi.runAllTimers();
    chipPush(own.key);
    expect(pushChips).toHaveBeenCalledTimes(1);
  });
});
