/**
 * A run that ends is told to whoever lists runs.
 *
 * The panels that list a project's runs used to list them again at every
 * save, by accident, which is also how a run that had just ended came to
 * be in the list. They list on the project now, and on this count.
 */
import { describe, expect, it } from 'vitest';

import type { JobSnapshot } from '../lib/ipc';
import { useStore } from './store';

const snap = (over: Partial<JobSnapshot>): JobSnapshot => ({ id: 1, kind: 'crawl', state: 'running', phase: 'Starting', done: 0, total: null, startedMs: 1_000, ...over });
const count = () => useStore.getState().runsEnded;

describe('the count of runs that have ended', () => {
  it('goes up when a crawl, a collection or a backup ends, however it ended', () => {
    const start = count();
    useStore.getState().applyJobEvent(snap({ id: 11 }));
    useStore.getState().applyJobEvent(snap({ id: 11, done: 3 }));
    expect(count(), 'a job still running was counted').toBe(start);
    useStore.getState().applyJobEvent(snap({ id: 11, state: 'complete' }));
    expect(count()).toBe(start + 1);
    useStore.getState().applyJobEvent(snap({ id: 12, kind: 'collect', state: 'cancelled' }));
    useStore.getState().applyJobEvent(snap({ id: 13, kind: 'backup', state: 'complete' }));
    expect(count()).toBe(start + 3);
    expect(useStore.getState().jobs).toEqual([]);
  });

  it('is left alone by a job that keeps no run', () => {
    const start = count();
    useStore.getState().applyJobEvent(snap({ id: 21, kind: 'icon-scan', state: 'complete' }));
    useStore.getState().applyJobEvent(snap({ id: 22, kind: 'meraki', state: 'complete' }));
    expect(count()).toBe(start);
  });
});
