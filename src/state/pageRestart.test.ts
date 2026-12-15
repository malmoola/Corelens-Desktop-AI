/**
 * A page that starts in a window that already had a project open opens it
 * again, stops what the page before left running, and says both.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('../lib/ipc', async (original) => ({
  ...(await original<typeof import('../lib/ipc')>()),
  projectOpenInBackend: vi.fn(),
  setCurrentProject: vi.fn(async () => undefined),
}));

/** The window's storage, which this test environment does not have. */
if (typeof globalThis.localStorage === 'undefined') {
  const kept = new Map<string, string>();
  globalThis.localStorage = {
    getItem: (k: string) => kept.get(k) ?? null,
    setItem: (k: string, v: string) => void kept.set(k, v),
    removeItem: (k: string) => void kept.delete(k),
    clear: () => kept.clear(),
    key: (i: number) => [...kept.keys()][i] ?? null,
    get length() {
      return kept.size;
    },
  } as Storage;
}

import { ipc, projectOpenInBackend, setCurrentProject, type JobSnapshot } from '../lib/ipc';
import { ANSWER_MS, reopenAfterRestart, restartMessage } from './pageRestart';
import { useStore } from './store';

const meta = { id: 'p-restart', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const job = (id: number, state: JobSnapshot['state']): JobSnapshot => ({ id, kind: 'crawl', state, phase: '', done: 1, total: 4, startedMs: 1 });
const real = { openProject: useStore.getState().openProject, refreshProjects: useStore.getState().refreshProjects };

/** The backend as the page before left it. */
function backend(left: { project: string | null; monitoring?: boolean; jobs?: JobSnapshot[]; shells?: number }) {
  vi.mocked(projectOpenInBackend).mockResolvedValue(left.project);
  const calls: string[] = [];
  vi.spyOn(ipc, 'sessionStatus').mockResolvedValue({ sessionId: null, projectId: null, state: left.monitoring ? 'running' : 'stopped', probeCount: 0 });
  vi.spyOn(ipc, 'listJobs').mockResolvedValue(left.jobs ?? []);
  vi.spyOn(ipc, 'stopValidation').mockImplementation(async () => {
    calls.push('stopValidation');
    return { sessionId: null, projectId: null, state: 'stopped', probeCount: 0 };
  });
  vi.spyOn(ipc, 'sshCloseAll').mockImplementation(async () => {
    calls.push('sshCloseAll');
    return left.shells ?? 0;
  });
  vi.spyOn(ipc, 'closeDockWindows').mockImplementation(async () => void calls.push('closeDockWindows'));
  useStore.setState({ refreshProjects: async () => void calls.push('refreshProjects') });
  return calls;
}

/** An opening that succeeds, with or without unsaved work to offer. */
function opens(calls: string[], recovery: { savedAt: number } | null = null, says: string | null = null) {
  useStore.setState({
    openProject: async (id: string) => {
      calls.push(`openProject ${id}`);
      useStore.setState({ meta: { ...meta, id }, recovery, ...(says ? { statusMessage: says } : {}) });
    },
  });
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.mocked(projectOpenInBackend).mockReset();
  vi.mocked(setCurrentProject).mockClear();
  useStore.setState({ ...real, meta: null, recovery: null, statusMessage: null });
  localStorage.clear();
});

describe('the status line of a project opened again', () => {
  it('says the page started again and the project is as last saved', () => {
    const said = restartMessage({ monitoring: false, jobs: 0, shells: 0 }, false);
    expect(said).toMatch(/page stopped and was started again/);
    expect(said).toMatch(/opened again as it was last saved/);
    expect(said).not.toMatch(/Restore it|stopped:/);
  });

  it('points at the offer when unsaved work was kept', () => {
    expect(restartMessage({ monitoring: false, jobs: 0, shells: 0 }, true)).toMatch(/Restore it/);
  });

  it('names what was stopped, each by its count', () => {
    expect(restartMessage({ monitoring: true, jobs: 1, shells: 2 }, false)).toMatch(/stopped: monitoring, 1 job, 2 terminal sessions\./);
    expect(restartMessage({ monitoring: false, jobs: 3, shells: 1 }, false)).toMatch(/stopped: 3 jobs, 1 terminal session\./);
  });
});

