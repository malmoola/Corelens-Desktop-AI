/**
 * Intent transitions on the run timeline: for each run, the assertions whose
 * verdict is not what it was in the run before it that can be checked.
 *
 * Corelens keeps no verdict: a run is kept and judging it again gives the
 * same answer. So a row's transitions come from `intent_evaluate` with
 * `against`, the same read-only call the intent panel makes, which judges
 * both runs from what they hold and says which verdicts changed. Nothing
 * here works the change out again; it only says what the backend's
 * transitions are and which run each row is compared with.
 *
 * A run that cannot be checked, or has no earlier run that can, shows no
 * transition and says why. A verdict that is not judged is Unknown, and a
 * change to it is never shown as a pass.
 */
import type { AssertionSet, Judged, Transition } from './assertions';
import { checkableBefore, whyNotCheckable, type NotCheckable, type RunLike } from './runChoice';

/** What a change came to: fails now, passes now, or is now unknown. */
export type TransitionKind = 'nowFails' | 'nowPasses' | 'unknown';
export type VerdictWord = 'pass' | 'fail' | 'unjudged';
/** One assertion whose verdict changed against the run before. */
export type RowChange = { id: string; from: VerdictWord; to: VerdictWord; kind: TransitionKind };

/** A row's intent transitions, or why it has none. */
export type RowIntents =
  | { state: 'notCheckable'; why: NotCheckable }
  | { state: 'noEarlier' }
  | { state: 'checking'; against: string }
  | { state: 'failed'; against: string; problem: string }
  | { state: 'done'; against: string; changes: RowChange[] };

/** Which run a row is compared with, or why it is compared with none. */
export type Comparison = { state: 'compare'; against: string } | { state: 'notCheckable'; why: NotCheckable } | { state: 'noEarlier' };

/** The run `id` is compared with: the newest earlier run that can be checked, as the intent panel takes it. */
export function comparisonFor(runs: RunLike[], id: string): Comparison {
  const run = runs.find((r) => r.id === id);
  if (!run) return { state: 'noEarlier' };
  const why = whyNotCheckable(run);
  if (why) return { state: 'notCheckable', why };
  const before = checkableBefore(runs, id);
  return before ? { state: 'compare', against: before.id } : { state: 'noEarlier' };
}

/** A verdict word as the backend gives it; anything else is Unknown, never a pass. */
export function verdictWord(v: string): VerdictWord {
  return v === 'pass' || v === 'fail' ? v : 'unjudged';
}

/** What a transition came to. Only a verdict that is a pass now reads as one. */
export function transitionKind(tr: Pick<Transition, 'to'>): TransitionKind {
  const to = verdictWord(tr.to);
  return to === 'fail' ? 'nowFails' : to === 'pass' ? 'nowPasses' : 'unknown';
}

const ORDER: Record<TransitionKind, number> = { nowFails: 0, unknown: 1, nowPasses: 2 };

/**
 * A row's transitions from the backend's judgement of `run` against
 * `against`: what fails now first, then what became unknown, then what
 * passes now. A judgement that is not of that comparison shows nothing as
 * changed and says so.
 */
export function rowFromJudged(judged: Judged, run: string, against: string): RowIntents {
  if (judged.run !== run || judged.against !== against) return { state: 'failed', against, problem: `the answer was not for ${run} against ${against}` };
  const changes = (judged.transitions ?? []).map((tr) => ({ id: tr.id, from: verdictWord(tr.from), to: verdictWord(tr.to), kind: transitionKind(tr) }));
  return rowFromChanges(against, changes);
}

/** A row from changes already known, one per assertion or none: what fails now first, then what became unknown, then what passes now. */
export function rowFromChanges(against: string, changes: (RowChange | null | undefined)[]): RowIntents {
  const real = changes.filter((c): c is RowChange => !!c && c.from !== c.to).sort((a, b) => ORDER[a.kind] - ORDER[b.kind]);
  return { state: 'done', against, changes: real };
}

/**
 * The cache key of one assertion's verdict change in one comparison: the
 * project, the run, the run before, the set's version and the assertion as
 * written. Each assertion is judged on its own, so a set that gains or loses
 * one keeps what was judged for the others; an edited assertion is a new key.
 */
export function changeKey(project: string, run: string, against: string, set: Pick<AssertionSet, 'version'>, assertion: AssertionSet['assertions'][number]): string {
  return [project, run, against, String(set.version), JSON.stringify(assertion)].join('\u0000');
}
