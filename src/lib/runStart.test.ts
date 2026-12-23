/**
 * A sweep or a classic crawl started with no panel on the screen.
 *
 * Their listeners used to be started only by their panels. A run started
 * from anywhere else (an approved proposal) went on in the backend with
 * nobody listening: its rows were dropped, and the panel opened later did
 * not know a run was under way, so it offered no Stop.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { classicRunning, crawlStatus, crawlTable, startCrawlRun } from './crawlRun';
import { ipc, type CrawlEvent, type CrawlInput, type SweepEvent } from './ipc';
import { projectLeft } from './projectLeft';
import { flushSweepRows, startSweepRun, sweepHits, sweepRunning } from './sweepRun';

afterEach(() => {
  projectLeft();
  vi.restoreAllMocks();
});

const SWEEP = { timeoutMs: 800, concurrency: 64, identify: true, scanPorts: false };
const CRAWL = { seed: '192.0.2.1', subnets: [], crawlClasses: [], maxHops: 1, maxDevices: 10, secondFactor: false, addressPreference: 'management', port: 22 } as CrawlInput;

describe('a ping sweep started with no panel on the screen', () => {
  it('starts its own listener before the sweep, is noted as running, and its rows are kept', async () => {
    const order: string[] = [];
    let speak: (e: SweepEvent) => void = () => undefined;
    vi.spyOn(ipc, 'onSweepEvent').mockImplementation(async (h) => {
      order.push('listen');
      speak = h;
      return () => undefined;
    });
    vi.spyOn(ipc, 'startSweep').mockImplementation(async () => {
      order.push('start');
      return 254;
    });
    await startSweepRun(['192.0.2.0/24'], SWEEP);
    expect(order).toEqual(['listen', 'start']);
    expect(sweepRunning.get()).toBe(true);
    speak({ kind: 'started', total: 254 } as SweepEvent);
    speak({ kind: 'alive', ip: '192.0.2.10', rttMs: 1 } as SweepEvent);
    flushSweepRows();
    expect(sweepHits.get().map((h) => h.ip)).toEqual(['192.0.2.10']);
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false } as SweepEvent);
    expect(sweepRunning.get()).toBe(false);
  });

  it('is refused while one is running, and the running one keeps its rows', async () => {
    vi.spyOn(ipc, 'onSweepEvent').mockResolvedValue(() => undefined);
    const start = vi.spyOn(ipc, 'startSweep').mockResolvedValue(254);
    await startSweepRun(['192.0.2.0/24'], SWEEP);
    sweepHits.set([{ ip: '192.0.2.10', picked: true } as never]);
    await expect(startSweepRun(['192.0.2.0/24'], SWEEP)).rejects.toThrow(t('sweep.alreadyRunning'));
    expect(start).toHaveBeenCalledTimes(1);
    expect(sweepHits.get()).toHaveLength(1);
  });

  it('is not left looking under way when it could not start', async () => {
    vi.spyOn(ipc, 'onSweepEvent').mockResolvedValue(() => undefined);
    vi.spyOn(ipc, 'startSweep').mockRejectedValue(new Error('no such subnet'));
    await expect(startSweepRun(['not a subnet'], SWEEP)).rejects.toThrow('no such subnet');
    expect(sweepRunning.get()).toBe(false);
  });
});

describe('a classic crawl started with no panel on the screen', () => {
  it('starts its own listeners before the crawl, is noted as running, and its table is kept', async () => {
    const order: string[] = [];
    let speak: (e: CrawlEvent) => void = () => undefined;
    vi.spyOn(ipc, 'onCrawlEvent').mockImplementation(async (h) => {
      order.push('listen');
      speak = h;
      return () => undefined;
    });
    vi.spyOn(ipc, 'onCrawlResult').mockResolvedValue(() => undefined);
    vi.spyOn(ipc, 'startCrawl').mockImplementation(async () => {
      order.push('start');
      return undefined as never;
    });
    await startCrawlRun(CRAWL, { username: '', password: '' });
    expect(order).toEqual(['listen', 'start']);
    expect(classicRunning.get(), 'the panel shown later knows a crawl is under way, and offers Stop').toBe(true);
    speak({ kind: 'started', seed: '192.0.2.1' } as CrawlEvent);
    speak({ kind: 'queued', address: '192.0.2.1', hops: 0 } as CrawlEvent);
    expect(crawlStatus.get()).toBe('Walking the network from 192.0.2.1…');
    expect(crawlTable.get().get('192.0.2.1')?.state).toBe('queued');
    speak({ kind: 'finished', reached: 1, failed: 0, cancelled: false } as CrawlEvent);
    expect(classicRunning.get()).toBe(false);
  });

  it('is refused while one is running, and is not left looking under way when it could not start', async () => {
    vi.spyOn(ipc, 'onCrawlEvent').mockResolvedValue(() => undefined);
    vi.spyOn(ipc, 'onCrawlResult').mockResolvedValue(() => undefined);
    const start = vi.spyOn(ipc, 'startCrawl').mockRejectedValueOnce(new Error('the vault is locked'));
    await expect(startCrawlRun(CRAWL, { username: '', password: '' })).rejects.toThrow('the vault is locked');
    expect(classicRunning.get()).toBe(false);
    start.mockResolvedValue(undefined as never);
    await startCrawlRun(CRAWL, { username: '', password: '' });
    await expect(startCrawlRun(CRAWL, { username: '', password: '' })).rejects.toThrow(t('discover.alreadyRunning'));
    expect(start).toHaveBeenCalledTimes(2);
  });
});
