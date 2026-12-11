/**
 * The runs a project keeps, read for what they heard.
 *
 * Three kinds, from two places: a crawl and a collection run's topology are
 * both kept as crawls (a collection's is the one whose seed names it), and a
 * ping sweep is kept on its own. Each is listed newest first and read only
 * when it is wanted. A run still going is left out: half of one is not a
 * picture of anything yet.
 *
 * What the register worked out from them, when each address was last
 * heard, is held here for the open project only, so the filter can ask
 * `seen:<30d`, and let go of when the project is closed. It is never written
 * into the project.
 */
import { ipc } from './ipc';
import type { IngestCandidate } from './ipamIngest';
import { crawlSightings, sweepSightings } from './ipamIngest';
import type { ObservedRun, Reconciled, RunKind } from './ipamSightings';
import { reconcile } from './ipamSightings';
import { kept } from './keptState';

export interface KeptRun {
  id: string;
  at: number;
  kind: RunKind;
  /** What a person recognises it by: a crawl's seed, a sweep's subnets. */
  label: string;
  complete: boolean;
  subnets?: string[];
}

/** Every kept run of a project, newest first. */
export async function listKeptRuns(projectId: string): Promise<KeptRun[]> {
  const [crawls, sweeps] = await Promise.all([ipc.listCrawlRuns(projectId), ipc.listSweepRuns(projectId)]);
  const runs: KeptRun[] = [];
  for (const c of crawls) {
    if (c.status === 'running') continue;
    const collection = c.seed.startsWith('collection ');
    runs.push({
      id: c.id,
      at: c.takenAt,
      kind: collection ? 'collection' : 'crawl',
      label: collection ? c.seed.slice('collection '.length) : c.seed,
      // A run written before runs had a status reads as complete.
      complete: (c.status ?? 'complete') === 'complete',
    });
  }
  for (const s of sweeps) {
    runs.push({ id: s.id, at: s.takenAt, kind: 'sweep', label: s.subnets.join(', '), complete: s.complete, subnets: s.subnets });
  }
  return runs.sort((a, b) => b.at - a.at);
}

/** Everything one kept run heard. */
export async function sightingsOf(run: KeptRun): Promise<IngestCandidate[]> {
  if (run.kind === 'sweep') return sweepSightings(await ipc.sweepRunHosts(run.id));
  return crawlSightings(await ipc.crawlRunResult(run.id));
}

/** Every kept run with what it heard. A run that can no longer be read
 *  (pruned while this was reading) is left out rather than failing the rest. */
export async function observedRuns(projectId: string): Promise<ObservedRun[]> {
  const runs = await listKeptRuns(projectId);
  const read = await Promise.all(
    runs.map(async (r): Promise<ObservedRun | null> => {
      try {
        return { id: r.id, at: r.at, kind: r.kind, complete: r.complete, ...(r.subnets ? { subnets: r.subnets } : {}), sightings: await sightingsOf(r) };
      } catch {
        return null;
      }
    }),
  );
  return read.filter((r): r is ObservedRun => r !== null);
}

/** When each address was last heard, as last worked out for the open
 *  project; null until something asks. */
export const keptSightings = kept<{ lastSeen: Map<string, number>; runs: number; readAt: number } | null>(() => null);

/** Holds what a check worked out, for the filter's `seen:`, which counts
 *  its days back from when the runs were read. */
export function keepSightings(r: Reconciled): void {
  keptSightings.set({ lastSeen: new Map([...r.lastSeen].map(([a, s]) => [a, s.at])), runs: r.runsRead, readAt: Date.now() });
}

/** Reads the kept runs for when each address was last heard: what the
 *  filter box does the first time a query asks `seen:`. */
export async function loadSightings(projectId: string): Promise<void> {
  keepSightings(reconcile([], await observedRuns(projectId)));
}
