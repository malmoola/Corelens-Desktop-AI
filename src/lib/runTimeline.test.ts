import { describe, expect, it } from 'vitest';

import type { CollectionRunSummary, SourcedDiff, TimelineRun } from './ipc';
import { askContext, changeSummary, citeLabel, countedPast, runCounts, runTold, tick, timelineRows, withCounted, type TimelineRow } from './runTimeline';

describe('the timeline rows', () => {
  const listed = (id: string, startedMs: number, status = 'done'): CollectionRunSummary => ({ id, projectId: 'p', seed: '192.0.2.1', startedMs, finishedMs: startedMs + 1, status, planOnly: false, diagnosticDir: null, source: 'live', devices: 2 });
  const counted = (id: string, startedMs: number): TimelineRun => ({ id, startedMs, finishedMs: startedMs + 1, status: 'done', source: 'live', planOnly: false, devices: 2, mark: { knownGood: true, pinned: false, note: '', markedAt: 1 }, changes: null });
  it('lists every run the project lists while the timeline has not answered or has failed', () => {
    const rows = timelineRows(null, [listed('col-0', 1), listed('col-1', 2)]);
    expect(rows.map((r) => r.id)).toEqual(['col-1', 'col-0']);
    expect(rows.every((r) => !r.counted && r.mark === null)).toBe(true);
  });
  it('takes marks and counts from the timeline where it has the run, and the status from the list', () => {
    const rows = timelineRows([{ ...counted('col-0', 1), status: 'running' }], [listed('col-0', 1), listed('col-1', 2, 'running')]);
    expect(rows.map((r) => [r.id, r.counted, r.status, r.mark?.knownGood ?? null])).toEqual([['col-1', false, 'running', null], ['col-0', true, 'done', true]]);
  });
  it('keeps a run only the timeline has', () => {
    expect(timelineRows([counted('col-3', 9)], []).map((r) => [r.id, r.counted])).toEqual([['col-3', true]]);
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
    const c = citeLabel(cite, 'reply', 'SW-A');
    expect(c.text).toBe('SW-A · show interfaces trunk');
    expect(c.title).toContain('2025-08-24');
  });
  it('writes the time the way it is told to, as the screen does from the Times setting', () => {
    const c = citeLabel(cite, 'reply', 'SW-A', (ms) => `at-${ms}`);
    expect(c.title).toBe('SW-A: show interfaces trunk · reply at-1756000000000');
    // Told nothing, it is UTC to the second, and says so.
    expect(citeLabel(cite, 'import', 'SW-A').title).toMatch(/imported 2025-08-24 \d{2}:\d{2}:\d{2} UTC/);
    expect(citeLabel({ ...cite, at: null }, 'reply', 'SW-A', () => 'never asked').title).toBe('SW-A: show interfaces trunk');
    // On the screen and in an export the device is named as the comparison
    // names it, and the run is the side the cite is on: neither id is shown.
    const shown = citeLabel({ ...cite, deviceId: 'dev-192-0-2-10' }, 'reply', 'SW-A', (ms) => `at-${ms}`);
    expect(shown.text).toBe('SW-A · show interfaces trunk');
    expect(shown.title).not.toMatch(/dev-192|col-1/);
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

describe('a run on the timeline in words', () => {
  const row = (over: Partial<TimelineRow> = {}): TimelineRow => ({
    id: 'col-1', startedMs: 1, finishedMs: 2, status: 'finished', source: 'live', planOnly: false, devices: 7, failed: 0, mark: null, changes: null, known: true, counted: true, ...over,
  });
  it('says what each count counts, and in the right number', () => {
    const changes = { previous: 'col-0', counts: [{ kind: 'link' as const, new: 0, lost: 0, changed: 0 }], facts: { changed: 21, new: 1 } };
    expect(changeSummary(row({ changes }))).toBe('Since the run before: the devices, links, neighbours, routes and overlays found are the same; 22 facts of the tables read changed');
    expect(changeSummary(row({ changes: { ...changes, counts: [{ kind: 'link' as const, new: 0, lost: 1, changed: 0 }], facts: {} } }))).toBe('Since the run before: 1 change to the devices, links, neighbours, routes or overlays found; no fact of the tables read changed');
  });
  it('names the run counted against where one that did not finish came between, and compares no pair with a stopped run', () => {
    const changes = { previous: 'col-0', counts: [{ kind: 'link' as const, new: 0, lost: 0, changed: 0 }], facts: {} };
    const [last, stopped, first] = [row({ id: 'col-2', startedMs: 3, changes }), row({ id: 'col-1', startedMs: 2, status: 'cancelled', changes }), row({ id: 'col-0', startedMs: 1 })];
    expect(countedPast([last, stopped, first], last)?.id).toBe('col-0');
    expect(changeSummary(last, '10:00')).toBe('unchanged since the run of 10:00, the last before it that finished');
    expect(changeSummary({ ...last, changes: { ...changes, facts: { changed: 1 } } }, '10:00')).toBe('Since the run of 10:00, the last before it that finished: the devices, links, neighbours, routes and overlays found are the same; 1 fact of the tables read changed');
    // The run before is the one it is counted against: said as that.
    expect(countedPast([last, stopped, first], stopped)).toBeNull();
    expect(countedPast([last, first], last)).toBeNull();
    expect(changeSummary(row())).toBe('no earlier run that finished to compare it with');
  });
  it('says of a run counted against one of its own scope, or of another, which it is, and of one cut short that it was', () => {
    const none = [{ kind: 'link' as const, new: 0, lost: 0, changed: 0 }];
    const small = row({ id: 'col-1', startedMs: 2, devices: 2, changes: { previous: 'col-0', scope: 'other', counts: [{ kind: 'device', new: 0, lost: 5, changed: 0 }], facts: {} } });
    const again = row({ id: 'col-2', startedMs: 3, changes: { previous: 'col-0', scope: 'same', counts: none, facts: {} } });
    const rows = [again, small, row({ id: 'col-0', startedMs: 1 })];
    // The run between them finished, and was pointed elsewhere.
    expect(countedPast(rows, again)?.id).toBe('col-0');
    expect(changeSummary(again, '10:00')).toBe('unchanged since the run of 10:00, the last finished one pointed at the same devices');
    // Named though it is the run before: the line is about how the two differ.
    expect(countedPast(rows, small)?.id).toBe('col-0');
    expect(changeSummary(small, '10:00')).toMatch(/^Pointed at other devices than the run of 10:00, .*so what only one of them read is counted: 5 changes/);
    const stopped = { ...again, status: 'cancelled', changes: { ...again.changes!, facts: { changed: 889 } } };
    expect(changeSummary(stopped, '10:00')).toMatch(/^Stopped before it finished, so some of this may only not have been read\. Since the run of 10:00/);
  });
  it('lists a run whose changes are still being counted with its mark, and takes its counts as they come', () => {
    const mark = { knownGood: true, pinned: false, note: '', markedAt: 1 };
    const run = { ...row({ mark, pending: true }) };
    const timeline = { runs: [run], pinned: 0, maxPinned: 20, keptRuns: 10 };
    expect(timelineRows(timeline.runs, undefined)[0]).toMatchObject({ known: true, counted: false, mark });
    const changes = { previous: 'col-0', counts: [], facts: {} };
    // The mark was taken off while it was being counted: the count brings no old one back.
    const now = withCounted({ ...timeline, runs: [{ ...run, mark: null }] }, { ...run, changes, pending: undefined });
    expect(timelineRows(now.runs, undefined)[0]).toMatchObject({ known: true, counted: true, mark: null, changes });
  });
  it('counts each device of a run once, as the run said when it ended: read, failed, stopped on', () => {
    // Two devices the run has something from: one read, one that answered
    // and then failed. It is told as the run's own last line told it.
    expect(runCounts(row({ devices: 2, read: 1, failed: 1 }))).toBe('1 device read · 1 failed');
    expect(runCounts(row({ devices: 1, read: 1 }))).toBe('1 device read');
    // A login refused, a platform not recognised: failed, and nothing is
    // said about what answered.
    expect(runCounts(row({ devices: 0, read: 0, failed: 1 }))).toBe('0 devices read · 1 failed');
    expect(runCounts(row({ devices: 2, read: 0, failed: 0, stopped: 2 }))).toBe('0 devices read · 2 stopped part-way');
    expect(runCounts(row({ devices: 3, read: 1, failed: 2, stopped: 1 }))).toBe('1 device read · 2 failed · 1 stopped part-way');
    // An answer that does not say how many were read to their end.
    expect(runCounts(row({ devices: 5 }))).toBe('5 devices read');
    // A plan alone read nothing: its devices are planned.
    expect(runCounts(row({ devices: 7, planOnly: true }))).toBe('7 devices planned');
    expect(runTold({ devices: 3, read: 1, failed: 2, stopped: 1 })).toEqual({ read: 1, failed: 2, stopped: 1 });
  });
  it('takes a run\'s counts from the list, where they are known before the timeline has answered', () => {
    const listed: CollectionRunSummary = { id: 'col-1', projectId: 'p', seed: '192.0.2.1', startedMs: 1, finishedMs: 2, status: 'cancelled', planOnly: false, diagnosticDir: null, source: 'live', devices: 2, read: 1, failed: 3, stopped: 1 };
    expect(runCounts(timelineRows(null, [listed])[0]!)).toBe('1 device read · 3 failed · 1 stopped part-way');
  });
  it('unticks the earlier of two runs when a third is ticked, and says which', () => {
    expect(tick([], 'a')).toEqual({ picked: ['a'], dropped: null });
    expect(tick(['a', 'b'], 'c')).toEqual({ picked: ['b', 'c'], dropped: 'a' });
    expect(tick(['a', 'b'], 'a')).toEqual({ picked: ['b'], dropped: null });
  });
});
