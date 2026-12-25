/**
 * The window's full screen for a presentation: taken, left by the system's
 * own hand, the person's own left alone, and given back by the page that
 * follows one loaded again in the middle of it.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const win = vi.hoisted(() => ({ full: false, asked: [] as boolean[] }));
vi.mock('./ipc', () => ({
  isDesktop: true,
  windowIsFullScreen: async () => win.full,
  setWindowFullScreen: async (on: boolean) => {
    win.asked.push(on);
    win.full = on;
  },
}));

import { giveBackScreen, takeScreen } from './presentScreen';

/** Sets the window's state as a desktop does, and tells the page its size
 *  changed. */
const desktopPuts = (full: boolean) => {
  win.full = full;
  window.dispatchEvent(new Event('resize'));
};

beforeEach(() => {
  vi.useFakeTimers();
  const kept = new Map<string, string>();
  vi.stubGlobal('window', new EventTarget());
  vi.stubGlobal('sessionStorage', {
    getItem: (k: string) => kept.get(k) ?? null,
    setItem: (k: string, v: string) => void kept.set(k, v),
    removeItem: (k: string) => void kept.delete(k),
  });
  win.full = false;
  win.asked = [];
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('a presentation and the window', () => {
  it('takes the screen and gives it back', async () => {
    const left = vi.fn();
    const release = takeScreen(left);
    await vi.advanceTimersByTimeAsync(400);
    expect(win.full).toBe(true);
    release();
    await vi.advanceTimersByTimeAsync(0);
    expect(win.asked).toEqual([true, false]);
    expect(left).not.toHaveBeenCalled();
    // Nothing is left for the next page to give back.
    await giveBackScreen();
    expect(win.asked).toEqual([true, false]);
  });

  it('is left when the desktop takes the window out of full screen, also when nothing changes size', async () => {
    const left = vi.fn();
    takeScreen(left);
    await vi.advanceTimersByTimeAsync(400);
    window.dispatchEvent(new Event('resize'));
    await vi.advanceTimersByTimeAsync(3000);
    expect(left).not.toHaveBeenCalled();
    win.full = false;
    await vi.advanceTimersByTimeAsync(1000);
    expect(left).toHaveBeenCalled();

    const again = vi.fn();
    takeScreen(again);
    await vi.advanceTimersByTimeAsync(100);
    desktopPuts(false);
    await vi.advanceTimersByTimeAsync(0);
    expect(again).toHaveBeenCalledTimes(1);
  });

  it('leaves a window that was full screen already as it is', async () => {
    desktopPuts(true);
    const release = takeScreen(vi.fn());
    await vi.advanceTimersByTimeAsync(400);
    release();
    await vi.advanceTimersByTimeAsync(0);
    expect(win).toEqual({ full: true, asked: [] });
    await giveBackScreen();
    expect(win.asked).toEqual([]);
  });

  it('a page loaded again in the middle of one gives the window its frame back', async () => {
    takeScreen(vi.fn());
    await vi.advanceTimersByTimeAsync(400);
    // The page goes with nothing of it run; the next one starts.
    await giveBackScreen();
    expect(win.full).toBe(false);
    await giveBackScreen();
    expect(win.asked).toEqual([true, false]);
  });
});
