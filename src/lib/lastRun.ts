/**
 * The newest collection run whose result can be opened again.
 *
 * A finished run's result is handed to the review and lives in memory
 * until it is applied or the project is closed. After that the Discover tab
 * opened empty, and the run's result was a walk away: Advanced, the run
 * timeline, Build topology, Review and draw. The run itself is kept with
 * the project, so the tab names it and one press builds its result into
 * the review again, with the devices that failed and what was left out.
 *
 * Nothing here contacts a device: the run's kept tables are read.
 */
import { t } from '../i18n';
import { useStore } from '../state/store';
import { cutShort, withinOf } from './collectAgain';
import { failed, reasonFor, unreadLine } from './discoverRun';
import { crawlKeptLeftOut } from './crawlRun';
import { STOPPED, unreadReplies } from './discoverDevices';
import { ipc, type CollectionRunSummary } from './ipc';
import { leftOutLine } from './leftOut';
import { runName } from './runName';
import { runTold } from './runTimeline';

/** A run with a result to build: it reached for at least one device, is
 *  not a preview of a plan (which keeps no tables) and is not still going. */
export function openableRun(run: CollectionRunSummary): boolean {
  return !run.planOnly && run.status !== 'running' && run.devices > 0;
}

/** The newest run of a project's list that has a result to open, or none. */
export function lastOpenableRun(runs: readonly CollectionRunSummary[]): CollectionRunSummary | null {
  let newest: CollectionRunSummary | null = null;
  for (const run of runs) if (openableRun(run) && (!newest || run.startedMs > newest.startedMs)) newest = run;
  return newest;
}

/** When a run ended, or began where it never said it ended. */
export function runTime(run: Pick<CollectionRunSummary, 'startedMs' | 'finishedMs'>): number {
  return run.finishedMs ?? run.startedMs;
}

/**
 * The line that offers a kept run: named as the run is named everywhere,
 * by when it began, and counted as its own last line counted it and as its
 * result says when it is opened: the devices read, the ones that failed,
 * and for a run that did not finish the ones it was stopped on.
 */
export function offeredRunLine(run: CollectionRunSummary): string {
  const told = runTold(run);
  const said = { when: runName(run.startedMs), devices: t('plural.device', { count: told.read }), failed: told.failed };
  return run.status === 'finished' ? t('discover.lastRun', said) : t('discover.lastRunPartial', { ...said, partial: told.stopped });
}

/**
 * A kept run's result, handed to the review as a run that has just ended
 * hands its own: the whole topology, the devices that failed and why, and
 * what the run left out. `when` is the run's name: when it began, as the
 * window writes times. False when the project was left, or a run begun,
 * while it was being built: the result is then nobody's to show.
 */
export async function openRunResult(run: CollectionRunSummary, when: string = runName(run.startedMs)): Promise<boolean> {
  const project = useStore.getState().meta?.id;
  const [topo, detail] = await Promise.all([
    ipc.collectionTopology(run.id, { collapseBundles: true, collapseStacks: true, placeholders: true, minConfidence: 0 }),
    // Which devices failed is read where it can be; the result stands without it.
    ipc.collectionRun(run.id).catch(() => null),
  ]);
  const now = useStore.getState();
  if (!project || now.meta?.id !== project || now.discoverRun) return false;
  // What was left out is said of the run that was started, not of this one.
  crawlKeptLeftOut.set(0);
  // A device the run was stopped on did not fail: what it had answered is kept.
  const failures = (detail?.devices ?? [])
    .filter((d) => failed(d.failure))
    .map((d) => ({ address: d.host, reason: reasonFor(d.failure ?? '') }));
  const partial = (detail?.devices ?? []).filter((d) => d.failure === STOPPED).length;
  // Counted as a run that has just ended says it, and as the line that
  // offered it and the run timeline do: the devices it read to their end,
  // not the ones that failed, nor the placeholders, neighbours and ways
  // out the topology draws beside them. Where the run's devices cannot be
  // read, the run's own count of them.
  const read = detail ? detail.devices.filter((d) => !d.failure).length : runTold(run).read;
  const stopped = run.status === 'cancelled';
  const said = { when, devices: t('plural.device', { count: read }), failed: failures.length };
  const opened = stopped ? t('discover.lastRunOpenedStopped', { ...said, partial }) : t('discover.lastRunOpened', said);
  // A run the device limit cut short says so before anything else.
  const cut = leftOutLine(topo.leftOut);
  now.setPendingCrawlResult({
    devices: topo.devices,
    notVisited: topo.notVisited,
    label: [cut, opened, unreadLine(unreadReplies(detail?.devices ?? []))].filter(Boolean).join(' '),
    failures,
    leftOut: topo.leftOut,
    cancelled: cutShort(run) || undefined,
    within: withinOf(run),
    // Its tables are as old as the run, not as new as this press.
    readAt: runTime(run),
    reveal: true,
  });
  return true;
}
