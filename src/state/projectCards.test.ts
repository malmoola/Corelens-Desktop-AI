/**
 * A project's card on the start screen says what it holds from the moment
 * it is first there, and how its checks last stood after it is closed.
 */
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

import { ipc, type ProjectPackage } from '../lib/ipc';
import { lastSaidOf, readSummary, subscribeSummaries } from '../lib/projectSummary';
import { SAMPLES } from '../lib/samples';
import { EVERY_MS, watchProjectCards } from './projectCards';
import { useStore, type ProjectDocument } from './store';

const kept = new Map<string, string>();
const stoodIn = {
  window: { addEventListener: () => undefined, removeEventListener: () => undefined },
  localStorage: { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v), removeItem: (k: string) => void kept.delete(k) },
};
const had = Object.fromEntries(Object.keys(stoodIn).map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]));
beforeAll(() => {
  for (const [k, value] of Object.entries(stoodIn)) Object.defineProperty(globalThis, k, { value, configurable: true });
});
afterAll(() => {
  for (const k of Object.keys(stoodIn)) {
    if (had[k]) Object.defineProperty(globalThis, k, had[k]!);
    else delete (globalThis as Record<string, unknown>)[k];
  }
});

const sample = () => SAMPLES.find((s) => /Guided tour/.test(s.name))!.build();
const devices = 9;

let stop = () => undefined as void;
beforeEach(() => {
  vi.useFakeTimers();
  const stored = new Map<string, ProjectPackage>();
  const meta = { id: 'p-listed', name: 'Listed', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
  stored.set('p-listed', { meta, documentVersion: 1, document: sample() as never });
  vi.spyOn(ipc, 'loadProject').mockImplementation(async (id) => stored.get(id) ?? null);
  vi.spyOn(ipc, 'saveProject').mockImplementation(async (pkg) => { stored.set(pkg.meta.id, pkg); return null; });
  vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'startValidation').mockImplementation(async (projectId) => ({ sessionId: 's1', projectId, state: 'running', probeCount: devices }) as never);
  vi.spyOn(ipc, 'stopValidation').mockResolvedValue(undefined as never);
  stop = watchProjectCards();
});
afterEach(async () => {
  useStore.setState({ dirty: false });
  await useStore.getState().closeProject();
  stop();
  kept.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

/** The checks answer: this computer's own address, and nobody else's. */
async function answers(): Promise<void> {
  await useStore.getState().startValidation();
  const { doc } = useStore.getState();
  useStore.setState({
    runtime: new Map(doc.probes.map((p) => [p.id, { probeId: p.id, status: p.target === '127.0.0.1' ? 'healthy' : 'down', consecutiveFailures: 0, consecutiveSuccesses: 0 }])) as never,
  });
}
const card = () => readSummary(id)!;
let id = '';
const open = async (doc?: ProjectDocument) => {
  if (doc) await useStore.getState().createProject({ name: 'Made here' }, doc);
  else await useStore.getState().openProject('p-listed');
  id = useStore.getState().meta!.id;
};

describe('a card has its line from the start', () => {
  it('for a project made here, a sample or an import, before anything is saved again', async () => {
    await open(sample());
    await useStore.getState().closeProject();
    expect(card()).toMatchObject({ devices, pages: 1, checkedAt: null });
  });

  it('for one that is opened, however it came to be on this machine', async () => {
    await open();
    await useStore.getState().closeProject();
    expect(card()).toMatchObject({ devices, pages: 1, checkedAt: null });
  });
});

describe('the open project says what its card says', () => {
  it('of each device once the checks have stopped, and tells whoever shows it', async () => {
    await open();
    await answers();
    let told = 0;
    const off = subscribeSummaries(() => { told += 1; });
    await useStore.getState().stopValidation();
    off();
    expect(told).toBeGreaterThan(0);
    const { doc } = useStore.getState();
    const own = doc.probes.find((p) => p.target === '127.0.0.1')!.objectId;
    const other = doc.probes.find((p) => p.target !== '127.0.0.1')!.objectId;
    expect(lastSaidOf(card(), own)).toBe('healthy');
    expect(lastSaidOf(card(), other)).toBe('down');
    expect(lastSaidOf(card(), 'no such device')).toBeNull();
    // The same line read twice is the same object: it is what a view of it
    // compares.
    expect(card()).toBe(card());
  });
});

describe('a card says how the checks last stood', () => {
  it('when the project is closed while they run, with nothing to save', async () => {
    await open();
    await answers();
    await useStore.getState().closeProject();
    expect(card().healthy).toBe(1);
    expect(card().down).toBeGreaterThan(5);
    expect(card().checkedAt).not.toBeNull();
  });

  it('when the closing saves a change made just before it', async () => {
    await open();
    await answers();
    useStore.getState().updateMeta({ site: 'Dock 9' });
    await useStore.getState().closeProject();
    expect(card().healthy).toBe(1);
    expect(card().down).toBeGreaterThan(5);
  });

  it('when they are stopped by hand and the project is saved after', async () => {
    await open();
    await answers();
    await useStore.getState().stopValidation();
    useStore.getState().updateMeta({ site: 'Dock 9' });
    await useStore.getState().saveProject();
    await useStore.getState().closeProject();
    expect(card().down).toBeGreaterThan(5);
  });

  it('while they still run, for a window that ends without closing the project', async () => {
    await open();
    await answers();
    expect(card().checkedAt).toBeNull();
    vi.advanceTimersByTime(EVERY_MS);
    expect(card().down).toBeGreaterThan(5);
  });
});
