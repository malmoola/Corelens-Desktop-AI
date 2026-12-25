/**
 * A project is let go of, and the next one opened, whatever the backend
 * does not answer.
 *
 * Closing a project asks the backend to stop what belonged to it: its
 * monitoring, its jobs, its shells, this machine's lock on a kept project,
 * and to forget which project is open. None of those decides whether the
 * project closes, and opening a project closes the one before it first: one
 * that never answered left the Close button doing nothing and the project
 * list opening nothing, with no word of why.
 */
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/ipc', async (original) => ({
  ...(await original<typeof import('../lib/ipc')>()),
  setCurrentProject: vi.fn(async () => undefined),
}));

import { ipc, setCurrentProject, type JobSnapshot, type ProjectPackage } from '../lib/ipc';
import { LET_GO_MS, useStore } from './store';

const meta = (id: string) => ({ id, name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 5, archived: false });
const pkg = (id: string): ProjectPackage => ({ meta: meta(id), documentVersion: 1, document: useStore.getState().doc as never });
const running: JobSnapshot = { id: 1, kind: 'crawl', state: 'running', phase: '', done: 1, total: 4, startedMs: 1 };
const settings = useStore.getState().settings;

/** An answer that never comes. */
const never = <T>(): Promise<T> => new Promise<T>(() => undefined);

/** Everything a closing and an opening ask of the backend, answered. */
function backend() {
  vi.spyOn(ipc, 'loadProject').mockImplementation(async (id) => pkg(id));
  vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  vi.spyOn(ipc, 'stopValidation').mockResolvedValue({ sessionId: null, projectId: null, state: 'stopped', probeCount: 0 });
  vi.spyOn(ipc, 'sshCloseAll').mockResolvedValue(0);
  vi.spyOn(ipc, 'releaseProjectLock').mockResolvedValue();
  vi.spyOn(ipc, 'cancelCrawl').mockResolvedValue(undefined as never);
  vi.spyOn(ipc, 'cancelCollection').mockResolvedValue(undefined as never);
  vi.spyOn(ipc, 'cancelBackup').mockResolvedValue(undefined as never);
}

/** A project open with everything a closing lets go of: monitoring, a job,
 *  a lock in a shared folder. */
function open(id: string) {
  useStore.setState({
    meta: meta(id),
    dirty: false,
    session: { id: 's-1', state: 'running', startedAt: 1 },
    jobs: [running],
    settings: { ...settings, projectFolder: '/shared/site-a' },
  });
}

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

/** Whether `started` has ended once `ms` have passed on the test's clock. */
async function endedAfter(started: Promise<unknown>, ms: number): Promise<boolean> {
  let ended = false;
  void started.then(() => {
    ended = true;
  });
  await vi.advanceTimersByTimeAsync(ms);
  return ended;
}

afterEach(async () => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.mocked(setCurrentProject).mockReset();
  vi.mocked(setCurrentProject).mockImplementation(async () => undefined);
  backend();
  useStore.setState({ dirty: false, session: { id: null, state: 'stopped', startedAt: null }, jobs: [], settings });
  await useStore.getState().closeProject();
  vi.restoreAllMocks();
  kept.clear();
});

const asks = ['stopValidation', 'releaseProjectLock', 'cancelCrawl', 'cancelCollection', 'cancelBackup', 'sshCloseAll'] as const;

describe('a project closed while the backend does not answer', () => {
  it.each(asks)('closes all the same when %s never answers', async (ask) => {
    backend();
    vi.spyOn(ipc, ask).mockReturnValue(never() as never);
    open('p-open');
    vi.useFakeTimers();
    const closing = useStore.getState().closeProject();
    expect(await endedAfter(closing, LET_GO_MS - 500), 'it is given its time').toBe(false);
    expect(await endedAfter(closing, 1000), 'and no more than that').toBe(true);
    expect(useStore.getState().meta).toBeNull();
    expect(useStore.getState().session.state, 'the page does not go on saying it is stopping').toBe('stopped');
    expect(vi.getTimerCount(), 'nothing left waiting').toBe(0);
  });

  it('closes all the same when the backend never takes the word that no project is open', async () => {
    backend();
    vi.mocked(setCurrentProject).mockReturnValue(never());
    open('p-open');
    vi.useFakeTimers();
    const closing = useStore.getState().closeProject();
    expect(await endedAfter(closing, LET_GO_MS + 500)).toBe(true);
    expect(useStore.getState().meta).toBeNull();
  });

  it('waits for none of them longer than its own time when nothing answers at all', async () => {
    backend();
    for (const ask of asks) vi.spyOn(ipc, ask).mockReturnValue(never() as never);
    vi.mocked(setCurrentProject).mockReturnValue(never());
    open('p-open');
    vi.useFakeTimers();
    const closing = useStore.getState().closeProject();
    // Monitoring, the lock, the jobs together, the open project, the shells.
    expect(await endedAfter(closing, 5 * LET_GO_MS + 500)).toBe(true);
    expect(useStore.getState().meta).toBeNull();
  });
});

describe('a project opened from the list while the backend does not answer', () => {
  it('opens all the same when closing the shells never answers', async () => {
    backend();
    vi.spyOn(ipc, 'sshCloseAll').mockReturnValue(never());
    vi.useFakeTimers();
    const opening = useStore.getState().openProject('p-next');
    expect(await endedAfter(opening, LET_GO_MS + 500)).toBe(true);
    expect(useStore.getState().meta?.id).toBe('p-next');
  });

  it('opens all the same when the backend never takes the word that none is open first', async () => {
    backend();
    vi.mocked(setCurrentProject).mockImplementation((id) => (id === null ? never() : Promise.resolve()));
    vi.useFakeTimers();
    const opening = useStore.getState().openProject('p-next');
    expect(await endedAfter(opening, LET_GO_MS + 500)).toBe(true);
    expect(useStore.getState().meta?.id).toBe('p-next');
  });

  it('opens over a project that was open, whose shells never close', async () => {
    backend();
    vi.spyOn(ipc, 'sshCloseAll').mockReturnValue(never());
    open('p-open');
    vi.useFakeTimers();
    const opening = useStore.getState().openProject('p-next');
    expect(await endedAfter(opening, LET_GO_MS + 500)).toBe(true);
    expect(useStore.getState().meta?.id).toBe('p-next');
  });
});
