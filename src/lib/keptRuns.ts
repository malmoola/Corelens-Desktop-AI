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
 * into the project. Asked again, the runs are listed again, so a run kept in
 * the meantime is counted.
 */
import { collectionRunOf } from './collectedPath';
import { ipc } from './ipc';
import type { IngestCandidate } from './ipamIngest';
import { crawlSightings, sweepSightings } from './ipamIngest';
import type { ObservedRun, Reconciled, RunKind } from './ipamSightings';
import { reconcile } from './ipamSightings';
import { kept } from './keptState';
import { onProjectLeft } from './projectLeft';
import { crawlRunNamed, runName } from './runName';

export interface KeptRun {
  id: string;
  at: number;
  kind: RunKind;
  /** Its name: when a collection run began, or when the others were taken. */
  named: string;
  /** What a person recognises it by: what a run was pointed at, a sweep's subnets. */
  label: string;
  complete: boolean;
  subnets?: string[];
}

/** Every kept run of a project, newest first. */
export async function listKeptRuns(projectId: string): Promise<KeptRun[]> {
  const [crawls, sweeps] = await Promise.all([ipc.listCrawlRuns(projectId), ipc.listSweepRuns(projectId)]);
  // A collection's run is kept as a crawl under its id; its own list says
  // when it began and what it was pointed at.
  const collections = crawls.some((c) => collectionRunOf(c.seed)) ? await ipc.listCollectionRuns(projectId).catch(() => []) : [];
  const runs: KeptRun[] = [];
  for (const c of crawls) {
    if (c.status === 'running') continue;
    const { name, from } = crawlRunNamed(c, collections);
    runs.push({
      id: c.id,
      at: c.takenAt,
      kind: collectionRunOf(c.seed) ? 'collection' : 'crawl',
      named: name,
      label: from,
      // A run written before runs had a status reads as complete.
      complete: (c.status ?? 'complete') === 'complete',
    });
  }
  for (const s of sweeps) {
    runs.push({ id: s.id, at: s.takenAt, kind: 'sweep', named: runName(s.takenAt), label: s.subnets.join(', '), complete: s.complete, subnets: s.subnets });
  }
  return runs.sort((a, b) => b.at - a.at);
}

/** Everything one kept run heard. */
export async function sightingsOf(run: KeptRun): Promise<IngestCandidate[]> {
  if (run.kind === 'sweep') return sweepSightings(await ipc.sweepRunHosts(run.id));
  return crawlSightings(await ipc.crawlRunResult(run.id));
}

/** The kept runs as one value: a run kept or let go changes it. */
export function runsKey(runs: readonly { id: string }[]): string {
  return runs.map((r) => r.id).join(' ');
}

/** The given runs with what each heard. A run that can no longer be read
 *  (pruned while this was reading) is left out rather than failing the rest. */
async function readRuns(runs: readonly KeptRun[]): Promise<ObservedRun[]> {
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

/** Every kept run with what it heard, and the key of the runs listed. */
export async function observedRuns(projectId: string): Promise<{ key: string; runs: ObservedRun[] }> {
  const runs = await listKeptRuns(projectId);
  return { key: runsKey(runs), runs: await readRuns(runs) };
}

export interface Sightings {
  /** Epoch milliseconds of the newest sighting, by address. */
  lastSeen: Map<string, number>;
  runs: number;
  /** When the runs were last listed; `seen:` counts back from here. */
  readAt: number;
  /** Which runs it was worked out from (`runsKey`). */
  key: string;
}

/** When each address was last heard, as last worked out for the open
 *  project; null until something asks. */
export const keptSightings = kept<Sightings | null>(() => null);

// A read that began in a project which has since been closed has nobody to
// tell: what it worked out is dropped, never shown to the next project.
let generation = 0;
onProjectLeft(() => {
  generation += 1;
});

/** Holds what a check worked out, for the filter's `seen:`. */
export function keepSightings(r: Reconciled, key: string): void {
  keptSightings.set({ lastSeen: new Map([...r.lastSeen].map(([a, s]) => [a, s.at])), runs: r.runsRead, readAt: Date.now(), key });
}

/** What the filter box does each time a query starts asking `seen:`: lists
 *  the kept runs, and reads them only when they are not the ones last read.
 *  A run kept since then is counted, and the days are counted from now. */
export async function loadSightings(projectId: string): Promise<void> {
  const began = generation;
  const runs = await listKeptRuns(projectId);
  const key = runsKey(runs);
  const held = keptSightings.get();
  if (began !== generation) return;
  if (held && held.key === key) {
    keptSightings.set({ ...held, readAt: Date.now() });
    return;
  }
  const observed = await readRuns(runs);
  if (began !== generation) return;
  keepSightings(reconcile([], observed), key);
}
