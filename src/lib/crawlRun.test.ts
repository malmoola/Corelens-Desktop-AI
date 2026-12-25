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
import { howLabel, howTitle } from './resultRows';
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

import { reasonFor } from './discoverRun';
import { incompleteNote } from './incomplete';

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

  it('say a controller described a device only where one administers it', () => {
    const reported = (hostname: string, address: string, over = {}) => ({ ...(device(hostname, address) as object), reachedBy: 'reported', ...over });
    const listed = { deviceId: 'FSW-EXAMPLE', shortName: 'FSW-EXAMPLE', addresses: [], class: 'switch' };
    const rows = resultRows({
      devices: [
        { ...(device('FW-EXAMPLE', '192.0.2.1') as object), managed: [listed] },
        reported('FSW-EXAMPLE', '192.0.2.2'),
        reported('AP-EXAMPLE', '192.0.2.3', { class: 'access-point' }),
        // Named by its neighbours' CDP and logged in to by nobody.
        reported('CORE-EXAMPLE', '192.0.2.4'),
      ] as never,
      notVisited: [],
    }, new Set());
    expect(rows.map((r) => [r.name, howLabel(r)])).toEqual([
      ['FW-EXAMPLE', 'Logged in'],
      ['FSW-EXAMPLE', 'Described by its controller'],
      ['AP-EXAMPLE', 'Described by its controller'],
      ['CORE-EXAMPLE', 'Seen by a neighbour'],
    ]);
  });

  it('tick the devices a neighbour named alike, whether or not a cable or a host was reported on them', () => {
    // The run gives a device of its own to a neighbour something else was
    // reported on, and lists the others among what it did not visit.
    const withHosts = { ...(device('DIST-EXAMPLE-1', '192.0.2.11') as object), reachedBy: 'reported' };
    const without = { deviceId: 'DIST-EXAMPLE-2', shortName: 'DIST-EXAMPLE-2', addresses: [{ ip: '192.0.2.12', interface: null, isManagement: true }], class: 'switch', platform: null, discoveredBy: 'cdp' };
    const rows = resultRows({ devices: [device('ACC-EXAMPLE', '192.0.2.21'), withHosts] as never, notVisited: [without] as never }, new Set());
    expect(rows.map((r) => [r.name, howLabel(r), r.picked])).toEqual([
      ['ACC-EXAMPLE', 'Logged in', true],
      ['DIST-EXAMPLE-1', 'Seen by a neighbour', false],
      ['DIST-EXAMPLE-2', 'Seen by a neighbour', false],
    ]);
    expect(howTitle(rows[1]!)).toMatch(/not ticked/);
  });

  it('say of a device that refused the login that it did, and never that it was logged in to', () => {
    const firewall = { ...(device('FW-EXAMPLE', '192.0.2.9') as object), class: 'unknown', reachedBy: 'reported', refused: 'enable' };
    const heard = { deviceId: 'SW-HEARD', shortName: 'SW-HEARD', addresses: [{ ip: '192.0.2.7', interface: null, isManagement: true }], class: 'switch', platform: null, discoveredBy: 'cdp' };
    const rows = resultRows({ devices: [device('CORE-EXAMPLE', '192.0.2.1'), firewall] as never, notVisited: [heard] as never, failures: [{ address: '192.0.2.7', reason: 'refused', kind: 'auth-rejected' }] }, new Set());
    expect(rows.map((r) => [r.name, howLabel(r), r.reached, r.picked])).toEqual([
      ['CORE-EXAMPLE', 'Logged in', true, true],
      ['FW-EXAMPLE', 'Enable password refused', false, false],
      ['SW-HEARD', 'Login refused', false, false],
    ]);
    expect(howTitle(rows[1]!)).toMatch(/refused the enable password/);
    // The classic crawler tells the two apart in its failures.
    const enable = resultRows({ devices: [], notVisited: [heard] as never, failures: [{ address: '192.0.2.7', reason: 'refused', kind: 'enable-refused' }] }, new Set());
    expect(howLabel(enable[0]!)).toBe('Enable password refused');
    // Never typed, it was not refused: it is said to be wanted.
    const missing = resultRows({ devices: [{ ...firewall, refused: 'enable-missing' }] as never, notVisited: [heard] as never, failures: [{ address: '192.0.2.7', reason: 'wants one', kind: 'enable-missing' }] }, new Set());
    expect(missing.map(howLabel)).toEqual(['Enable password needed', 'Enable password needed']);
    expect(howTitle(missing[0]!)).toMatch(/asks for an enable password, and this run was given none/);
    expect(reasonFor('enable_missing')).toBe('it asks for an enable password, and none was given');
    expect(incompleteNote({ reason: 'enable-missing', notRead: [] })).toMatch(/none was given/);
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

describe('how a device nobody logged in to is known', () => {
  it('is described by its controller only where a controller lists it, and seen by a neighbour otherwise', () => {
    const reported = (hostname: string, address: string, over = {}) => ({ ...(device(hostname, address) as object), reachedBy: 'reported', ...over }) as never;
    const heard = (shortName: string, discoveredBy: string) => ({ shortName, deviceId: shortName, discoveredBy, addresses: [], class: 'switch', platform: null });
    const rows = resultRows({
      devices: [
        { ...(device('FW-ONE', '192.0.2.1') as object), managed: [heard('SW-MANAGED', 'fortiLink')], neighbors: [heard('AP-ONE', 'controller'), heard('SW-HEARD', 'lldp')] } as never,
        reported('SW-MANAGED', '192.0.2.2'),
        reported('AP-ONE', '192.0.2.3'),
        reported('SW-HEARD', '192.0.2.4'),
      ],
      notVisited: [],
    }, new Set());
    expect(rows.map((r) => [r.name, r.via])).toEqual([['FW-ONE', 'ssh'], ['SW-MANAGED', 'reported'], ['AP-ONE', 'reported'], ['SW-HEARD', null]]);
  });
});
