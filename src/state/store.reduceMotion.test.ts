/**
 * Reduce motion is a preference of this computer, kept the way high
 * contrast is.
 *
 * It started from the system's setting and was written nowhere, so ticking
 * it lasted until the window closed.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

const storage = (start: Record<string, string> = {}) => {
  const kept = new Map(Object.entries(start));
  return {
    kept,
    getItem: (k: string) => kept.get(k) ?? null,
    setItem: (k: string, v: string) => void kept.set(k, v),
    removeItem: (k: string) => void kept.delete(k),
  };
};

/** The store as a window that starts with this in its storage has it. */
async function freshStore(start: Record<string, string> = {}, systemReduces = false) {
  const local = storage(start);
  vi.resetModules();
  vi.stubGlobal('localStorage', local);
  vi.stubGlobal('matchMedia', (q: string) => ({ matches: systemReduces && q.includes('prefers-reduced-motion') }));
  const { useStore } = await import('./store');
  return { useStore, local };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe('Reduce motion', () => {
  it('is written down when it is changed, on and off', async () => {
    const { useStore, local } = await freshStore();
    useStore.getState().setSettings({ reduceMotion: true });
    expect(useStore.getState().settings.reduceMotion).toBe(true);
    expect(local.kept.get('corelens.view.reduceMotion')).toBe('1');
    useStore.getState().setSettings({ reduceMotion: false });
    expect(local.kept.get('corelens.view.reduceMotion')).toBe('0');
  });

  it('is not written by a change to another setting', async () => {
    const { useStore, local } = await freshStore();
    useStore.getState().setSettings({ highContrast: true });
    expect(local.kept.has('corelens.view.reduceMotion')).toBe(false);
  });

  it('starts as it was left on this computer', async () => {
    expect((await freshStore({ 'corelens.view.reduceMotion': '1' })).useStore.getState().settings.reduceMotion).toBe(true);
    // Chosen off here, it stays off whatever the system says.
    expect((await freshStore({ 'corelens.view.reduceMotion': '0' }, true)).useStore.getState().settings.reduceMotion).toBe(false);
  });

  it('follows the system until it is chosen here', async () => {
    expect((await freshStore({}, true)).useStore.getState().settings.reduceMotion).toBe(true);
    expect((await freshStore({}, false)).useStore.getState().settings.reduceMotion).toBe(false);
  });
});
