/**
 * An opening of a project that was given up on, or overtaken by a later
 * one, does nothing more when the answer it was waiting for arrives.
 *
 * Opening waits on the backend at every step. A caller that stopped waiting
 * (the page that starts again holds the opening to a limit) has shown
 * another screen by then, and a second opening may have started: the first
 * must not put its project behind either, or leave the backend answering
 * for a project the page does not have open.
 */
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/ipc', async (original) => ({
  ...(await original<typeof import('../lib/ipc')>()),
  setCurrentProject: vi.fn(async () => undefined),
}));

import { ipc, setCurrentProject, type ProjectPackage } from '../lib/ipc';
import { abandonOpening, LET_GO_MS, useStore } from './store';

const pkg = (id: string, name: string): ProjectPackage => ({
  meta: { id, name, customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 5, archived: false },
  documentVersion: 1,
  document: useStore.getState().doc as never,
});

/** An answer held until it is let go. */
function held<T>(): { answer: Promise<T>; letGo: (value: T) => void } {
  let letGo: (value: T) => void = () => undefined;
  const answer = new Promise<T>((resolve) => {
    letGo = resolve;
  });
  return { answer, letGo };
}

/** Everything an opening asks of the backend, answered at once. */
function backend(projects: ProjectPackage[]) {
  vi.spyOn(ipc, 'loadProject').mockImplementation(async (id) => projects.find((p) => p.meta.id === id) ?? null);
  vi.spyOn(ipc, 'getSettings').mockResolvedValue({} as never);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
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
/** Lets what is waiting on the backend go on. */
const settle = async () => {
  for (let n = 0; n < 20; n += 1) await Promise.resolve();
  await new Promise((r) => setTimeout(r, 0));
};
/** Which project the backend was last told is open. */
const told = () => vi.mocked(setCurrentProject).mock.calls.at(-1)?.[0] ?? null;

afterEach(async () => {
  useStore.setState({ dirty: false });
  await useStore.getState().closeProject();
  vi.restoreAllMocks();
  vi.mocked(setCurrentProject).mockReset();
  vi.mocked(setCurrentProject).mockImplementation(async () => undefined);
  kept.clear();
});

describe('an opening that was given up on', () => {
  it('opens nothing when the project it was reading arrives', async () => {
    backend([]);
    const read = held<ProjectPackage | null>();
    vi.spyOn(ipc, 'loadProject').mockReturnValue(read.answer);
    const opening = useStore.getState().openProject('p-late');
    await settle();
    abandonOpening();
    read.letGo(pkg('p-late', 'Late'));
    await opening;
    expect(useStore.getState().meta).toBeNull();
    expect(vi.mocked(setCurrentProject).mock.calls.map(([id]) => id), 'the backend is never told it is open').not.toContain('p-late');
  });

  it('tells the backend no project is open when it was given up while the backend was being told', async () => {
    backend([pkg('p-late', 'Late')]);
    const telling = held<void>();
    vi.mocked(setCurrentProject).mockImplementation((id) => (id === 'p-late' ? telling.answer : Promise.resolve()));
    const opening = useStore.getState().openProject('p-late');
    await settle();
    expect(told()).toBe('p-late');
    abandonOpening();
    telling.letGo();
    await opening;
    expect(useStore.getState().meta).toBeNull();
    expect(told()).toBeNull();
  });

  it('reads no settings and asks no question after it', async () => {
    backend([pkg('p-late', 'Late')]);
    const settings = held<never>();
    const reading = vi.spyOn(ipc, 'getSettings').mockReturnValue(settings.answer);
    const status = vi.spyOn(ipc, 'keptProjectStatus');
    const opening = useStore.getState().openProject('p-late');
    await settle();
    expect(reading).toHaveBeenCalled();
    abandonOpening();
    settings.letGo({ projectFolder: '/shared/late' } as never);
    await opening;
    expect(useStore.getState().meta).toBeNull();
    expect(status, 'the shared copy is not looked for').not.toHaveBeenCalled();
    expect(useStore.getState().copyQuestion).toBeNull();
  });
});

describe('what an opening that was given up was still waiting for', () => {
  it('does not clear what the start screen says when the project before it is let go late', async () => {
    backend([pkg('p-late', 'Late')]);
    const shells = held<number>();
    vi.spyOn(ipc, 'sshCloseAll').mockReturnValue(shells.answer);
    const opening = useStore.getState().openProject('p-late');
    await settle();
    abandonOpening();
    useStore.getState().setStatusMessage('The project did not open again.');
    shells.letGo(0);
    await opening;
    expect(useStore.getState().statusMessage).toBe('The project did not open again.');
    expect(useStore.getState().meta).toBeNull();
  });

  it('does not clear it either when that wait runs out instead of being answered', async () => {
    backend([pkg('p-late', 'Late')]);
    vi.spyOn(ipc, 'sshCloseAll').mockReturnValue(new Promise<number>(() => undefined));
    vi.useFakeTimers();
    let ended = false;
    try {
      void useStore.getState().openProject('p-late').then(() => {
        ended = true;
      });
      await vi.advanceTimersByTimeAsync(LET_GO_MS / 2);
      abandonOpening();
      useStore.getState().setStatusMessage('The project did not open again.');
      await vi.advanceTimersByTimeAsync(LET_GO_MS);
    } finally {
      vi.useRealTimers();
    }
    // Answered again from here, so that what tidies up after this test
    // does not wait on it as well.
    vi.spyOn(ipc, 'sshCloseAll').mockResolvedValue(0);
    expect(ended, 'the opening ends at the limit of that wait').toBe(true);
    expect(useStore.getState().statusMessage).toBe('The project did not open again.');
    expect(useStore.getState().meta).toBeNull();
  });

  it('does not close a project opened by hand in the meantime, or drop what was done in it since', async () => {
    backend([pkg('p-late', 'Late'), pkg('p-hand', 'By hand')]);
    const shells = held<number>();
    vi.spyOn(ipc, 'sshCloseAll').mockReturnValueOnce(shells.answer).mockResolvedValue(0);
    const late = useStore.getState().openProject('p-late');
    await settle();
    abandonOpening();
    await useStore.getState().openProject('p-hand');
    expect(useStore.getState().meta?.id).toBe('p-hand');
    useStore.setState({ dirty: true, statusMessage: 'Moved 3 devices.' });
    shells.letGo(0);
    await late;
    expect(useStore.getState().meta?.id, 'the project opened by hand stays open').toBe('p-hand');
    expect(useStore.getState().dirty, 'with its work since the last save').toBe(true);
    expect(useStore.getState().statusMessage).toBe('Moved 3 devices.');
    expect(told(), 'and the backend still answers for it').toBe('p-hand');
  });

  it('does not put its settings in the store when they arrive', async () => {
    backend([pkg('p-late', 'Late')]);
    const settings = held<never>();
    vi.spyOn(ipc, 'getSettings').mockReturnValueOnce(settings.answer);
    const opening = useStore.getState().openProject('p-late');
    await settle();
    abandonOpening();
    settings.letGo({ projectFolder: '/shared/late', backupFolder: '/backups/late', sftpHost: 'sftp.example.net' } as never);
    await opening;
    const now = useStore.getState().settings;
    expect([now.projectFolder, now.backupFolder, now.sftpHost], 'a project that is not open has its folders in the store').toEqual([null, null, '']);
  });

  it('does not put them over the settings the start screen has read since', async () => {
    backend([pkg('p-late', 'Late')]);
    const settings = held<never>();
    vi.spyOn(ipc, 'getSettings').mockReturnValueOnce(settings.answer).mockResolvedValue({ backupFolder: '/backups/all' } as never);
    const opening = useStore.getState().openProject('p-late');
    await settle();
    abandonOpening();
    await useStore.getState().loadSettings();
    settings.letGo({ projectFolder: '/shared/late', backupFolder: '/backups/late' } as never);
    await opening;
    const now = useStore.getState().settings;
    expect([now.projectFolder, now.backupFolder]).toEqual([null, '/backups/all']);
  });
});

describe('an opening overtaken by a later one', () => {
  it('does not close the later project when the one before both is let go late', async () => {
    backend([pkg('p-first', 'First'), pkg('p-second', 'Second')]);
    const shells = held<number>();
    vi.spyOn(ipc, 'sshCloseAll').mockReturnValueOnce(shells.answer).mockResolvedValue(0);
    const first = useStore.getState().openProject('p-first');
    await settle();
    await useStore.getState().openProject('p-second');
    expect(useStore.getState().meta?.id).toBe('p-second');
    shells.letGo(0);
    await first;
    expect(useStore.getState().meta?.id, 'the later project stays open').toBe('p-second');
    expect(told()).toBe('p-second');
  });

  it('leaves the later project open, and the backend told of the later one', async () => {
    backend([pkg('p-first', 'First'), pkg('p-second', 'Second')]);
    const read = held<ProjectPackage | null>();
    const load = vi.spyOn(ipc, 'loadProject');
    load.mockImplementation(async (id) => (id === 'p-first' ? read.answer : pkg('p-second', 'Second')));
    const first = useStore.getState().openProject('p-first');
    await settle();
    await useStore.getState().openProject('p-second');
    expect(useStore.getState().meta?.id).toBe('p-second');
    read.letGo(pkg('p-first', 'First'));
    await first;
    expect(useStore.getState().meta?.id, 'the first does not open over it').toBe('p-second');
    expect(told()).toBe('p-second');
  });

  it('does not tell the backend none is open over the later one', async () => {
    backend([pkg('p-first', 'First'), pkg('p-second', 'Second')]);
    const telling = held<void>();
    vi.mocked(setCurrentProject).mockImplementation((id) => (id === 'p-first' ? telling.answer : Promise.resolve()));
    const first = useStore.getState().openProject('p-first');
    await settle();
    await useStore.getState().openProject('p-second');
    telling.letGo();
    await first;
    expect(useStore.getState().meta?.id).toBe('p-second');
    expect(told()).toBe('p-second');
  });
});
