/**
 * The Collect view's live log is written a batch at a time.
 *
 * A run of a few hundred devices says tens of things a second. A write to
 * the store for each one redrew the window for every command a device
 * answered; the lines are gathered and written together instead, and the
 * run's end is written at once with everything said before it.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useStore } from '../state/store';
import { LOG_FLUSH_MS, watchCollectionRuns } from './collectionRun';
import { ipc, type CollectionEvent } from './ipc';
import { projectLeft } from './projectLeft';

let speak: (e: CollectionEvent) => void = () => undefined;
const step = (n: number): CollectionEvent => ({ kind: 'step', runId: 'col-1', deviceId: 'dev-1', stepId: `s${n}`, cmd: `show thing ${n}`, status: 'ok', rows: 1, durationMs: 1, context: null });

beforeEach(async () => {
  vi.spyOn(ipc, 'onCollectionEvent').mockImplementation(async (h) => {
    speak = h;
    return () => undefined;
  });
  watchCollectionRuns();
  await Promise.resolve();
  vi.useFakeTimers();
  useStore.getState().setCollectionRun({ busy: true, live: [], finished: null });
});
afterEach(() => {
  projectLeft();
  vi.useRealTimers();
  vi.restoreAllMocks();
  useStore.getState().setCollectionRun({ busy: false, live: [], finished: null });
});

describe("the Collect view's live log", () => {
  it('takes what was said in a tenth of a second in one write to the store', () => {
    let writes = 0;
    const stop = useStore.subscribe(() => { writes += 1; });
    speak({ kind: 'device', runId: 'col-1', deviceId: 'dev-1', host: '192.0.2.1', phase: 'connecting' });
    for (let n = 0; n < 50; n += 1) speak(step(n));
    expect(writes, 'nothing is written per line').toBe(0);
    vi.advanceTimersByTime(LOG_FLUSH_MS);
    stop();
    expect(writes).toBe(1);
    const live = useStore.getState().collectionRun.live;
    expect(live).toHaveLength(50);
    expect(live[0]).toContain('192.0.2.1');
    expect(live[49]).toContain('show thing 49');
  });

  it('says one row, one command and one device as one', () => {
    speak({ kind: 'planned', runId: 'col-1', deviceId: 'dev-1', steps: 1, skipped: 0 } as unknown as CollectionEvent);
    speak(step(1));
    speak({ kind: 'deviceDone', runId: 'col-1', deviceId: 'dev-1', host: '192.0.2.1', commands: 1, failure: null } as unknown as CollectionEvent);
    speak({ kind: 'finished', runId: 'col-1', devices: 1, failed: 0, cancelled: false } as unknown as CollectionEvent);
    const live = useStore.getState().collectionRun.live.join('\n');
    expect(live).toMatch(/1 command planned/);
    expect(live).toMatch(/1 row in/);
    expect(live).toMatch(/done, 1 command\b/);
    expect(live).toMatch(/1 device, 0 failed/);
    expect(live).not.toMatch(/\b1 (rows|commands|devices)\b/);
  });

  it('keeps the last two hundred lines, in the order they were said', () => {
    for (let n = 0; n < 150; n += 1) speak(step(n));
    vi.advanceTimersByTime(LOG_FLUSH_MS);
    for (let n = 150; n < 260; n += 1) speak(step(n));
    vi.advanceTimersByTime(LOG_FLUSH_MS);
    const live = useStore.getState().collectionRun.live;
    expect(live).toHaveLength(200);
    expect(live[0]).toContain('show thing 60');
    expect(live[199]).toContain('show thing 259');
  });

  it("writes the run's end at once, with every line said before it", () => {
    speak(step(1));
    speak({ kind: 'finished', runId: 'col-1', devices: 1, failed: 0, cancelled: false });
    const run = useStore.getState().collectionRun;
    expect(run.busy).toBe(false);
    expect(run.finished).toBe('col-1');
    expect(run.live).toHaveLength(2);
    expect(run.live[0]).toContain('show thing 1');
  });

  it('drops the lines not yet written when the project is left', () => {
    speak(step(1));
    projectLeft();
    vi.advanceTimersByTime(LOG_FLUSH_MS);
    expect(useStore.getState().collectionRun.live).toEqual([]);
  });
});
