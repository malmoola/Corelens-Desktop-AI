import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { useStore } from '../state/store';
import { reasonFor } from './discoverRun';
import { ipc, type CollectionRunDetail, type CollectionRunSummary, type TopologyBuilt } from './ipc';
import { lastOpenableRun, offeredRunLine, openableRun, openRunResult, runTime } from './lastRun';
import { runName } from './runName';

const run = (id: string, patch: Partial<CollectionRunSummary> = {}): CollectionRunSummary => ({
  id, projectId: 'p-a', seed: '192.0.2.1', startedMs: 1000, finishedMs: 2000, status: 'finished', planOnly: false, diagnosticDir: null, source: 'live', devices: 3, ...patch,
});

describe('the run whose result can be opened again', () => {
  it('is one that reached for a device, kept tables and is over', () => {
    expect(openableRun(run('a'))).toBe(true);
    // Stopped, failed or cut off by the application closing: what it read is kept.
    for (const status of ['cancelled', 'failed', 'aborted']) expect(openableRun(run('a', { status })), status).toBe(true);
    // An import has tables like any other run.
    expect(openableRun(run('a', { source: 'import' }))).toBe(true);
    expect(openableRun(run('a', { status: 'running', finishedMs: null }))).toBe(false);
    expect(openableRun(run('a', { planOnly: true }))).toBe(false);
    expect(openableRun(run('a', { devices: 0 }))).toBe(false);
  });

  it('is the newest of them, whatever order the list is in', () => {
    const runs = [
      run('older', { startedMs: 100 }),
      run('preview', { startedMs: 900, planOnly: true }),
      run('newest', { startedMs: 500 }),
      run('going', { startedMs: 800, status: 'running', finishedMs: null }),
      run('empty', { startedMs: 700, devices: 0 }),
    ];
    expect(lastOpenableRun(runs)?.id).toBe('newest');
    expect(lastOpenableRun([...runs].reverse())?.id).toBe('newest');
  });

  it('is none where the project has no such run', () => {
    expect(lastOpenableRun([])).toBeNull();
    expect(lastOpenableRun([run('preview', { planOnly: true }), run('going', { status: 'running' })])).toBeNull();
  });

  it('is dated by when it ended, or by when it began where it never said', () => {
    expect(runTime(run('a'))).toBe(2000);
    expect(runTime(run('a', { finishedMs: null }))).toBe(1000);
  });

  it('is offered named as the run is named, and counted as its last line and its opened result count it', () => {
    // Two devices the run has something from: one read to its end, one
    // that answered and then failed; and one address that never answered.
    const ended = run('a', { devices: 2, read: 1, failed: 2 });
    expect(offeredRunLine(ended)).toBe(`Run of ${runName(1000)}: 1 device, 2 failed.`);
    const cut = run('a', { status: 'cancelled', devices: 3, read: 1, failed: 1, stopped: 2 });
    expect(offeredRunLine(cut)).toBe(`Run of ${runName(1000)}, which did not finish: 1 device read in full, 2 stopped part-way, 1 failed.`);
    // A run kept by an earlier version says only what it has something from.
    expect(offeredRunLine(run('a', { devices: 3 }))).toBe(`Run of ${runName(1000)}: 3 devices, 0 failed.`);
  });
});

