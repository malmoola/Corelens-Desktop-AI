/**
 * A crawl goes on with no panel on the screen.
 *
 * The Discover panel is unmounted whenever another tab, the Addresses
 * screen or Help is shown. The classic crawl's events and its result were
 * heard only by the panel: left for a minute, it came back idle, with no
 * Stop, an empty table, and, if the crawl had ended meanwhile, no result
 * and no way to load one.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ipc, type CrawlEvent, type CrawlResult } from './ipc';
import { projectLeft } from './projectLeft';
import { classicRunning, crawlFailures, crawlLiveFailed, crawlResult, crawlRows, crawlStatus, crawlTable, resultRows, watchCrawlRuns } from './crawlRun';

const device = (hostname: string, address: string) =>
  ({ hostname, address, probeTarget: address, class: 'switch', platform: null, serial: null, version: null, neighbors: [], hops: 0, reachedBy: 'ssh', attached: [], addresses: [] }) as never;

/** The backend's two channels, held so a test can speak on them. */
function channels() {
  let event: (e: CrawlEvent) => void = () => undefined;
  let result: (r: CrawlResult) => void = () => undefined;
  vi.spyOn(ipc, 'onCrawlEvent').mockImplementation(async (h) => {
    event = h;
    return () => undefined;
  });
  vi.spyOn(ipc, 'onCrawlResult').mockImplementation(async (h) => {
    result = h;
    return () => undefined;
  });
  return { event: (e: unknown) => event(e as CrawlEvent), result: (r: unknown) => result(r as CrawlResult) };
}

afterEach(() => {
  projectLeft();
  vi.restoreAllMocks();
});

describe('a classic crawl with no panel on the screen', () => {
  it('is still heard: its progress, its end and its result are kept', async () => {
    const backend = channels();
    watchCrawlRuns();
    await Promise.resolve();
    classicRunning.set(true);

    backend.event({ kind: 'started', seed: '192.0.2.1' });
    expect(crawlStatus.get()).toBe('Walking the network from 192.0.2.1…');
    backend.event({ kind: 'reached', hostname: 'CORE-EXAMPLE', address: '192.0.2.1' });
    backend.event({ kind: 'failed', failure: { address: '192.0.2.9', reason: '192.0.2.9: timed out' } });
    expect(crawlLiveFailed.get()).toBe(1);
    expect(crawlTable.get().size, 'the live table was not kept').toBeGreaterThan(0);

    backend.result({ devices: [device('CORE-EXAMPLE', '192.0.2.1')], notVisited: [], failures: [{ address: '192.0.2.9', reason: 'timed out' }], cancelled: false });
    backend.event({ kind: 'finished', reached: 1, failed: 1, cancelled: false });

    expect(classicRunning.get(), 'the run still reads as running').toBe(false);
    expect(crawlResult.get()?.devices.map((d) => d.hostname)).toEqual(['CORE-EXAMPLE']);
    expect(crawlRows.get().map((r) => r.name)).toEqual(['CORE-EXAMPLE']);
    expect(crawlFailures.get().map((f) => f.address)).toEqual(['192.0.2.9']);
    expect(crawlStatus.get()).toBe('Reached 1 device, 1 failed');
  });

  it('is let go of with the project', () => {
    crawlRows.set(resultRows({ devices: [device('CORE-EXAMPLE', '192.0.2.1')], notVisited: [] }, new Set()));
    crawlResult.set({ devices: [device('CORE-EXAMPLE', '192.0.2.1')], notVisited: [] });
    classicRunning.set(true);
    projectLeft();
    expect(crawlRows.get()).toEqual([]);
    expect(crawlResult.get()).toBeNull();
    expect(classicRunning.get()).toBe(false);
  });
});

describe('the rows of a result', () => {
  it('say of the way out that a default route names it, not that a neighbour saw it', () => {
    const heard = { deviceId: 'ACC-EXAMPLE', shortName: 'ACC-EXAMPLE', addresses: [{ ip: '192.0.2.2', interface: null, isManagement: true }], class: 'switch', platform: null, discoveredBy: 'lldp' };
    const wayOut = { deviceId: '203.0.113.1', shortName: '203.0.113.1', addresses: [{ ip: '203.0.113.1', interface: null, isManagement: false }], class: 'router', platform: null, discoveredBy: 'defaultRoute' };
    const rows = resultRows({ devices: [device('CORE-EXAMPLE', '192.0.2.1')], notVisited: [heard, wayOut] as never }, new Set());
    expect(rows.map((r) => [r.name, r.via, r.picked])).toEqual([
      ['CORE-EXAMPLE', 'ssh', true],
      ['ACC-EXAMPLE', null, false],
      ['203.0.113.1', 'route', false],
    ]);
  });

  it('carry what a device read in part was cut by, and none for one read in full', () => {
    const cut = { ...(device('ACC-EXAMPLE', '192.0.2.2') as object), incomplete: { reason: 'time-limit', notRead: ['MAC table', 'neighbours'] } };
    const rows = resultRows({ devices: [device('CORE-EXAMPLE', '192.0.2.1'), cut] as never, notVisited: [] }, new Set());
    expect(rows.map((r) => [r.name, r.incomplete ?? null])).toEqual([
      ['CORE-EXAMPLE', null],
      ['ACC-EXAMPLE', { reason: 'time-limit', notRead: ['MAC table', 'neighbours'] }],
    ]);
  });
});
