import { describe, expect, it } from 'vitest';

import { checkableBefore, checkableRuns, runForCheck, whyNotCheckable, type RunLike } from './runChoice';

const run = (id: string, startedMs: number, over: Partial<RunLike> = {}): RunLike => ({ id, startedMs, status: 'finished', planOnly: false, devices: 3, ...over });
const runs = [
  run('col-1', 100),
  run('col-0', 50, { planOnly: true, devices: 0 }),
  run('col-3', 400, { status: 'running', devices: 1 }),
  run('col-2', 200),
  run('col-e', 300, { devices: 0 }),
];

describe('which runs can be checked', () => {
  it('says why a run cannot be', () => {
    expect(whyNotCheckable(runs[1]!)).toBe('planOnly');
    expect(whyNotCheckable(runs[2]!)).toBe('running');
    expect(whyNotCheckable(runs[4]!)).toBe('noDevices');
    expect(whyNotCheckable(runs[0]!)).toBeNull();
  });
  it('lists the ones that can, newest first', () => {
    expect(checkableRuns(runs).map((r) => r.id)).toEqual(['col-2', 'col-1']);
  });
});

describe('the run the panels act on', () => {
  it('is the run in focus when it can be checked', () => {
    const c = runForCheck(runs, 'col-1');
    expect(c.run?.id).toBe('col-1');
    expect(c.newest).toBe(false);
    expect(c.refused).toBeNull();
  });
  it('is none, with why, when the run in focus cannot be checked; another run is never used in its place', () => {
    expect(runForCheck(runs, 'col-0')).toEqual({ run: null, newest: false, refused: { id: 'col-0', why: 'planOnly', startedMs: 50 } });
    expect(runForCheck(runs, 'col-3')).toEqual({ run: null, newest: false, refused: { id: 'col-3', why: 'running', startedMs: 400 } });
    expect(runForCheck(runs, 'col-e')).toEqual({ run: null, newest: false, refused: { id: 'col-e', why: 'noDevices', startedMs: 300 } });
  });
  it('is the newest that can be checked when none is in focus, or the one in focus is gone', () => {
    for (const s of [null, undefined, '', 'col-gone']) {
      const c = runForCheck(runs, s);
      expect(c.run?.id).toBe('col-2');
      expect(c.newest).toBe(true);
    }
  });
  it('is none when no run can be checked', () => {
    expect(runForCheck([runs[1]!], null)).toEqual({ run: null, newest: false, refused: null });
    expect(runForCheck([], null)).toEqual({ run: null, newest: false, refused: null });
  });
  it('is compared with the newest earlier run that can be checked', () => {
    expect(checkableBefore(runs, 'col-2')?.id).toBe('col-1');
    expect(checkableBefore(runs, 'col-1')).toBeNull();
    expect(checkableBefore(runs, 'col-3')?.id).toBe('col-2');
    expect(checkableBefore(runs, 'missing')).toBeNull();
  });
});
