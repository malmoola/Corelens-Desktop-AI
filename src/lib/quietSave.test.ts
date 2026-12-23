import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { AUTOSAVE_TIMES, whenQuiet, type Hands } from './quietSave';

describe('work that waits for the hands to be still', () => {
  let held = false;
  let lastInput = -1e9;
  const hands: Hands = { held: () => held, lastInputAt: () => lastInput };
  let ran = 0;
  const work = () => {
    ran += 1;
  };
  const key = () => {
    lastInput = Date.now();
  };

  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
    held = false;
    lastInput = -1e9;
    ran = 0;
  });
  afterEach(() => vi.useRealTimers());

  it('runs after its delay when nobody is doing anything', () => {
    whenQuiet(work, AUTOSAVE_TIMES, hands);
    vi.advanceTimersByTime(2499);
    expect(ran).toBe(0);
    vi.advanceTimersByTime(1);
    expect(ran).toBe(1);
    vi.advanceTimersByTime(60_000);
    expect(ran, 'once').toBe(1);
  });

  it('does not run while a button is held, and runs once it is let go', () => {
    whenQuiet(work, AUTOSAVE_TIMES, hands);
    // A drag begun a second in and held for six.
    vi.advanceTimersByTime(1000);
    held = true;
    key();
    vi.advanceTimersByTime(6000);
    expect(ran, 'in the middle of the drag').toBe(0);
    held = false;
    key();
    vi.advanceTimersByTime(600);
    expect(ran, 'before the pause').toBe(0);
    vi.advanceTimersByTime(300);
    expect(ran).toBe(1);
  });

  it('waits for a pause in typing', () => {
    whenQuiet(work, AUTOSAVE_TIMES, hands);
    // A key every 200 ms for five seconds.
    for (let t = 0; t < 5000; t += 200) {
      key();
      vi.advanceTimersByTime(200);
    }
    expect(ran, 'between two keys').toBe(0);
    vi.advanceTimersByTime(400);
    expect(ran, 'not yet a pause').toBe(0);
    vi.advanceTimersByTime(300);
    expect(ran).toBe(1);
  });

  it('saves work that never pauses, at the latest a quarter of a minute on', () => {
    whenQuiet(work, AUTOSAVE_TIMES, hands);
    for (let t = 0; t < 14_800; t += 200) {
      key();
      vi.advanceTimersByTime(200);
    }
    expect(ran).toBe(0);
    for (let t = 0; t < 1000; t += 200) {
      key();
      vi.advanceTimersByTime(200);
    }
    expect(ran).toBe(1);
  });

  it('still waits for a held button after that, and for nothing after a minute', () => {
    whenQuiet(work, AUTOSAVE_TIMES, hands);
    held = true;
    vi.advanceTimersByTime(30_000);
    expect(ran, 'half a minute into one long drag').toBe(0);
    vi.advanceTimersByTime(30_500);
    // A button that looks held for a minute was let go where it could not
    // be seen: the save is not put off for ever.
    expect(ran).toBe(1);
  });

  it('is called off', () => {
    const off = whenQuiet(work, AUTOSAVE_TIMES, hands);
    vi.advanceTimersByTime(1000);
    off();
    vi.advanceTimersByTime(60_000);
    expect(ran).toBe(0);
    // And called off while it waits for a pause.
    const again = whenQuiet(work, AUTOSAVE_TIMES, hands);
    held = true;
    vi.advanceTimersByTime(5000);
    again();
    held = false;
    vi.advanceTimersByTime(60_000);
    expect(ran).toBe(0);
  });
});
