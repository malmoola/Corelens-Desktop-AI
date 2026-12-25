/**
 * The copy kept against an ending nobody is asked about.
 *
 * macOS ends the application without asking the page for Quit from the Dock
 * and for logging out. The slot was written once a minute, so up to a minute
 * of work (what no save had reached yet) went with it. It is written about
 * two seconds after a change, no oftener than every two seconds, and never
 * in a project that is view only.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { ipc } from '../lib/ipc';
import type { Hands } from '../lib/quietSave';
import type { DocumentChange } from '../lib/recoveryChange';
import { useStore, watchRecovery, type TopoNode } from './store';

const meta = { id: 'p-kept', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const slotKey = 'corelens.recovery.p-kept';

const kept = new Map<string, string>();
let writes: number[] = [];
const standIn = {
  getItem: (k: string) => kept.get(k) ?? null,
  setItem: (k: string, v: string) => { if (k === slotKey) writes.push(Date.now()); kept.set(k, v); },
  removeItem: (k: string) => void kept.delete(k),
};
const had = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
beforeAll(() => Object.defineProperty(globalThis, 'localStorage', { value: standIn, configurable: true }));
afterAll(() => {
  if (had) Object.defineProperty(globalThis, 'localStorage', had);
  else delete (globalThis as { localStorage?: unknown }).localStorage;
});

const dev = (id: string, x: number) =>
  ({ id, type: 'device', position: { x, y: 0 }, width: 76, height: 76, data: { label: id, deviceType: 'switch', tags: [], addresses: [] } }) as unknown as TopoNode;

const blank = useStore.getState().doc;
let held = false;
let lastInput = 0;
const hands: Hands = { held: () => held, lastInputAt: () => lastInput };
let stop: () => void = () => undefined;

/** One more thing drawn, as any edit leaves the store. */
const draw = (x: number) => useStore.setState((s) => ({ dirty: true, doc: { ...s.doc, pages: s.doc.pages.map((p, i) => (i === 0 ? { ...p, nodes: [dev('sw', x)] } : p)) } }));
const placed = () => {
  const slot = JSON.parse(kept.get(slotKey) ?? 'null') as { document?: { pages: { nodes: TopoNode[] }[] }; change?: DocumentChange } | null;
  if (slot?.change) return (slot.change.pages[0]!.nodes?.put[0]?.set?.position as { x: number } | undefined)?.x ?? null;
  return slot?.document?.pages[0]!.nodes[0]!.position.x ?? null;
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_756_000_000_000);
  kept.clear();
  writes = [];
  held = false;
  lastInput = 0;
  useStore.setState({ meta, dirty: false, recovery: null, viewOnly: false, doc: { ...blank } });
  stop = watchRecovery(useStore.getState, hands);
});
afterEach(() => {
  stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
  useStore.setState({ meta: null, dirty: false, recovery: null, viewOnly: false, doc: blank });
});

describe('the copy kept for recovery', () => {
  it('holds a change within about two seconds of it', () => {
    draw(10);
    vi.advanceTimersByTime(2_000);
    expect(placed()).toBe(10);
  });

  it('is written every two seconds or so while changes go on, and no oftener', () => {
    // A change and a key every 100 ms for twenty seconds.
    for (let i = 1; i <= 200; i += 1) {
      lastInput = Date.now();
      draw(i);
      vi.advanceTimersByTime(100);
    }
    const gaps = writes.slice(1).map((at, i) => at - writes[i]!);
    expect(writes.length).toBeGreaterThanOrEqual(8);
    expect(Math.min(...gaps)).toBeGreaterThanOrEqual(2_000);
    expect(Math.max(...gaps)).toBeLessThanOrEqual(2_600);
    vi.advanceTimersByTime(2_500);
    expect(placed()).toBe(200);
  });

  it('waits for a button that is held, but not for long', () => {
    held = true;
    draw(10);
    vi.advanceTimersByTime(3_500);
    expect(writes).toEqual([]);
    vi.advanceTimersByTime(1_000);
    expect(placed()).toBe(10);
  });

  it('is not written where nothing is unsaved, nor again for the same work', () => {
    useStore.setState((s) => ({ doc: { ...s.doc } }));
    vi.advanceTimersByTime(10_000);
    expect(writes).toEqual([]);
    draw(10);
    vi.advanceTimersByTime(60_000);
    expect(writes.length).toBe(1);
  });

  it('is never written in a project that is view only', () => {
    useStore.setState({ viewOnly: true });
    draw(10);
    vi.advanceTimersByTime(60_000);
    expect(writes).toEqual([]);
    // Nor where it became so while a write was waiting.
    useStore.setState({ viewOnly: false });
    draw(20);
    vi.advanceTimersByTime(500);
    useStore.setState({ viewOnly: true });
    vi.advanceTimersByTime(60_000);
    expect(writes).toEqual([]);
  });

  it('is not made again of what a save has written while the shared folder is slow to take it', async () => {
    vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
    vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
    vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
    vi.spyOn(ipc, 'keepProject').mockReturnValue(new Promise(() => undefined));
    useStore.setState((s) => ({ settings: { ...s.settings, projectFolder: '/nowhere/shared' } }));
    draw(10);
    await vi.advanceTimersByTimeAsync(100);
    void useStore.getState().saveProject({ auto: true });
    await vi.advanceTimersByTimeAsync(10_000);
    // Unsaved still, as far as the folder goes; offered back at the next
    // opening it would be the very work that opening shows.
    expect(useStore.getState().dirty).toBe(true);
    expect(kept.get(slotKey) ?? null).toBeNull();
    useStore.setState((s) => ({ settings: { ...s.settings, projectFolder: null } }));
  });

  it('leaves unsaved work that is on offer where it is until it is answered', () => {
    kept.set(slotKey, 'from before');
    useStore.setState({ recovery: { savedAt: 1 } });
    draw(10);
    vi.advanceTimersByTime(10_000);
    expect(kept.get(slotKey)).toBe('from before');
    useStore.setState({ recovery: null });
    vi.advanceTimersByTime(2_500);
    expect(placed()).toBe(10);
  });
});
