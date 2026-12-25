import { afterEach, describe, expect, it, vi } from 'vitest';

import { en } from '../i18n/en';
import { slug } from './exports';
import { ipc, type CollectionRunSummary } from './ipc';
import { listKeptRuns } from './keptRuns';
import { crawlRunNamed, runName, withRunNames } from './runName';

const BEGAN = Date.UTC(2026, 10, 30, 9, 0, 0);
const ENDED = BEGAN + 90_000;
const collection = { id: 'col-1', seed: '192.0.2.1, 192.0.2.2', startedMs: BEGAN, finishedMs: ENDED, source: 'live' } as CollectionRunSummary;
const kept = { id: 'topo-col-1', takenAt: ENDED, seed: 'collection col-1', devices: 2, status: 'complete' as const };

afterEach(() => vi.restoreAllMocks());

describe('the name of a run', () => {
  it('of a crawl kept from a collection run is that run’s, with what it was pointed at', () => {
    expect(crawlRunNamed(kept, [collection])).toEqual({ name: runName(BEGAN), from: '192.0.2.1, 192.0.2.2' });
  });

  it('names no id where the collection run is no longer kept, or its files were imported', () => {
    expect(crawlRunNamed(kept, [])).toEqual({ name: runName(ENDED), from: 'a collection run' });
    expect(crawlRunNamed(kept, [{ ...collection, seed: '' }]).from).toBe('a collection run');
  });

  it('of a crawl is when it was taken, with its own seed', () => {
    expect(crawlRunNamed({ ...kept, seed: '192.0.2.9' }, [collection])).toEqual({ name: runName(ENDED), from: '192.0.2.9' });
  });

  it('gives a file its name, with nothing a file system refuses', () => {
    expect(slug(runName(BEGAN))).toMatch(/^[a-z0-9-]+$/);
    expect(slug(runName(BEGAN))).not.toBe(slug(runName(BEGAN + 1000)));
  });

  it('is what the register lists a kept collection run by', async () => {
    vi.spyOn(ipc, 'listCrawlRuns').mockResolvedValue([kept, { ...kept, id: 'c1', seed: '192.0.2.9' }]);
    vi.spyOn(ipc, 'listSweepRuns').mockResolvedValue([]);
    vi.spyOn(ipc, 'listCollectionRuns').mockResolvedValue([collection]);
    const runs = await listKeptRuns('p1');
    expect(runs.map((r) => [r.kind, r.label, r.named])).toEqual([
      ['collection', '192.0.2.1, 192.0.2.2', runName(BEGAN)],
      ['crawl', '192.0.2.9', runName(ENDED)],
    ]);
    // When its addresses were heard is still when it was taken.
    expect(runs[0]!.at).toBe(ENDED);
  });
});

/**
 * A run's id is what is kept and asked for, not a name. The texts that name
 * a run do it by when it was: "the run of ...", never "run <id>", which is
 * what each of these once said.
 */
describe('the texts that name a run', () => {
  it('write a time the backend gives in UTC as the window writes times', () => {
    expect(withRunNames('192.0.2.9 was not found in run col-1, read at 2026-11-30 09:01:30 UTC', [collection], 'an earlier run'))
      .toBe(`192.0.2.9 was not found in the run of ${runName(BEGAN)}, read at ${runName(ENDED)}`);
  });

  it('say "run of", whichever screen, report or export they are in', () => {
    const texts = Object.entries(en).flatMap(([key, v]) => (typeof v === 'string' ? [v] : Object.values(v)).map((text) => ({ key, text: text as string })));
    const bare = texts.filter(({ key, text }) => key !== 'whatif.ask.onRun' && /\b(run|collection|diagnosis) \{(run|id|before|after)\}/i.test(text));
    expect(bare.map((x) => x.key)).toEqual([]);
  });
});

const runs = [{ id: 'col-1798173989571', startedMs: 1756000000000 }, { id: 'col-2', startedMs: 1756000100000 }];

describe('runs named in a sentence', () => {
  it('are named by when they began, not by the id they are kept under', () => {
    const said = withRunNames('No address, ARP entry or endpoint of run col-1798173989571 is 192.0.2.7.', runs, 'an earlier time');
    expect(said).toBe(`No address, ARP entry or endpoint of the run of ${runName(1756000000000)} is 192.0.2.7.`);
    expect(withRunNames('SW-9 is not a device of collection run col-2, so it cannot be marked down.', runs, 'an earlier time')).toContain(`of the run of ${runName(1756000100000)}, so`);
    expect(withRunNames('No MAC table of run col-9 holds it.', runs, 'an earlier time')).toBe('No MAC table of the run of an earlier time holds it.');
    expect(withRunNames('Nothing to run here.', runs, 'an earlier time')).toBe('Nothing to run here.');
  });

  it('are named so at the start of a sentence too, and where the run was imported', () => {
    const imported = [{ id: 'imp-1798172985654', startedMs: 1756000200000 }];
    expect(withRunNames('No device, neighbour or access point of run imp-1798172985654 is called "SW-9".', imported, 'an earlier time'))
      .toBe(`No device, neighbour or access point of the run of ${runName(1756000200000)} is called "SW-9".`);
    expect(withRunNames('Run col-2 has no device called SW-9. Its devices: SW-1.', runs, 'an earlier time'))
      .toBe(`The run of ${runName(1756000100000)} has no device called SW-9. Its devices: SW-1.`);
    expect(withRunNames('Collection run col-2 kept no running configuration of SW-1, so the lines cannot be read against it.', runs, 'an earlier time'))
      .toBe(`The run of ${runName(1756000100000)} kept no running configuration of SW-1, so the lines cannot be read against it.`);
  });
});
