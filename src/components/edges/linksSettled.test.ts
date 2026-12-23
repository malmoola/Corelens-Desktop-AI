import { afterEach, describe, expect, it, vi } from 'vitest';

import { chipsPending, registerChip, resetChips } from './chipRegistry';
import { linksSettled } from './linksSettled';
import { jumpPointsOf, jumpsPending, registerPath, resetPaths, subscribeJumps } from './pathRegistry';
import { readText } from '../../lib/sourceText.fixture';

afterEach(() => {
  resetPaths();
  resetChips();
  vi.useRealTimers();
});

/** A wait under way, and whether it is over. */
const waiting = (limitMs?: number) => {
  const state = { over: false };
  void linksSettled(limitMs).then(() => { state.over = true; });
  return state;
};

describe('waiting for the links to finish drawing', () => {
  it('is over at once on a page with nothing left to work out', async () => {
    vi.useFakeTimers();
    const w = waiting();
    await vi.advanceTimersByTimeAsync(40);
    expect(w.over).toBe(true);
  });

  it('lasts until the hops have been found and the links told of them', async () => {
    vi.useFakeTimers();
    // Four hundred links across sixty: found and told over several turns.
    const rows: [string, string][] = Array.from({ length: 400 }, (_, i) => [`row-${i}`, `M-2000,${40 + i * 40}L18040,${40 + i * 40}`]);
    const columns: [string, string][] = Array.from({ length: 60 }, (_, i) => [`column-${i}`, `M${40 + i * 40},-2000L${40 + i * 40},18040`]);
    for (const [id] of rows) {
      subscribeJumps(id, () => {});
      jumpPointsOf(id, 10);
    }
    const w = waiting(60_000);
    // The links say where they run a moment after the wait began, as links
    // mounted by the render before it do.
    await vi.advanceTimersByTimeAsync(20);
    expect(w.over).toBe(false);
    for (const [id, d] of [...rows, ...columns]) registerPath(id, d);
    await vi.advanceTimersByTimeAsync(60);
    expect(jumpsPending()).toBe(true);
    expect(w.over).toBe(false);
    expect(jumpPointsOf('row-0', 10)).toEqual([]);
    for (let i = 0; i < 2000 && !w.over; i += 1) await vi.advanceTimersByTimeAsync(16);
    expect(w.over).toBe(true);
    expect(jumpsPending()).toBe(false);
    expect(jumpPointsOf('row-0', 10)).toHaveLength(60);
    expect(jumpPointsOf('row-399', 10)).toHaveLength(60);
  });

  it('lasts until the port chips have been pushed apart', async () => {
    vi.useFakeTimers();
    registerChip({ key: 'e1:s', x: 0, y: 0, w: 40, h: 14, ux: 1, uy: 0 });
    const w = waiting();
    await vi.advanceTimersByTimeAsync(60);
    expect(chipsPending()).toBe(true);
    expect(w.over).toBe(false);
    await vi.advanceTimersByTimeAsync(80);
    expect(chipsPending()).toBe(false);
    expect(w.over).toBe(true);
  });

  it('gives up after its limit on a page that never comes to rest', async () => {
    vi.useFakeTimers();
    let n = 0;
    registerChip({ key: 'e1:s', x: 0, y: 0, w: 40, h: 14, ux: 1, uy: 0 });
    const moving = setInterval(() => registerChip({ key: 'e1:s', x: (n += 1), y: 0, w: 40, h: 14, ux: 1, uy: 0 }), 50);
    const w = waiting(3000);
    await vi.advanceTimersByTimeAsync(2900);
    expect(w.over).toBe(false);
    await vi.advanceTimersByTimeAsync(200);
    expect(w.over).toBe(true);
    clearInterval(moving);
  });

  it('is what a print waits for, after the page has been drawn for paper and before it is printed', () => {
    const src = readText(new URL('../TopBar.tsx', import.meta.url));
    const [printing, settled, print] = [src.indexOf('setPrinting(true)'), src.indexOf('await linksSettled()'), src.indexOf('window.print()')];
    expect(printing).toBeGreaterThan(0);
    expect(settled).toBeGreaterThan(printing);
    expect(print).toBeGreaterThan(settled);
  });
});
