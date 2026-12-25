/**
 * The running jobs as the window keeps them.
 *
 * `jobs.rs` reports every change to any job on one event. This is the pure
 * half: fold a snapshot into the list, drop a job once it has ended, and
 * say what a job's header should read. The store calls it; nothing here
 * touches React.
 */
import type { JobKind, JobSnapshot } from './ipc';
import { t } from '../i18n';

/** A snapshot folded into the list: replaced by id, appended when new, and
 *  removed once the job has ended — an ended job is history, not a job. */
export function applyJob(jobs: readonly JobSnapshot[], snapshot: JobSnapshot): JobSnapshot[] {
  const rest = jobs.filter((j) => j.id !== snapshot.id);
  if (snapshot.state === 'complete' || snapshot.state === 'cancelled') return rest;
  return [...rest, snapshot].sort((a, b) => a.id - b.id);
}

/** The jobs that keep a run of what they did: a crawl, a collection, a
 *  backup, a sweep. */
const KEEPS_A_RUN: ReadonlySet<JobKind> = new Set(['crawl', 'collect', 'backup', 'sweep']);

/** Whether this is the end of a job that leaves a run behind, finished or
 *  stopped: the moment a list of the project's runs is out of date. */
export function leavesRun(snapshot: Pick<JobSnapshot, 'kind' | 'state'>): boolean {
  return (snapshot.state === 'complete' || snapshot.state === 'cancelled') && KEEPS_A_RUN.has(snapshot.kind);
}

/** What the job is called, for a header. */
export function jobName(kind: JobKind): string {
  switch (kind) {
    case 'crawl':
      return t('jobs.kind.crawl');
    case 'backup':
      return t('jobs.kind.backup');
    case 'sweep':
      return t('jobs.kind.sweep');
    case 'meraki':
      return t('jobs.kind.meraki');
    case 'icon-scan':
      return t('jobs.kind.iconScan');
    // The catalog-driven collection.
    case 'collect':
      return t('jobs.kind.collect');
    // The SNMP step after a sweep.
    case 'sweep-identify':
      return t('jobs.kind.sweepIdentify');
    // A device's own traceroute, over its SSH session.
    case 'traceroute':
      return t('jobs.kind.traceroute');
    // This computer's own traceroute.
    case 'trace-here':
      return t('jobs.kind.traceHere');
    // One capture against what its device answers now.
    case 'compare-live':
      return t('jobs.kind.compareLive');
  }
}

/** Whether the job of a kind that is running now was told to stop: the
 *  newest of it. One that is still winding down while the next runs says
 *  nothing of that one. */
export function isStopping(jobs: readonly JobSnapshot[], kind: JobKind): boolean {
  return jobs.filter((j) => j.kind === kind).at(-1)?.state === 'stopping';
}

/** `n of total` where the total is known, `n` where it is not. */
export function jobCount(job: Pick<JobSnapshot, 'done' | 'total'>): string {
  return job.total == null ? String(job.done) : t('jobs.count', { done: job.done, total: job.total });
}

/** The header line: name · phase · count · elapsed. */
export function jobLine(job: JobSnapshot, nowMs: number): string {
  const secs = Math.max(0, Math.floor((nowMs - job.startedMs) / 1000));
  const elapsed = secs < 60 ? t('jobs.elapsedSeconds', { count: secs }) : t('jobs.elapsedMinutes', { count: Math.floor(secs / 60) });
  const state = job.state === 'stopping' ? ` · ${t('jobs.stopping')}` : '';
  return `${jobName(job.kind)} · ${job.phase} · ${jobCount(job)} · ${elapsed}${state}`;
}
