/**
 * A sweep goes on with no panel on the screen, and each sweep is its own
 * table.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ipc, type SweepEvent } from './ipc';
import { projectLeft } from './projectLeft';
import { sweepHits, sweepProgress, sweepRunning, sweepSummary, watchSweepRuns } from './sweepRun';

let speak: (e: unknown) => void = () => undefined;
function backend() {
  vi.spyOn(ipc, 'onSweepEvent').mockImplementation(async (h) => {
    speak = (e) => h(e as SweepEvent);
    return () => undefined;
  });
  watchSweepRuns();
}
const alive = (ip: string) => ({ kind: 'alive', ip, rttMs: 1 });

afterEach(() => projectLeft());

describe('a ping sweep with no panel on the screen', () => {
  it('is still heard: what answers, how far it has got, and its end', async () => {
    backend();
    await Promise.resolve();
    sweepRunning.set(true);
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.10'));
    speak({ kind: 'progress', done: 100, total: 254 });
    speak(alive('192.0.2.11'));
    // A row repeated is listed once.
    speak(alive('192.0.2.10'));
    expect(sweepHits.get().map((h) => h.ip)).toEqual(['192.0.2.10', '192.0.2.11']);
    expect(sweepProgress.get()).toEqual({ done: 100, total: 254 });
    speak({ kind: 'finished', alive: 2, scanned: 254, cancelled: false });
    expect(sweepRunning.get()).toBe(false);
    expect(sweepSummary.get()).toBe('2 of 254 addresses answered');
  });

  it('starts a new table with each sweep, the same addresses listed again', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.10'));
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false });
    speak({ kind: 'started', total: 254 });
    expect(sweepHits.get(), 'the last sweep\'s rows were carried into the next').toEqual([]);
    speak(alive('192.0.2.10'));
    expect(sweepHits.get().map((h) => h.ip), 'an address the last sweep found was left out of this one').toEqual(['192.0.2.10']);
  });
});
