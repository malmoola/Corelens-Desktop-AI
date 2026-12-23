import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { useStore } from '../state/store';
import { FLUSH_MS, flushDiscoverEvents, reasonFor, startDiscoverRun, watchDiscoverRuns } from './discoverRun';
import { ipc, type CollectionEvent, type CollectionInput } from './ipc';

describe('reasonFor', () => {
  it('says a lost connection in its own words, not as a timeout or a bare code', () => {
    expect(reasonFor('connection')).toBe(t('discover.failure.connection'));
    expect(reasonFor('connection')).not.toBe(reasonFor('timeout'));
    expect(reasonFor('connection')).not.toContain('connection lost:');
    expect(reasonFor('connection')).not.toBe(t('discover.failure.other', { code: 'connection' }));
  });

  it('names every code the collector reports', () => {
    for (const code of ['auth', 'host_key', 'timeout', 'connection', 'unrecognised', 'sidecar', 'store', 'budget', 'unread']) {
      expect(reasonFor(code)).not.toBe(t('discover.failure.other', { code }));
    }
  });

  it('says a device out of time ran out of what Give up after allows, and that what it answered is kept', () => {
    expect(reasonFor('budget')).toContain('Give up after');
    expect(reasonFor('budget')).toContain('kept');
    expect(reasonFor('budget')).not.toBe(reasonFor('timeout'));
  });
});

/**
 * A run on the collector is followed from wherever it was started, its
 * devices are listed live, and its end is this run's and this project's only.
 */
