import { describe, expect, it } from 'vitest';

import { assertionLabel, emptySet, type AssertionSet, type Judged } from './assertions';
import { comparisonFor, comparisonKey, rowFromJudged, transitionKind, verdictWord } from './intentTransitions';
import type { RunLike } from './runChoice';

const run = (id: string, startedMs: number, over: Partial<RunLike> = {}): RunLike => ({ id, startedMs, status: 'finished', planOnly: false, devices: 2, ...over });
const judged = (over: Partial<Judged> = {}): Judged => ({ run: 'c3', source: 'live', startedMs: 0, times: '', results: [], against: 'c2', transitions: [], ...over });

describe('which run a row is compared with', () => {
  const runs = [run('c4', 400, { status: 'running' }), run('c3', 300), run('p', 250, { planOnly: true, devices: 0 }), run('c2', 200), run('z', 150, { devices: 0 }), run('c1', 100)];
  it('is the newest earlier run that can be checked, skipping one that cannot', () => {
    expect(comparisonFor(runs, 'c3')).toEqual({ state: 'compare', against: 'c2' });
    expect(comparisonFor(runs, 'c2')).toEqual({ state: 'compare', against: 'c1' });
  });
  it('is none, with why, for a run that cannot be checked', () => {
    expect(comparisonFor(runs, 'c4')).toEqual({ state: 'notCheckable', why: 'running' });
    expect(comparisonFor(runs, 'p')).toEqual({ state: 'notCheckable', why: 'planOnly' });
    expect(comparisonFor(runs, 'z')).toEqual({ state: 'notCheckable', why: 'noDevices' });
  });
  it('is none for the first run that can be checked, or a run not listed', () => {
    expect(comparisonFor(runs, 'c1')).toEqual({ state: 'noEarlier' });
    expect(comparisonFor(runs, 'gone')).toEqual({ state: 'noEarlier' });
  });
});

describe('what a transition came to', () => {
  it('says pass to fail fails now, and fail to pass passes now', () => {
    expect(transitionKind({ to: 'fail' })).toBe('nowFails');
    expect(transitionKind({ to: 'pass' })).toBe('nowPasses');
  });
  it('never shows Unknown as a pass, whatever it was before', () => {
    expect(transitionKind({ to: 'unjudged' })).toBe('unknown');
    expect(transitionKind({ to: 'withheld' as 'unjudged' })).toBe('unknown');
    expect(verdictWord('')).toBe('unjudged');
    expect(verdictWord('passed')).toBe('unjudged');
  });
});

describe('a row from the backend transitions', () => {
  it('lists each changed assertion, what fails now first, then unknown, then what passes now', () => {
    const row = rowFromJudged(judged({ transitions: [
      { id: 'a', from: 'fail', to: 'pass' },
      { id: 'b', from: 'pass', to: 'unjudged' },
      { id: 'c', from: 'pass', to: 'fail' },
      { id: 'd', from: 'unjudged', to: 'fail' },
    ] }), 'c3', 'c2');
    expect(row).toEqual({ state: 'done', against: 'c2', changes: [
      { id: 'c', from: 'pass', to: 'fail', kind: 'nowFails' },
      { id: 'd', from: 'unjudged', to: 'fail', kind: 'nowFails' },
      { id: 'b', from: 'pass', to: 'unjudged', kind: 'unknown' },
      { id: 'a', from: 'fail', to: 'pass', kind: 'nowPasses' },
    ] });
  });
  it('is done with no change when the backend reports none', () => {
    expect(rowFromJudged(judged({ transitions: undefined }), 'c3', 'c2')).toEqual({ state: 'done', against: 'c2', changes: [] });
  });
  it('does not take a judgement of another comparison as this one', () => {
    expect(rowFromJudged(judged({ against: undefined, transitions: [{ id: 'c', from: 'pass', to: 'fail' }] }), 'c3', 'c2').state).toBe('failed');
    expect(rowFromJudged(judged({ run: 'c9' }), 'c3', 'c2').state).toBe('failed');
  });
  it('drops a word the backend did not know that maps to no change', () => {
    expect(rowFromJudged(judged({ transitions: [{ id: 'x', from: 'unjudged', to: 'odd' as 'unjudged' }] }), 'c3', 'c2')).toEqual({ state: 'done', against: 'c2', changes: [] });
  });
});

describe('names and the comparison key', () => {
  const set: AssertionSet = { version: 1, assertions: [{ id: 'a', kind: 'no_half_duplex', name: 'Duplex' }, { id: 'b', kind: 'trunk_ends_agree' }] };
  it('names an assertion by its name, its rendering, or its id when gone', () => {
    expect(assertionLabel(set, 'a')).toBe('Duplex');
    expect(assertionLabel(set, 'b')).toContain('trunk');
    expect(assertionLabel(set, 'gone')).toBe('gone');
  });
  it('changes with the assertions judged', () => {
    expect(comparisonKey('c3', 'c2', set)).not.toBe(comparisonKey('c3', 'c2', emptySet()));
    expect(comparisonKey('c3', 'c2', set)).toBe(comparisonKey('c3', 'c2', JSON.parse(JSON.stringify(set))));
  });
});
