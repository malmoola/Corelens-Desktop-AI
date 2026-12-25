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
import { keepPageNote, takePageNote, type PageNote } from '../lib/pageNote';
import { AGAIN_MS, ANSWER_MS, OPENING_MS, reopenAfterRestart, restartMessage, STEP_MS } from './pageRestart';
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
  useStore.setState({ ...real, meta: null, recovery: null, statusMessage: null, copyQuestion: null });
  localStorage.clear();
});

/** An answer that never comes. */
const never = <T>(): Promise<T> => new Promise<T>(() => undefined);

/** What `started` has come to once `ms` have passed on the test's clock. */
async function after<T>(started: Promise<T>, ms: number): Promise<T | 'still waiting'> {
  let out: T | 'still waiting' = 'still waiting';
  void started.then((v) => {
    out = v;
  });
  await vi.advanceTimersByTimeAsync(ms);
  return out;
}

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

describe('a backend that stops answering while the project is opened again', () => {
  const asks = ['sessionStatus', 'listJobs', 'stopValidation', 'sshCloseAll', 'closeDockWindows'] as const;

  it.each(asks)('opens the project all the same when %s never answers', async (ask) => {
    const calls = backend({ project: 'p-restart', monitoring: true, shells: 1 });
    vi.spyOn(ipc, ask).mockReturnValue(never() as never);
    opens(calls);
    vi.useFakeTimers();
    try {
      expect(await after(reopenAfterRestart(), 2 * STEP_MS)).toBe(true);
      expect(vi.getTimerCount(), 'nothing left waiting').toBe(0);
    } finally {
      vi.useRealTimers();
    }
    expect(useStore.getState().meta?.id).toBe('p-restart');
    expect(useStore.getState().statusMessage).toMatch(/opened again as it was last saved/);
  });

  it('opens the project all the same when the list of projects never comes', async () => {
    const calls = backend({ project: 'p-restart' });
    useStore.setState({ refreshProjects: () => never() });
    opens(calls);
    vi.useFakeTimers();
    try {
      expect(await after(reopenAfterRestart(), 2 * STEP_MS)).toBe(true);
    } finally {
      vi.useRealTimers();
    }
    expect(useStore.getState().meta?.id).toBe('p-restart');
  });

  it('gives the opening up at its limit, leaves the start screen and says what happened and what was kept', async () => {
    const calls = backend({ project: 'p-restart' });
    useStore.setState({
      openProject: (id: string) => {
        calls.push(`openProject ${id}`);
        return never();
      },
    });
    vi.useFakeTimers();
    try {
      const reopening = reopenAfterRestart();
      expect(await after(reopening, OPENING_MS - 1000), 'not before the limit').toBe('still waiting');
      expect(await after(reopening, 1000 + STEP_MS)).toBe(false);
      expect(vi.getTimerCount(), 'nothing left waiting').toBe(0);
    } finally {
      vi.useRealTimers();
    }
    expect(calls).toContain('openProject p-restart');
    expect(useStore.getState().meta).toBeNull();
    expect(setCurrentProject, 'the backend is told no project is open here').toHaveBeenCalledWith(null);
    const said = useStore.getState().statusMessage ?? '';
    expect(said).toMatch(new RegExp(`did not open again within ${OPENING_MS / 1000} seconds`));
    expect(said).toMatch(/as it was last saved/);
    expect(said).toMatch(/offered back/);
  });

  it('still leaves the start screen when the backend does not answer that either', async () => {
    backend({ project: 'p-restart' });
    useStore.setState({ openProject: () => never() });
    vi.mocked(setCurrentProject).mockReturnValue(never());
    vi.useFakeTimers();
    try {
      expect(await after(reopenAfterRestart(), OPENING_MS + 2 * STEP_MS)).toBe(false);
    } finally {
      vi.useRealTimers();
      vi.mocked(setCurrentProject).mockImplementation(async () => undefined);
    }
    expect(useStore.getState().statusMessage).toMatch(/did not open again within/);
  });

  it('does not count the time a question to the person is on screen', async () => {
    backend({ project: 'p-restart' });
    useStore.setState({
      openProject: () => {
        useStore.setState({ copyQuestion: { id: 'p-restart', name: 'Site A', localAt: 2, sharedAt: 3, by: null } });
        return never();
      },
    });
    vi.useFakeTimers();
    try {
      const reopening = reopenAfterRestart();
      expect(await after(reopening, 3 * OPENING_MS), 'for as long as the question is asked').toBe('still waiting');
      useStore.setState({ copyQuestion: null });
      expect(await after(reopening, OPENING_MS + STEP_MS), 'and its limit once it is answered').toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('says the page started again once the project is open, whatever the opening still waits for', async () => {
    backend({ project: 'p-restart', shells: 2 });
    useStore.setState({
      openProject: (id: string) => {
        useStore.setState({ meta: { ...meta, id } });
        return never();
      },
    });
    vi.useFakeTimers();
    try {
      expect(await after(reopenAfterRestart(), 3 * STEP_MS)).toBe(true);
      expect(vi.getTimerCount(), 'nothing left waiting').toBe(0);
    } finally {
      vi.useRealTimers();
    }
    expect(useStore.getState().meta?.id).toBe('p-restart');
    expect(useStore.getState().statusMessage).toBe(restartMessage({ monitoring: false, jobs: 0, shells: 2 }, false));
  });

  it('points at the unsaved work when the opening offers it only after the status line was written', async () => {
    backend({ project: 'p-restart', shells: 1 });
    let finish: () => void = () => undefined;
    useStore.setState({
      openProject: (id: string) => {
        // Drawn, with the event list and the undo history still to come;
        // the offer of the unsaved work follows those.
        useStore.setState({ meta: { ...meta, id } });
        return new Promise<void>((resolve) => {
          finish = () => {
            useStore.setState({ recovery: { savedAt: 9 } });
            resolve();
          };
        });
      },
    });
    vi.useFakeTimers();
    try {
      expect(await after(reopenAfterRestart(), 3 * STEP_MS)).toBe(true);
      expect(useStore.getState().statusMessage).toBe(restartMessage({ monitoring: false, jobs: 0, shells: 1 }, false));
      finish();
      await vi.advanceTimersByTimeAsync(0);
    } finally {
      vi.useRealTimers();
    }
    expect(useStore.getState().statusMessage, 'the line names the offer once there is one').toBe(restartMessage({ monitoring: false, jobs: 0, shells: 1 }, true));
  });

  it('leaves the status line alone when it has moved on by the time the offer is made', async () => {
    backend({ project: 'p-restart' });
    let finish: () => void = () => undefined;
    useStore.setState({
      openProject: (id: string) => {
        useStore.setState({ meta: { ...meta, id } });
        return new Promise<void>((resolve) => {
          finish = () => {
            useStore.setState({ recovery: { savedAt: 9 } });
            resolve();
          };
        });
      },
    });
    vi.useFakeTimers();
    try {
      expect(await after(reopenAfterRestart(), 3 * STEP_MS)).toBe(true);
      useStore.getState().setStatusMessage('Saved.');
      finish();
      await vi.advanceTimersByTimeAsync(0);
    } finally {
      vi.useRealTimers();
    }
    expect(useStore.getState().statusMessage).toBe('Saved.');
  });

  it('gives what the person chose its own limit, counted from the answer', async () => {
    const calls = backend({ project: 'p-restart' });
    const SLOW_MS = OPENING_MS - 5000;
    useStore.setState({
      openProject: async (id: string) => {
        calls.push(`openProject ${id}`);
        // The two copies are read slowly, then the person is asked.
        await new Promise((r) => setTimeout(r, SLOW_MS));
        useStore.setState({ copyQuestion: { id, name: 'Site A', localAt: 2, sharedAt: 3, by: null } });
        await new Promise<void>((resolve) => {
          const look = () => (useStore.getState().copyQuestion ? setTimeout(look, 100) : resolve());
          look();
        });
        // What was chosen is carried out, slowly again.
        await new Promise((r) => setTimeout(r, SLOW_MS));
        useStore.setState({ meta: { ...meta, id } });
      },
    });
    vi.useFakeTimers();
    try {
      const reopening = reopenAfterRestart();
      expect(await after(reopening, SLOW_MS + 60_000), 'asked, and waited for').toBe('still waiting');
      useStore.setState({ copyQuestion: null });
      expect(await after(reopening, SLOW_MS + 1000), 'not given up moments after the answer').toBe(true);
    } finally {
      vi.useRealTimers();
    }
    expect(useStore.getState().meta?.id).toBe('p-restart');
    expect(useStore.getState().statusMessage).toMatch(/opened again as it was last saved/);
  });

  it('says what was kept when the opening fails', async () => {
    backend({ project: 'p-restart' });
    useStore.setState({
      openProject: async () => {
        throw new Error('the database is locked');
      },
    });
    expect(await reopenAfterRestart()).toBe(false);
    const said = useStore.getState().statusMessage ?? '';
    expect(said).toMatch(/could not be opened again: the database is locked\. It is as it was last saved/);
    expect(said).toMatch(/offered back/);
  });
});

describe('the mark of a project opened again', () => {
  it('does not strand the window when the backend never takes the word that no project is open', async () => {
    localStorage.clear();
    const calls = backend({ project: 'p-restart' });
    opens(calls);
    expect(await reopenAfterRestart()).toBe(true);
    useStore.setState({ meta: null });
    vi.mocked(setCurrentProject).mockReturnValue(never());
    vi.useFakeTimers();
    try {
      expect(await after(reopenAfterRestart(), STEP_MS)).toBe(false);
    } finally {
      vi.useRealTimers();
      vi.mocked(setCurrentProject).mockImplementation(async () => undefined);
    }
    expect(useStore.getState().statusMessage).toMatch(/not opened again/);
  });

  it('holds a third start in a row to the start screen without a word of its own, and opens the project by hand after', async () => {
    localStorage.clear();
    const first = backend({ project: 'p-restart' });
    opens(first);
    expect(await reopenAfterRestart(), 'the first start opens it again').toBe(true);
    useStore.setState({ meta: null, statusMessage: null });
    const second = backend({ project: 'p-restart' });
    opens(second);
    expect(await reopenAfterRestart(), 'the second, within the minute, does not').toBe(false);
    expect(second).not.toContain('openProject p-restart');
    // The backend was told no project is open, so the third start finds none.
    useStore.setState({ statusMessage: null });
    const third = backend({ project: null });
    opens(third);
    expect(await reopenAfterRestart()).toBe(false);
    expect(third).toEqual([]);
    // Opened by hand from the list, and the page goes once more: that is a
    // first ending again, and the project is opened again.
    const fourth = backend({ project: 'p-restart' });
    opens(fourth);
    expect(await reopenAfterRestart(), 'a later ending opens it again').toBe(true);
  });

  it('goes with a project closed by hand, so opening it again and losing the page is a first ending', async () => {
    localStorage.clear();
    const calls = backend({ project: 'p-restart' });
    opens(calls);
    expect(await reopenAfterRestart()).toBe(true);
    vi.spyOn(ipc, 'releaseProjectLock').mockResolvedValue();
    await useStore.getState().closeProject();
    expect(useStore.getState().meta).toBeNull();
    const again = backend({ project: 'p-restart' });
    opens(again);
    expect(await reopenAfterRestart(), 'not held back by the mark of the reopening before').toBe(true);
    expect(again).toContain('openProject p-restart');
  });

  it('is forgotten by a start with no project open, so a mark left by an earlier run holds nothing back', async () => {
    localStorage.clear();
    const calls = backend({ project: 'p-restart' });
    opens(calls);
    expect(await reopenAfterRestart()).toBe(true);
    // The application is closed without the page saying so, and started
    // again: a start with no project open.
    useStore.setState({ meta: null, statusMessage: null });
    backend({ project: null });
    expect(await reopenAfterRestart()).toBe(false);
    // The project is opened by hand, and the page goes: all within the minute.
    const again = backend({ project: 'p-restart' });
    opens(again);
    expect(await reopenAfterRestart(), `within ${AGAIN_MS} ms of the mark`).toBe(true);
    expect(again).toContain('openProject p-restart');
  });
});

describe('what the page that ended had noted about itself', () => {
  // One reading of the clock: read for each, a millisecond could pass
  // between two and take a second off what lies between them.
  const now = Date.now();
  const left = {
    at: now - 3000,
    started: now - 1_343_000,
    devices: 150,
    links: 190,
    pages: 2,
    inFront: 152,
    monitoring: true,
    jobs: 0,
    shells: 1,
    heapMb: null,
    lastAction: 'page-switch',
    lastActionAt: now - 15_000,
  };

  it('is handed to the log by the page that starts after it, once, and not waited for', async () => {
    localStorage.clear();
    keepPageNote(left);
    const said: PageNote[] = [];
    // The log never answers: the project opens all the same.
    vi.spyOn(ipc, 'logPageNote').mockImplementation((note) => {
      said.push(note);
      return new Promise<void>(() => undefined);
    });
    const calls = backend({ project: 'p-restart' });
    opens(calls);
    expect(await reopenAfterRestart()).toBe(true);
    expect(said).toHaveLength(1);
    expect(said[0]).toMatchObject({ devices: 150, links: 190, pages: 2, inFront: 152, monitoring: true, shells: 1, lastAction: 'page-switch', heapMb: null });
    expect(said[0]!.upSeconds).toBe(1340);
    expect(said[0]!.lastActionSeconds).toBe(12);
    // A page that ends again before it has written a note of its own hands
    // over nothing: the first note is not said twice.
    useStore.setState({ meta: null, statusMessage: null });
    localStorage.removeItem('corelens.pageRestart.lastReopen');
    expect(await reopenAfterRestart()).toBe(true);
    expect(said).toHaveLength(1);
  });

  it('is handed over when the project is then held back or cannot be opened: the page ended all the same', async () => {
    localStorage.clear();
    const said = vi.spyOn(ipc, 'logPageNote').mockResolvedValue();
    const calls = backend({ project: 'p-restart' });
    opens(calls);
    expect(await reopenAfterRestart()).toBe(true);
    // The page goes again within the minute, with a note of its own.
    useStore.setState({ meta: null, statusMessage: null });
    keepPageNote(left);
    expect(await reopenAfterRestart(), 'held back').toBe(false);
    expect(said).toHaveBeenCalledTimes(1);
  });

  it('is dropped by a start with no project open: nothing ended in the middle of work', async () => {
    localStorage.clear();
    keepPageNote(left);
    const said = vi.spyOn(ipc, 'logPageNote').mockResolvedValue();
    backend({ project: null });
    expect(await reopenAfterRestart()).toBe(false);
    expect(said).not.toHaveBeenCalled();
    expect(takePageNote()).toBeNull();
  });
});