describe('a collection run with no panel on the screen', () => {
  const meta = { id: 'p-a', name: 'Example A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
  const input = { projectId: 'p-a', targets: '192.0.2.1', port: 22, planOnly: false, lightOnly: false, keepDiagnostic: false } as CollectionInput;
  const topology = (devices: { address: string; hostname: string }[]) => ({ devices, notVisited: [], leftOut: null }) as never;

  let speak: (e: CollectionEvent) => void = () => undefined;
  let listeners = 0;
  /** The backend, with the window's one listener kept for the test to speak through. */
  function backend() {
    vi.spyOn(ipc, 'onCollectionEvent').mockImplementation(async (h) => {
      listeners += 1;
      speak = h;
      return () => undefined;
    });
    vi.spyOn(ipc, 'cancelCrawl').mockResolvedValue(undefined as never);
    vi.spyOn(ipc, 'cancelCollection').mockResolvedValue(undefined as never);
    vi.spyOn(ipc, 'cancelBackup').mockResolvedValue(undefined as never);
  }
  const device = (run: string, n: number, phase = 'connecting'): CollectionEvent => ({ kind: 'device', runId: run, deviceId: `dev-${n}`, host: `192.0.2.${n}`, phase });
  const step = (run: string, n: number, cmd: string): CollectionEvent => ({ kind: 'step', runId: run, deviceId: `dev-${n}`, stepId: cmd, cmd, status: 'ok', rows: 1, durationMs: 1, context: null });
  const done = (run: string, n: number, failure: string | null = null): CollectionEvent => ({ kind: 'deviceDone', runId: run, deviceId: `dev-${n}`, host: `192.0.2.${n}`, os: 'example_os', failure, commands: 1 });
  const finished = (run: string): CollectionEvent => ({ kind: 'finished', runId: run, devices: 1, failed: 0, cancelled: false });
  /** Lets the promises already settled run their continuations. */
  const settle = async () => {
    for (let i = 0; i < 5; i += 1) await Promise.resolve();
  };

  beforeEach(() => {
    backend();
    useStore.setState({ meta, dirty: false, discoverRun: null, discoverDevices: null, pendingCrawlResult: null });
  });
  afterEach(async () => {
    vi.useRealTimers();
    await useStore.getState().closeProject();
    vi.restoreAllMocks();
  });

  it('is heard to its end when nothing but the run itself asked to listen', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    // No panel has been on the screen: nothing has asked to listen.
    await startDiscoverRun(input, undefined);
    expect(listeners, 'the run started its own listener').toBe(1);
    expect(useStore.getState().discoverRun?.runId).toBe('col-1');
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    speak(device('col-1', 1));
    speak(done('col-1', 1));
    speak(finished('col-1'));
    await settle();
    expect(useStore.getState().discoverRun, 'a finished run is not left looking under way').toBeNull();
    expect(useStore.getState().pendingCrawlResult?.devices).toHaveLength(1);
  });

  it('is not replaced by a second start: the first is still followed to its end', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    // The backend refuses a second collection while one runs.
    vi.spyOn(ipc, 'startCollection').mockRejectedValue(new Error('a collection is already running'));
    await expect(startDiscoverRun(input, undefined)).rejects.toThrow();
    expect(useStore.getState().discoverRun?.runId, 'the first run is still the one noted').toBe('col-1');
    speak(finished('col-1'));
    await settle();
    expect(useStore.getState().pendingCrawlResult?.devices).toHaveLength(1);
    expect(useStore.getState().discoverRun).toBeNull();
  });

  it('hands its result to its own project only, and does not end a run begun since', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    let answer: (topo: never) => void = () => undefined;
    vi.spyOn(ipc, 'collectionTopology').mockImplementation(() => new Promise((resolve) => { answer = resolve as never; }) as never);
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    speak(finished('col-1'));
    // The topology is still being built when the project is left and another opened, with a run of its own.
    await useStore.getState().closeProject();
    useStore.setState({ meta: { ...meta, id: 'p-b', name: 'Example B' } });
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-2');
    await startDiscoverRun({ ...input, projectId: 'p-b' }, undefined);
    speak({ kind: 'started', runId: 'col-2', targets: 1 });
    answer(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await settle();
    expect(useStore.getState().pendingCrawlResult, "the first project's devices are not offered in the second").toBeNull();
    expect(useStore.getState().discoverRun?.runId, 'the run begun since is still under way').toBe('col-2');
  });

  it('lists its devices live, written to the store at most once in a tenth of a second', async () => {
    vi.useFakeTimers();
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 2 });
    expect(useStore.getState().discoverDevices).toMatchObject({ runId: 'col-1', ended: false });
    let writes = 0;
    const stop = useStore.subscribe(() => { writes += 1; });
    speak(device('col-1', 1));
    speak(device('col-1', 2));
    speak({ kind: 'planned', runId: 'col-1', deviceId: 'dev-1', steps: 3, skipped: 0 });
    for (let n = 0; n < 3; n += 1) speak(step('col-1', 1, `show thing ${n}`));
    speak(done('col-1', 2, 'auth'));
    expect(writes, 'nothing is written per event').toBe(0);
    expect(useStore.getState().discoverDevices?.rows.size).toBe(0);
    vi.advanceTimersByTime(FLUSH_MS);
    expect(writes, 'one write for the whole batch').toBe(1);
    const list = useStore.getState().discoverDevices!;
    expect(list.rows.get('dev-1')).toMatchObject({ address: '192.0.2.1', state: 'collecting', planned: 3, done: 3 });
    expect(list.rows.get('dev-2')).toMatchObject({ state: 'failed', failure: 'auth' });
    // The status line and the failures moved in the same write.
    expect(useStore.getState().discoverRun?.status).toBe(t('discover.collectingStep', { host: '192.0.2.1', cmd: 'show thing 2' }));
    expect(useStore.getState().discoverRun?.failures).toEqual([{ address: '192.0.2.2', reason: reasonFor('auth') }]);
    // A second batch inside the next tenth of a second is one more write.
    for (let n = 0; n < 50; n += 1) speak(step('col-1', 1, `show more ${n}`));
    vi.advanceTimersByTime(FLUSH_MS - 1);
    expect(writes).toBe(1);
    vi.advanceTimersByTime(1);
    expect(writes).toBe(2);
    stop();
  });

  it('follows a run started elsewhere in the window, and writes its end at once with each device named', async () => {
    void watchDiscoverRuns();
    await settle();
    // Started from the Collect view: no Discover run is noted.
    speak({ kind: 'started', runId: 'col-7', targets: 1 });
    speak(device('col-7', 1));
    speak(device('col-7', 2));
    speak(done('col-7', 1));
    speak(finished('col-7'));
    const list = useStore.getState().discoverDevices!;
    expect(list).toMatchObject({ runId: 'col-7', ended: true });
    expect(list.rows.get('dev-1')?.state).toBe('collected');
    expect(list.rows.get('dev-2')?.state, 'a device the run left part-way is not shown busy').toBe('skipped');
    expect(useStore.getState().pendingCrawlResult, 'only a Discover run is handed to the review').toBeNull();
  });

  it('starts a new list with each run, and keeps the one its own start made a moment before', async () => {
    void watchDiscoverRuns();
    await settle();
    speak({ kind: 'started', runId: 'col-7', targets: 1 });
    speak(device('col-7', 1));
    speak(finished('col-7'));
    expect(useStore.getState().discoverDevices).toMatchObject({ runId: 'col-7', ended: true });
    speak({ kind: 'started', runId: 'col-8', targets: 1 });
    expect(useStore.getState().discoverDevices).toMatchObject({ runId: 'col-8', ended: false });
    expect(useStore.getState().discoverDevices?.rows.size).toBe(0);
    // The start's answer names the run before the run's first event does.
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-9');
    await startDiscoverRun(input, undefined);
    const made = useStore.getState().discoverDevices;
    expect(made?.runId).toBe('col-9');
    speak({ kind: 'started', runId: 'col-9', targets: 1 });
    expect(useStore.getState().discoverDevices, 'the list the start made is the one kept').toBe(made);
  });

  it('names the rows from what the finished run read each device as', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    speak(device('col-1', 1));
    speak(done('col-1', 1));
    speak(finished('col-1'));
    await settle();
    expect(useStore.getState().discoverDevices?.rows.get('dev-1')?.name).toBe('core-example-1');
  });

  it('ignores a run that starts with no project open, and events of a run it is not following', async () => {
    void watchDiscoverRuns();
    await settle();
    useStore.setState({ meta: null });
    speak({ kind: 'started', runId: 'col-9', targets: 1 });
    expect(useStore.getState().discoverDevices).toBeNull();
    useStore.setState({ meta });
    speak(device('col-9', 1));
    speak(finished('col-9'));
    expect(useStore.getState().discoverDevices).toBeNull();
  });

  it("drops what was heard and not yet written when the project is left: the next project's list has none of it", async () => {
    vi.useFakeTimers();
    void watchDiscoverRuns();
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    speak(device('col-1', 1));
    await useStore.getState().closeProject();
    useStore.setState({ meta: { ...meta, id: 'p-b' } });
    speak({ kind: 'started', runId: 'col-2', targets: 1 });
    vi.advanceTimersByTime(FLUSH_MS);
    flushDiscoverEvents();
    expect(useStore.getState().discoverDevices).toMatchObject({ runId: 'col-2' });
    expect(useStore.getState().discoverDevices?.rows.size).toBe(0);
  });
});
