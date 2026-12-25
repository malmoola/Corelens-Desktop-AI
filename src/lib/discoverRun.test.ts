import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { useStore } from '../state/store';
import { crawlStatus } from './crawlRun';
import { runName } from './runName';
import { FLUSH_MS, failureCode, flushDiscoverEvents, lastSaid, reasonFor, startDiscoverRun, stopDiscoverRun, watchDiscoverRuns } from './discoverRun';
import { ipc, type CollectionEvent, type CollectionInput } from './ipc';

describe('reasonFor', () => {
  it('says a lost connection in its own words, not as a timeout or a bare code', () => {
    expect(reasonFor('connection')).toBe(t('discover.failure.connection'));
    expect(reasonFor('connection')).not.toBe(reasonFor('timeout'));
    expect(reasonFor('connection')).not.toContain('connection lost:');
    expect(reasonFor('connection')).not.toBe(t('discover.failure.other', { code: 'connection' }));
  });

  it('names every code the collector reports', () => {
    for (const code of ['auth', 'host_key', 'timeout', 'connection', 'unrecognised', 'engine', 'store', 'budget', 'unread', 'no_answer', 'name_unknown', 'connection_refused', 'login_timeout', 'no_prompt', 'error', 'stopped']) {
      expect(reasonFor(code)).not.toBe(t('discover.failure.other', { code }));
    }
  });

  it('says what stopped a session that never opened, and keeps a command timing out for a command', () => {
    // A port nobody answered on was told as a command that timed out.
    expect(reasonFor('no_answer')).toBe('nothing answered on its login port');
    expect(reasonFor('connection_refused')).toBe('its login port refused the connection');
    expect(reasonFor('login_timeout')).toBe('the login was not completed in time');
    expect(reasonFor('no_prompt')).toBe('it took the login and showed no prompt in time');
    expect(reasonFor('timeout')).toBe('a command timed out and the session closed');
    expect(reasonFor('name_unknown')).toBe('no address was found for its name');
    const said = ['no_answer', 'name_unknown', 'connection_refused', 'login_timeout', 'no_prompt', 'timeout', 'error'].map(reasonFor);
    expect(new Set(said).size).toBe(said.length);
    for (const reason of said) expect(reason).not.toMatch(/^failed:/);
  });

  it('adds what the log says last only for a device that answered', () => {
    const log = ['opening the session', 'the device asked for a second password', 'SNMP was not tried: this run has no SNMP login'];
    for (const code of ['no_answer', 'name_unknown', 'connection_refused']) expect(lastSaid(code, log)).toBeNull();
    expect(lastSaid('auth', log)).toBe('the device asked for a second password');
    expect(lastSaid('auth', ['SNMP was not tried: this run has no SNMP login', ' '])).toBeNull();
  });

  it('reads the word an earlier version recorded for the session engine giving out as that failure still', () => {
    expect(reasonFor('sidecar')).toBe(reasonFor('engine'));
    expect(reasonFor('sidecar')).toBe(t('discover.failure.engine'));
    // Shown bare, a kept run's word is today's; every other code is as it was.
    expect(failureCode('sidecar')).toBe('engine');
    for (const code of ['engine', 'auth', 'timeout', 'something new']) expect(failureCode(code)).toBe(code);
    expect(reasonFor('something new')).toBe(t('discover.failure.other', { code: 'something new' }));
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
  const topology = (devices: { address: string; hostname: string; incomplete?: { reason: string; notRead: string[] } }[]) => ({ devices, notVisited: [], leftOut: null }) as never;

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

  it('counts the devices that were read apart from the addresses that failed', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await startDiscoverRun(input, undefined);
    const started = useStore.getState().discoverRun!.startedMs!;
    speak({ kind: 'started', runId: 'col-1', targets: 5 });
    for (let n = 1; n <= 5; n += 1) speak(device('col-1', n));
    speak(done('col-1', 1));
    for (let n = 2; n <= 5; n += 1) speak(done('col-1', n, 'timeout'));
    // The run counts every address it tried, the ones that failed among them.
    speak({ kind: 'finished', runId: 'col-1', devices: 5, failed: 4, cancelled: false });
    await settle();
    const label = useStore.getState().pendingCrawlResult?.label ?? '';
    expect(label).toBe(t('discover.collected', { devices: t('plural.device', { count: 1 }), failed: 4, run: runName(started) }));
    expect(label).toContain('Collected 1 device, 4 failed');
    // The run is named by when it started, as the timeline lists it, not by its id.
    expect(label).not.toContain('col-1');
  });

  it('does not count another address of a device it read as a device that failed', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 3 });
    for (let n = 1; n <= 3; n += 1) speak(device('col-1', n));
    // Dialled before the device they are on, or not, had been read.
    speak(done('col-1', 2, 'no_answer'));
    speak(done('col-1', 3, 'no_answer'));
    speak(done('col-1', 1));
    speak({ kind: 'finished', runId: 'col-1', devices: 2, failed: 1, cancelled: false, others: [{ deviceId: 'dev-2', host: '192.0.2.2', of: 'core-example-1' }] });
    await settle();
    const result = useStore.getState().pendingCrawlResult;
    expect(result?.label).toContain('Collected 1 device, 1 failed');
    expect(result?.failures?.map((f) => f.address)).toEqual(['192.0.2.3']);
    const rows = useStore.getState().discoverDevices!.rows;
    expect(rows.get('dev-2')).toMatchObject({ state: 'another', anotherOf: 'core-example-1', failure: undefined });
    expect(rows.get('dev-3')).toMatchObject({ state: 'failed', failure: 'no_answer' });
  });

  it('says it is stopping from the press, and leaves nothing of the run before where the start is stopped', async () => {
    // An earlier run's devices are still listed.
    speak({ kind: 'started', runId: 'col-0', targets: 1 });
    speak(device('col-0', 1));
    speak(done('col-0', 1));
    flushDiscoverEvents();
    expect(useStore.getState().discoverDevices?.runId).toBe('col-0');
    // The backend is kept waiting, and answers only once Stop has reached it.
    let refuse: (e: Error) => void = () => undefined;
    vi.spyOn(ipc, 'startCollection').mockImplementation(() => new Promise((_, no) => { refuse = no; }));
    const start = startDiscoverRun(input, undefined);
    const refused = expect(start).rejects.toThrow('stopped before it began');
    await settle();
    expect(useStore.getState().discoverRun?.status).toBe(t('discover.starting'));
    expect(useStore.getState().discoverDevices, 'the list of the run before').toBeNull();
    stopDiscoverRun();
    expect(useStore.getState().discoverRun).toMatchObject({ stopping: true, status: t('discover.stopping') });
    expect(ipc.cancelCollection).toHaveBeenCalledTimes(1);
    refuse(new Error('The discovery was stopped before it began.'));
    // As the form writes it from the run.
    crawlStatus.set(t('discover.stopping'));
    await refused;
    expect(useStore.getState().discoverRun).toBeNull();
    expect(useStore.getState().discoverDevices).toBeNull();
    expect(crawlStatus.get(), 'the form is not left saying that it is stopping').toBeNull();
  });

  it('stops a run that Stop was pressed for before there was one to stop', async () => {
    let begin: (id: string) => void = () => undefined;
    vi.spyOn(ipc, 'startCollection').mockImplementation(() => new Promise((yes) => { begin = yes; }));
    const start = startDiscoverRun(input, undefined);
    await settle();
    stopDiscoverRun();
    expect(ipc.cancelCollection).toHaveBeenCalledTimes(1);
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    expect(ipc.cancelCollection, 'the run that came of the start is stopped as it begins').toHaveBeenCalledTimes(2);
    begin('col-1');
    await start;
    // What the devices still say does not write over that it is stopping.
    speak(device('col-1', 1));
    flushDiscoverEvents();
    expect(useStore.getState().discoverRun).toMatchObject({ runId: 'col-1', stopping: true, status: t('discover.stopping') });
  });

  it('counts the replies nothing was read from, and each device keeps its commands', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 2 });
    for (const n of [1, 2]) speak(device('col-1', n));
    speak({ ...done('col-1', 1), unread: ['show made up routes', 'show made up peers'] } as CollectionEvent);
    speak({ ...done('col-1', 2), unread: ['show made up routes'] } as CollectionEvent);
    speak(finished('col-1'));
    await settle();
    expect(useStore.getState().pendingCrawlResult?.label).toContain('3 replies could not be read');
    expect(useStore.getState().discoverDevices?.rows.get('dev-1')?.unread).toEqual(['show made up routes', 'show made up peers']);
  });

  it('names the run by when it began as it is kept, and dates its result by when it ended as it is kept', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await startDiscoverRun(input, undefined);
    // The run was written down a little before this window heard of it,
    // and in another second: its name is the kept one, which the run
    // timeline lists it by.
    const began = Date.UTC(2031, 0, 2, 3, 4, 5);
    speak({ kind: 'started', runId: 'col-1', targets: 1, startedMs: began });
    expect(useStore.getState().discoverRun).toMatchObject({ runId: 'col-1', startedMs: began });
    speak(device('col-1', 1));
    speak(done('col-1', 1));
    speak({ kind: 'finished', runId: 'col-1', devices: 1, failed: 0, cancelled: false, finishedMs: began + 61_000 });
    await settle();
    const result = useStore.getState().pendingCrawlResult;
    expect(result?.label).toBe(t('discover.collected', { devices: t('plural.device', { count: 1 }), failed: 0, run: runName(began) }));
    // The same time the kept run's result carries when it is opened again:
    // applied twice, it is one reading and not a second one.
    expect(result?.readAt).toBe(began + 61_000);
  });

  it('says the result is being built once the last device has ended, not that a device is still being collected', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    let answer: (topo: never) => void = () => undefined;
    vi.spyOn(ipc, 'collectionTopology').mockImplementation(() => new Promise((resolve) => { answer = resolve as never; }) as never);
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    speak(device('col-1', 1));
    speak(step('col-1', 1, 'show running-config'));
    speak(done('col-1', 1));
    speak(finished('col-1'));
    await settle();
    // The topology is still being built: the run is not over for the page yet.
    expect(useStore.getState().discoverRun?.status).toBe(t('discover.building'));
    expect(useStore.getState().discoverRun?.status).not.toContain('192.0.2.1');
    answer(topology([{ address: '192.0.2.1', hostname: 'core-example-1' }]));
    await settle();
    expect(useStore.getState().discoverRun).toBeNull();
  });

  it('keeps what a stopped run had read: its devices are handed to the review as read in part, and are no failures', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    const partial = [{ address: '192.0.2.1', hostname: 'core-example-1', incomplete: { reason: 'stopped', notRead: ['routes'] } }];
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology(partial));
    await startDiscoverRun(input, undefined);
    const started = useStore.getState().discoverRun!.startedMs!;
    speak({ kind: 'started', runId: 'col-1', targets: 2 });
    speak(device('col-1', 1));
    speak(step('col-1', 1, 'show version'));
    speak(device('col-1', 2));
    speak(done('col-1', 1, 'stopped'));
    speak(done('col-1', 2, 'stopped'));
    speak({ kind: 'finished', runId: 'col-1', devices: 2, failed: 0, stopped: 2, cancelled: true });
    await settle();
    const result = useStore.getState().pendingCrawlResult;
    expect(result?.devices).toHaveLength(1);
    expect(result?.failures, 'a device the run was stopped on did not fail').toEqual([]);
    expect(result?.cancelled).toBe(true);
    expect(result?.label).toBe(t('discover.stopped', { devices: t('plural.device', { count: 0 }), partial: 2, failed: 0, run: runName(started) }));
    const rows = useStore.getState().discoverDevices!.rows;
    expect(rows.get('dev-1')).toMatchObject({ state: 'skipped', failure: 'stopped', done: 1 });
  });

  it('says why a run stopped before any device had answered has nothing to draw, lists no failure for it, and hands it on as stopped', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    const why = 'That run was stopped before any device had answered, so there is nothing to draw.';
    vi.spyOn(ipc, 'collectionTopology').mockRejectedValue(new Error(why));
    await startDiscoverRun(input, undefined);
    speak({ kind: 'started', runId: 'col-1', targets: 1 });
    speak(device('col-1', 1));
    speak(done('col-1', 1, 'stopped'));
    speak({ kind: 'finished', runId: 'col-1', devices: 1, failed: 0, stopped: 1, cancelled: true });
    await settle();
    const result = useStore.getState().pendingCrawlResult;
    expect(result?.label).toBe(why);
    expect(result?.failures).toEqual([]);
    expect(result?.cancelled).toBe(true);
  });

  it('says of a preview how many devices were planned, apart from the addresses that failed, and lists them as planned', async () => {
    vi.spyOn(ipc, 'startCollection').mockResolvedValue('col-1');
    await startDiscoverRun({ ...input, planOnly: true }, undefined);
    const started = useStore.getState().discoverRun!.startedMs!;
    speak({ kind: 'started', runId: 'col-1', targets: 2, planOnly: true });
    speak(device('col-1', 1));
    speak({ kind: 'planned', runId: 'col-1', deviceId: 'dev-1', steps: 53, skipped: 30 });
    speak({ ...done('col-1', 1), commands: 0 } as CollectionEvent);
    speak(device('col-1', 2));
    speak(done('col-1', 2, 'timeout'));
    speak({ kind: 'finished', runId: 'col-1', devices: 2, failed: 1, cancelled: false });
    await settle();
    const result = useStore.getState().pendingCrawlResult;
    expect(result?.label).toBe(t('discover.planPreviewed', { devices: t('plural.device', { count: 1 }), failed: 1, run: runName(started) }));
    expect(result?.planOnly, 'nothing was read, so there is nothing to judge').toBe(true);
    expect(useStore.getState().discoverDevices?.rows.get('dev-1')).toMatchObject({ state: 'planned', planned: 53 });
  });

  it('lists a preview started elsewhere in the window as planned too: the run says what it is', async () => {
    void watchDiscoverRuns();
    await settle();
    speak({ kind: 'started', runId: 'col-7', targets: 1, planOnly: true });
    speak(device('col-7', 1));
    speak(done('col-7', 1));
    speak(finished('col-7'));
    expect(useStore.getState().discoverDevices?.rows.get('dev-1')?.state).toBe('planned');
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
