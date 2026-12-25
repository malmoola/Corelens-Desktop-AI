import { describe, expect, it } from 'vitest';
import { applyJob, isStopping, jobCount, jobLine, jobName, leavesRun } from './jobs';
import type { JobSnapshot } from './ipc';
import { readText } from './sourceText.fixture';

const snap = (over: Partial<JobSnapshot>): JobSnapshot => ({
  id: 1, kind: 'crawl', state: 'running', phase: 'Starting', done: 0, total: null, startedMs: 1_000, ...over,
});

describe('the running jobs', () => {
  it('replaces a job by id, appends a new one, and drops one that has ended', () => {
    let jobs = applyJob([], snap({ id: 2, kind: 'sweep' }));
    jobs = applyJob(jobs, snap({ id: 1 }));
    expect(jobs.map((j) => j.id)).toEqual([1, 2]);
    jobs = applyJob(jobs, snap({ id: 1, phase: 'Visiting 192.0.2.7', done: 3 }));
    expect(jobs.find((j) => j.id === 1)?.done).toBe(3);
    expect(jobs.length).toBe(2);
    jobs = applyJob(jobs, snap({ id: 2, kind: 'sweep', state: 'cancelled' }));
    expect(jobs.map((j) => j.id)).toEqual([1]);
    jobs = applyJob(jobs, snap({ id: 1, state: 'complete' }));
    expect(jobs).toEqual([]);
  });

  it('says that a job is stopping of the one that runs, not of one still winding down behind it', () => {
    const old = snap({ id: 1, kind: 'collect', state: 'stopping' });
    expect(isStopping([old], 'collect')).toBe(true);
    expect(isStopping([old, snap({ id: 2, kind: 'collect' })], 'collect')).toBe(false);
    expect(isStopping([old], 'crawl')).toBe(false);
  });

  it('says which job, ending, leaves a run for the lists of runs to show', () => {
    for (const kind of ['crawl', 'collect', 'backup', 'sweep'] as const) {
      expect(leavesRun(snap({ kind, state: 'complete' })), kind).toBe(true);
      // A run that was stopped is kept too, as far as it got.
      expect(leavesRun(snap({ kind, state: 'cancelled' })), kind).toBe(true);
      expect(leavesRun(snap({ kind, state: 'running' })), kind).toBe(false);
      expect(leavesRun(snap({ kind, state: 'stopping' })), kind).toBe(false);
    }
    for (const kind of ['meraki', 'icon-scan', 'sweep-identify', 'traceroute', 'trace-here', 'compare-live'] as const) {
      expect(leavesRun(snap({ kind, state: 'complete' })), kind).toBe(false);
    }
  });

  it('counts with a total when there is one and without when there is not', () => {
    expect(jobCount({ done: 4, total: null })).toBe('4');
    expect(jobCount({ done: 4, total: 254 })).toBe('4 of 254');
  });

  it('writes one line a person can read at a glance', () => {
    const line = jobLine(snap({ kind: 'backup', phase: 'Backing up', done: 2, total: 9, startedMs: 0 }), 75_000);
    expect(line).toBe('Backup · Backing up · 2 of 9 · 1 min');
    const stopping = jobLine(snap({ kind: 'sweep', phase: 'Sweeping', done: 10, total: 254, state: 'stopping', startedMs: 0 }), 5_000);
    expect(stopping).toBe('Sweep · Sweeping · 10 of 254 · 5 s · stopping');
    // The two kinds that used to run outside the registry.
    const meraki = jobLine(snap({ kind: 'meraki', phase: 'Backing up Branch', done: 1, total: 4, startedMs: 0 }), 3_000);
    expect(meraki).toBe('Meraki · Backing up Branch · 1 of 4 · 3 s');
    const scan = jobLine(snap({ kind: 'icon-scan', phase: 'Converting EMF/WMF', done: 40, total: 120, startedMs: 0 }), 3_000);
    expect(scan).toBe('Icon library · Converting EMF/WMF · 40 of 120 · 3 s');
    const snmp = jobLine(snap({ kind: 'sweep-identify', phase: 'Asking over SNMP', done: 12, total: 40, startedMs: 0 }), 9_000);
    expect(snmp).toBe('SNMP identification · Asking over SNMP · 12 of 40 · 9 s');
    const trace = jobLine(snap({ kind: 'traceroute', phase: 'Tracing to 192.0.2.9', done: 4, total: null, startedMs: 0 }), 12_000);
    expect(trace).toBe('Traceroute from a device · Tracing to 192.0.2.9 · 4 · 12 s');
    const live = jobLine(snap({ kind: 'compare-live', phase: 'Asking CORE-SW1', done: 1, total: 3, startedMs: 0 }), 4_000);
    expect(live).toBe('Comparison with a device · Asking CORE-SW1 · 1 of 3 · 4 s');
  });

  // The collector's header read "undefined · Collecting…".
  it('names a collection, and every kind the backend runs', () => {
    const line = jobLine(snap({ kind: 'collect', phase: 'Collecting 192.0.2.1', done: 1, total: 6, startedMs: 0 }), 6_000);
    expect(line).toBe('Collection · Collecting 192.0.2.1 · 1 of 6 · 6 s');
    const rust = readText('src-tauri/src/jobs.rs');
    const body = /pub enum Kind \{([\s\S]*?)\n\}/.exec(rust)?.[1] ?? '';
    const kinds = [...body.matchAll(/^\s{4}([A-Z]\w*),/gm)].map((m) => (m[1] ?? '').replace(/([a-z])([A-Z])/g, '$1-$2').toLowerCase());
    expect(kinds.length).toBeGreaterThan(5);
    for (const k of kinds) expect(jobName(k as JobSnapshot['kind']), k).toBeTruthy();
  });
});
