/**
 * A collection run as a person names it: by when it started, written the
 * way the window writes times, as the run timeline lists it. The run's id
 * (`col-…`) is what is kept and asked for; it is not a name anyone reads.
 *
 * To the second: a preview of a plan and the run after it, or a small
 * network collected twice, begin within one minute, and two runs must not
 * share a name wherever one is told from the other. One run begins at a
 * time, so no two share a second.
 */
import { t } from '../i18n';
import { useStore } from '../state/store';
import { collectionRunOf } from './collectedPath';
import { formatTime, withTimes } from './timeFormat';

export function runName(startedMs: number): string {
  return formatTime(startedMs, useStore.getState().settings.timeFormat, true);
}

/** The name of the run `id` among `runs`; a run not among them is "an earlier run". */
export function runNameOf(id: string, runs: readonly { id: string; startedMs: number }[], unknown: string): string {
  const r = runs.find((x) => x.id === id);
  return r ? runName(r.startedMs) : unknown;
}

/**
 * A run kept among the crawls, as the lists that offer one name it. One
 * built from a collection run is that run: named by when it began and by
 * what it was pointed at, not by the seed it is kept under, which is the
 * collection run's id. A crawl is named by when it was taken and its seed.
 */
export function crawlRunNamed(
  r: { takenAt: number; seed: string },
  collections: readonly { id: string; startedMs: number; seed: string }[],
): { name: string; from: string } {
  const id = collectionRunOf(r.seed);
  if (!id) return { name: runName(r.takenAt), from: r.seed };
  const run = collections.find((c) => c.id === id);
  return { name: runName(run?.startedMs ?? r.takenAt), from: run?.seed || t('runs.aCollection') };
}

/** A run by its id, as the backend's sentences name one, at their start
 *  too: one collected (`col-…`), one crawled, one imported (`imp-…`). */
const RUN_ID = /\b((?:collection |discovery )?run) ((?:col|crawl|imp)-[\w-]*\w)/gi;

/**
 * A sentence from the backend with its runs named as a person names them:
 * "no address of run col-…" becomes "no address of the run of" and when it
 * began. The backend writes for assistants too, which ask for a run by its
 * id. A run not among `runs` is called `unknown`. A time it gives, a run's
 * or a reply's, is written as the window writes times.
 */
export function withRunNames(text: string, runs: readonly { id: string; startedMs: number }[], unknown: string): string {
  const named = text.replace(RUN_ID, (_whole, word: string, id: string) =>
    t(/^[A-Z]/.test(word) ? 'run.namedFirst' : 'run.named', { when: runNameOf(id, runs, unknown) }));
  return withTimes(named, useStore.getState().settings.timeFormat);
}
