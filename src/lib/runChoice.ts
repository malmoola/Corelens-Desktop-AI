/**
 * Which run the intent checks and the what-if act on. The Collect tab has
 * one run in focus, chosen on the run timeline; both panels take it from
 * there rather than keeping a picker of their own. A run that planned its
 * commands only, reached no device or is still running holds nothing to
 * judge or model: it can still be chosen on the timeline, but the panels
 * say why it cannot be checked and check nothing, never quietly using
 * another run in its place. With no run in focus they act on the newest
 * run that can be checked.
 */

/** What the choice needs of a run: a collection run summary or a timeline row. */
export type RunLike = { id: string; startedMs: number; status: string; planOnly: boolean; devices: number };

/** Why a run holds nothing to check. */
export type NotCheckable = 'planOnly' | 'noDevices' | 'running';

/** Why `r` cannot be checked, or null when it can. */
export function whyNotCheckable(r: RunLike): NotCheckable | null {
  if (r.status === 'running') return 'running';
  if (r.planOnly) return 'planOnly';
  if (r.devices <= 0) return 'noDevices';
  return null;
}

/** The runs a check can be made over, newest first. */
export function checkableRuns<T extends RunLike>(runs: T[]): T[] {
  return runs.filter((r) => whyNotCheckable(r) === null).sort((a, b) => b.startedMs - a.startedMs);
}

/** The run to check, or the run in focus that cannot be checked and why. */
export type RunChoice<T> =
  | { run: T; newest: boolean; refused: null }
  | { run: null; newest: false; refused: { id: string; why: NotCheckable; startedMs: number } | null };

/**
 * The run the panels act on: the run in focus when it can be checked; none,
 * with why, when it cannot; the newest that can be when none is in focus
 * (or the one in focus is no longer listed).
 */
export function runForCheck<T extends RunLike>(runs: T[], selected: string | null | undefined): RunChoice<T> {
  const focus = selected ? runs.find((r) => r.id === selected) : undefined;
  if (focus) {
    const why = whyNotCheckable(focus);
    return why ? { run: null, newest: false, refused: { id: focus.id, why, startedMs: focus.startedMs } } : { run: focus, newest: false, refused: null };
  }
  const newest = checkableRuns(runs)[0];
  return newest ? { run: newest, newest: true, refused: null } : { run: null, newest: false, refused: null };
}

/** The newest run that can be checked and started before `id`; null when there is none. */
export function checkableBefore<T extends RunLike>(runs: T[], id: string): T | null {
  const at = runs.find((r) => r.id === id);
  if (!at) return null;
  return checkableRuns(runs).find((r) => r.id !== id && r.startedMs < at.startedMs) ?? null;
}

/**
 * The newest run before `id` that can be checked and ran to its end: what a
 * run is compared with. A run that was stopped says nothing of what it did
 * not get to, and the run after it would be told as having changed all of it.
 */
export function finishedBefore<T extends RunLike>(runs: T[], id: string): T | null {
  return checkableBefore(runs.filter((r) => r.id === id || r.status === 'finished'), id);
}
