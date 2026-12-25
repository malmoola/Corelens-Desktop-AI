/**
 * The SSH port one device is asked something on is the port its run
 * reached it on, whichever panel asks: a trace from it, a ping from it,
 * the leg it hashes a flow onto.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { drawnDevicePort, portForDevices, portOfRun, sshPortFor } from './devicePort';
import { ipc, type CollectionRunSummary } from './ipc';

const run = (id: string, port?: number): CollectionRunSummary => ({
  id, projectId: 'p', seed: '192.0.2.1', startedMs: 1, finishedMs: 2, status: 'finished', planOnly: false, diagnosticDir: null, source: 'live', devices: 2,
  ...(port ? { scope: { targets: '192.0.2.1', port, maxHops: 2, maxDevices: 50, subnets: [] } as unknown as CollectionRunSummary['scope'] } : {}),
});

describe('the SSH port a trace from a device dials', () => {
  it('is the port of the collection run the listed devices came from', () => {
    expect(portOfRun('topo-col-1', [run('col-1', 2222), run('col-2', 2200)])).toBe(2222);
    expect(portOfRun('topo-col-3', [run('col-3')])).toBeNull();
    expect(portOfRun('crawl-1', [run('crawl-1', 2222)])).toBeNull();
    // A stored run names the collection run it was built from in its seed, whatever its own id.
    expect(portOfRun('topo-col-1-1700000000000', [run('col-1', 2222)], 'collection col-1')).toBe(2222);
    expect(portOfRun('topo-col-1-1700000000000', [run('col-1', 2222)])).toBeNull();
  });
  it('is the port of the project’s Discover form for a run that kept none: a classic crawl, an import', () => {
    // A classic crawl's run is not built from a collection run, and keeps no port of its own.
    expect(portForDevices('crawl-1', [run('col-1', 2222)], '2200')).toEqual({ port: 2200, from: 'form' });
    expect(portForDevices('topo-col-3', [run('col-3')], '2200')).toEqual({ port: 2200, from: 'form' });
    // The run's own port is the one it reached its devices on, whatever the form holds now.
    expect(portForDevices('topo-col-1', [run('col-1', 2222)], '2200')).toEqual({ port: 2222, from: 'run' });
    // Nothing is offered where neither names a port other than the default.
    for (const kept of ['22', '', 'ssh', '70000', undefined, null]) expect(portForDevices('crawl-1', [], kept), String(kept)).toBeNull();
  });
  it('is a port typed before the run’s, and a typed one that is no port is refused', () => {
    expect(sshPortFor('', 2222)).toBe(2222);
    expect(sshPortFor(' 2200 ', 2222)).toBe(2200);
    expect(sshPortFor('', null)).toBeNull();
    expect(sshPortFor('70000', null)).toBe('bad');
    expect(sshPortFor('ssh', 2222)).toBe('bad');
  });
});

describe('the port one drawn device is asked something on', () => {
  afterEach(() => vi.restoreAllMocks());
  const crawl = (id: string, seed: string) => ({ id, takenAt: 1, seed, devices: 2, status: 'complete' as const });
  const node = (id: string, sshPort?: number) => ({ id, type: 'device', data: { label: id, addresses: [{ id, label: '', address: '192.0.2.1', isPrimary: true }], ...(sshPort ? { sshPort } : {}) } });
  const project = (met: number | null, crawls: ReturnType<typeof crawl>[], collections: CollectionRunSummary[], scanPort?: string) => {
    vi.spyOn(ipc, 'deviceRunPort').mockResolvedValue(met);
    vi.spyOn(ipc, 'listCrawlRuns').mockResolvedValue(crawls);
    vi.spyOn(ipc, 'listCollectionRuns').mockResolvedValue(collections);
    vi.spyOn(ipc, 'getSettings').mockResolvedValue(scanPort === undefined ? {} : { scanPort });
  };
  const ask = (nodes = [node('a')]) => drawnDevicePort('p', nodes, 'a', '192.0.2.1');

  it('is its own, else the one a run logged in to that device on, whatever a newer run of others was pointed at', async () => {
    project(2222, [crawl('topo-col-2', 'collection col-2')], [run('col-2', 2200)], '8022');
    expect(await ask([node('a', 2201)])).toBe(2201);
    expect(await ask()).toBe(2222);
    expect(ipc.deviceRunPort).toHaveBeenCalledWith('p', '192.0.2.1', false, 'a');
    // Logged in to on 22, and the newest run was of gear on another port.
    project(22, [crawl('topo-col-2', 'collection col-2')], [run('col-2', 2200)], '8022');
    expect(await ask()).toBe(22);
    // No run says anything of it: a run of others does not either.
    project(null, [crawl('topo-col-2', 'collection col-2')], [run('col-2', 2200)], '8022');
    expect(await ask()).toBeUndefined();
  });

  it('is the Discover form’s where no run says anything of it and the newest kept no port, and none where the project has no run', async () => {
    project(null, [crawl('crawl-1', '192.0.2.1')], [], '8022');
    expect(await ask()).toBe(8022);
    // Not beside a device that keeps a port of its own: the run may have met that one.
    expect(await ask([node('a'), node('b', 8022)])).toBeUndefined();
    project(null, [], [run('col-1', 2222)], '8022');
    expect(await ask()).toBeUndefined();
  });

  it('is none, and so 22, where nothing can be read', async () => {
    vi.spyOn(ipc, 'deviceRunPort').mockRejectedValue(new Error('no backend'));
    vi.spyOn(ipc, 'listCrawlRuns').mockRejectedValue(new Error('no backend'));
    expect(await ask()).toBeUndefined();
  });
});