describe('opening a kept run\'s result', () => {
  const meta = { id: 'p-a', name: 'Example A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
  const device = (address: string, hostname: string) => ({ address, hostname }) as TopologyBuilt['devices'][number];
  const topology = (patch: Partial<TopologyBuilt> = {}): TopologyBuilt =>
    ({ crawlRunId: 'topo-col-7', devices: [device('192.0.2.1', 'core-example-1'), device('192.0.2.2', 'edge-example-2')], notVisited: [], graph: {} as TopologyBuilt['graph'], ...patch });
  const collected = (host: string, failure: string | null): CollectionRunDetail['devices'][number] =>
    ({ deviceId: `dev-${host}`, host, os: null, role: null, caps: [], versionText: '', prompt: '', contextKind: null, contexts: [], failure, log: [], plan: null, collectedAt: 1 });
  const detail = (devices: ReturnType<typeof collected>[]): CollectionRunDetail => ({ run: run('col-7'), devices, log: [], tables: [] });

  beforeEach(() => {
    useStore.setState({ meta, dirty: false, discoverRun: null, discoverDevices: null, pendingCrawlResult: null });
  });
  afterEach(async () => {
    await useStore.getState().closeProject();
    vi.restoreAllMocks();
  });

  it('builds the whole topology of that run and hands it to the review, with the devices that failed and why', async () => {
    const built = vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology());
    vi.spyOn(ipc, 'collectionRun').mockResolvedValue(detail([collected('192.0.2.1', null), collected('192.0.2.9', 'auth'), collected('192.0.2.10', 'timeout')]));
    const start = vi.spyOn(ipc, 'startCollection');

    // The run reached one device; the topology also draws a neighbour it was not logged in to.
    expect(await openRunResult(run('col-7', { devices: 1 }), 'yesterday')).toBe(true);

    expect(built).toHaveBeenCalledWith('col-7', { collapseBundles: true, collapseStacks: true, placeholders: true, minConfidence: 0 });
    expect(start, 'nothing is collected to open a kept run').not.toHaveBeenCalled();
    const handed = useStore.getState().pendingCrawlResult;
    expect(handed?.devices.map((d) => d.hostname)).toEqual(['core-example-1', 'edge-example-2']);
    expect(handed?.failures).toEqual([
      { address: '192.0.2.9', reason: reasonFor('auth') },
      { address: '192.0.2.10', reason: reasonFor('timeout') },
    ]);
    expect(handed?.label).toBe(t('discover.lastRunOpened', { run: 'col-7', when: 'yesterday', devices: t('plural.device', { count: 1 }), failed: 2 }));
    expect(handed?.label).toContain('Nothing was sent to the network');
  });

  it('counts the devices a kept run read apart from the addresses that failed, and says a stopped run was stopped', async () => {
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology());
    // One read in full, one that failed part-way, one address that never answered, one the run was stopped on.
    vi.spyOn(ipc, 'collectionRun').mockResolvedValue(detail([
      collected('192.0.2.1', null), { ...collected('192.0.2.2', 'timeout'), os: 'example_os' }, collected('192.0.2.9', 'timeout'), { ...collected('192.0.2.3', 'stopped'), os: 'example_os' },
    ]));

    await openRunResult(run('col-7', { devices: 3, status: 'cancelled' }), 'yesterday');

    const handed = useStore.getState().pendingCrawlResult;
    expect(handed?.readAt, 'its tables are as old as the run').toBe(2000);
    expect(handed?.failures, 'a device the run was stopped on did not fail').toEqual([
      { address: '192.0.2.2', reason: reasonFor('timeout') },
      { address: '192.0.2.9', reason: reasonFor('timeout') },
    ]);
    expect(handed?.cancelled).toBe(true);
    expect(handed?.label).toBe(t('discover.lastRunOpenedStopped', { run: 'col-7', when: 'yesterday', devices: t('plural.device', { count: 1 }), partial: 1, failed: 2 }));
    expect(handed?.label).toContain('1 device read in full, 1 stopped part-way, 2 failed');
  });

  it('counts a run that ended by itself the same way: the devices read, and the addresses that failed', async () => {
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology());
    vi.spyOn(ipc, 'collectionRun').mockResolvedValue(detail([
      collected('192.0.2.1', null), { ...collected('192.0.2.2', 'timeout'), os: 'example_os' }, collected('192.0.2.9', 'auth'),
    ]));

    // The run's own count is of the devices it read anything from: two.
    await openRunResult(run('col-7', { devices: 2 }), 'yesterday');

    const handed = useStore.getState().pendingCrawlResult;
    expect(handed?.cancelled).toBeFalsy();
    expect(handed?.label).toBe(t('discover.lastRunOpened', { run: 'col-7', when: 'yesterday', devices: t('plural.device', { count: 1 }), failed: 2 }));
  });

  it('says first that the device limit cut the run short, and hands over what was left out', async () => {
    const leftOut = { deviceLimit: 2, notFollowed: [{ address: '192.0.2.50', reason: 'the limit of 2 devices was reached' }] };
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology({ leftOut }));
    vi.spyOn(ipc, 'collectionRun').mockResolvedValue(detail([]));

    await openRunResult(run('col-7'), 'yesterday');

    const handed = useStore.getState().pendingCrawlResult;
    expect(handed?.leftOut).toEqual(leftOut);
    expect(handed?.label.startsWith(t('discover.stoppedAtLimit', { devices: t('plural.device', { count: 2 }), count: 1 }))).toBe(true);
  });

  it('still opens the result where the list of devices that failed cannot be read', async () => {
    vi.spyOn(ipc, 'collectionTopology').mockResolvedValue(topology());
    vi.spyOn(ipc, 'collectionRun').mockRejectedValue(new Error('That collection run no longer exists.'));

    expect(await openRunResult(run('col-7'), 'yesterday')).toBe(true);
    expect(useStore.getState().pendingCrawlResult?.failures).toEqual([]);
    expect(useStore.getState().pendingCrawlResult?.devices).toHaveLength(2);
  });

  it('tells its caller when the topology cannot be built, and hands nothing over', async () => {
    vi.spyOn(ipc, 'collectionTopology').mockRejectedValue(new Error('That collection run no longer exists.'));
    vi.spyOn(ipc, 'collectionRun').mockResolvedValue(detail([]));

    await expect(openRunResult(run('col-7'), 'yesterday')).rejects.toThrow('no longer exists');
    expect(useStore.getState().pendingCrawlResult).toBeNull();
  });

  it('hands nothing to another project, or over a run begun meanwhile', async () => {
    let release: (value: TopologyBuilt) => void = () => undefined;
    vi.spyOn(ipc, 'collectionTopology').mockImplementation(() => new Promise<TopologyBuilt>((resolve) => { release = resolve; }));
    vi.spyOn(ipc, 'collectionRun').mockResolvedValue(detail([]));

    const left = openRunResult(run('col-7'), 'yesterday');
    useStore.setState({ meta: { ...meta, id: 'p-b' } });
    release(topology());
    expect(await left).toBe(false);
    expect(useStore.getState().pendingCrawlResult).toBeNull();

    useStore.setState({ meta });
    const begun = openRunResult(run('col-7'), 'yesterday');
    useStore.setState({ discoverRun: { runId: 'col-8', status: '', failures: [] } });
    release(topology());
    expect(await begun).toBe(false);
    expect(useStore.getState().pendingCrawlResult).toBeNull();
  });
});