describe('a page that starts', () => {
  it('stays on the start screen when the backend has no project open', async () => {
    const calls = backend({ project: null });
    opens(calls);
    const found = vi.fn();
    expect(await reopenAfterRestart(found)).toBe(false);
    expect(found).not.toHaveBeenCalled();
    expect(calls, 'a first start touches nothing').toEqual([]);
    expect(useStore.getState().meta).toBeNull();
    expect(useStore.getState().statusMessage).toBeNull();
  });

  it('stays there when the backend cannot be asked', async () => {
    const calls = backend({ project: null });
    vi.mocked(projectOpenInBackend).mockRejectedValue(new Error('no such command'));
    expect(await reopenAfterRestart()).toBe(false);
    expect(calls).toEqual([]);
  });

  it('goes on to the start screen when the backend never answers', async () => {
    const calls = backend({ project: null });
    vi.mocked(projectOpenInBackend).mockReturnValue(new Promise(() => undefined));
    vi.useFakeTimers();
    try {
      const reopened = reopenAfterRestart();
      await vi.advanceTimersByTimeAsync(ANSWER_MS);
      expect(await reopened).toBe(false);
      expect(vi.getTimerCount(), 'nothing left waiting').toBe(0);
    } finally {
      vi.useRealTimers();
    }
    expect(calls).toEqual([]);
  });

  it('leaves no timer behind once the backend has answered', async () => {
    backend({ project: null });
    vi.useFakeTimers();
    try {
      expect(await reopenAfterRestart()).toBe(false);
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });

  it('opens the project the window had open and says the page started again', async () => {
    const calls = backend({ project: 'p-restart' });
    opens(calls);
    const found = vi.fn(() => void calls.push('found'));
    expect(await reopenAfterRestart(found)).toBe(true);
    expect(useStore.getState().meta?.id).toBe('p-restart');
    // Said before the opening begins, which is what keeps the start screen away.
    expect(calls.indexOf('found')).toBeLessThan(calls.indexOf('openProject p-restart'));
    expect(calls.indexOf('refreshProjects')).toBeLessThan(calls.indexOf('openProject p-restart'));
    expect(calls, 'monitoring that was not running is not stopped').not.toContain('stopValidation');
    expect(useStore.getState().statusMessage).toBe(restartMessage({ monitoring: false, jobs: 0, shells: 0 }, false));
  });

  it('stops what the page before left running, and counts it', async () => {
    const calls = backend({ project: 'p-restart', monitoring: true, jobs: [job(1, 'running'), job(2, 'running'), job(3, 'stopping')], shells: 2 });
    opens(calls, { savedAt: 9 });
    expect(await reopenAfterRestart()).toBe(true);
    for (const stopped of ['stopValidation', 'sshCloseAll', 'closeDockWindows']) {
      expect(calls.indexOf(stopped), stopped).toBeGreaterThanOrEqual(0);
      expect(calls.indexOf(stopped), `${stopped} before the project opens`).toBeLessThan(calls.indexOf('openProject p-restart'));
    }
    expect(useStore.getState().statusMessage).toBe(restartMessage({ monitoring: true, jobs: 2, shells: 2 }, true));
  });

  it('keeps in front what the opening itself had to say', async () => {
    const calls = backend({ project: 'p-restart' });
    opens(calls, null, 'Opened the shared copy.');
    await reopenAfterRestart();
    expect(useStore.getState().statusMessage).toBe(`Opened the shared copy. ${restartMessage({ monitoring: false, jobs: 0, shells: 0 }, false)}`);
  });

  it('is left on the start screen, with the reason, when the project is gone', async () => {
    const calls = backend({ project: 'p-restart' });
    useStore.setState({
      openProject: async () => {
        calls.push('openProject');
        useStore.setState({ statusMessage: 'That project could not be found in local storage.' });
      },
    });
    expect(await reopenAfterRestart()).toBe(false);
    expect(useStore.getState().meta).toBeNull();
    expect(useStore.getState().statusMessage).toMatch(/could not be found/);
  });

  it('tells the backend no project is open when the opening fails', async () => {
    backend({ project: 'p-restart' });
    useStore.setState({
      openProject: async () => {
        throw new Error('the database is locked');
      },
    });
    expect(await reopenAfterRestart()).toBe(false);
    expect(vi.mocked(setCurrentProject)).toHaveBeenCalledWith(null);
    expect(useStore.getState().statusMessage).toMatch(/could not be opened again: the database is locked/);
  });
});

describe('a page that starts again soon after it reopened a project', () => {
  it('does not open that project a second time, so a project whose drawing ends the page cannot keep it starting over', async () => {
    localStorage.clear();
    const calls = backend({ project: 'p-restart' });
    opens(calls);
    expect(await reopenAfterRestart()).toBe(true);
    useStore.setState({ meta: null });
    const again = backend({ project: 'p-restart' });
    opens(again);
    expect(await reopenAfterRestart()).toBe(false);
    expect(again).not.toContain('openProject p-restart');
    expect(setCurrentProject).toHaveBeenCalledWith(null);
    expect(useStore.getState().statusMessage).toMatch(/not opened again/);
    localStorage.clear();
  });
});
