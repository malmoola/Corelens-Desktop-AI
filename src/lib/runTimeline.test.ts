import { describe, expect, it } from 'vitest';

import type { SourcedDiff, TimelineRun } from './ipc';
import { askContext, citeLabel, knownGoodBefore, newestComparable } from './runTimeline';

const run = (id: string, startedMs: number, over: Partial<TimelineRun> = {}): TimelineRun => ({
  id, startedMs, finishedMs: startedMs + 1, status: 'finished', source: 'live', planOnly: false, devices: 2, mark: null, changes: null, ...over,
});
const good = { knownGood: true, pinned: false, note: '', markedAt: 1 };

describe('the baseline for what changed since it worked', () => {
  const runs = [run('c3', 300), run('c2', 200, { mark: good }), run('c1', 100, { mark: good }), run('c0', 50)];
  it('is the newest known-good run before the target', () => {
    expect(knownGoodBefore(runs, 'c3')?.id).toBe('c2');
    expect(knownGoodBefore(runs, 'c2')?.id).toBe('c1');
  });
  it('is none when nothing earlier is marked, and never guessed', () => {
    expect(knownGoodBefore(runs, 'c1')).toBeNull();
    expect(knownGoodBefore([run('a', 2), run('b', 1)], 'a')).toBeNull();
    expect(knownGoodBefore(runs, 'missing')).toBeNull();
  });
  it('picks the newest run that collected something by default', () => {
    expect(newestComparable([run('p', 500, { planOnly: true }), ...runs])?.id).toBe('c3');
  });
});

describe('cites and the assistant context', () => {
  const cite = { run: 'col-1', deviceId: 'SW-A', command: 'show interfaces trunk', seq: 3, at: 1756000000000 };
  const diff = {
    before: { id: 'col-0', source: 'live', atKind: 'reply' }, after: { id: 'col-1', source: 'live', atKind: 'reply' }, citedTo: 'command',
    changes: [], counts: [], notVisited: [], coverage: [], withheld: [],
    facts: [{ device: 'SW-A', table: 'trunk', key: 'Po13', change: 'changed', columns: [{ column: 'allowed_vlans', before: '10,30', after: '10' }], beforeCite: [cite], afterCite: [cite] }],
  } as SourcedDiff;
  it('labels a chip with device and command and a title with the time', () => {
    const c = citeLabel(cite, 'reply');
    expect(c.text).toBe('SW-A · show interfaces trunk');
    expect(c.title).toContain('2025-08-24');
  });
  it('states each fact with its command on both sides', () => {
    const text = askContext(diff);
    expect(text).toContain('SW-A trunk Po13: changed (allowed_vlans: 10,30 -> 10)');
    expect(text).toContain('before: SW-A "show interfaces trunk"');
  });
  it('caps the facts it lists', () => {
    const many = { ...diff, facts: Array.from({ length: 30 }, () => diff.facts[0]) } as SourcedDiff;
    expect(askContext(many)).toContain('and 10 more facts');
  });
});
