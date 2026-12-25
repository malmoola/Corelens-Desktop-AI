/**
 * Pure helpers for the run timeline: its rows, the cite chips of a fact, and
 * the plain text handed to the assistant about two runs compared. Which run
 * "what changed since it last worked" is compared with is the backend's to
 * say. Nothing here reads the backend.
 */
import { t } from '../i18n';
import { cutShort } from './collectAgain';
import type { CollectionRunSummary, CommandCite, RunTimeline, SourcedDiff, SourcedFact, TimelineRun } from './ipc';
import { checkableBefore, type RunLike } from './runChoice';

/** A timeline row; `known` is false where its marks are not known yet, and
 *  `counted` where its change counts are not. */
export type TimelineRow = TimelineRun & { known: boolean; counted: boolean };

/**
 * The rows the timeline draws, newest first: every run the project lists,
 * with its marks and change counts from the timeline's last answer where that
 * answer has the run. The list is the cheap read and is there before the
 * timeline, which counts changes for every pair of runs, has answered, or
 * after it failed; a run is never unchoosable for want of its counts. A run
 * only the timeline has is kept too.
 */
export function timelineRows(timeline: TimelineRun[] | null, listed: CollectionRunSummary[] | undefined): TimelineRow[] {
  const known = new Map((timeline ?? []).map((r) => [r.id, r]));
  const rows: TimelineRow[] = (listed ?? []).map((l) => {
    const t = known.get(l.id);
    return { id: l.id, startedMs: l.startedMs, finishedMs: l.finishedMs, status: l.status, source: l.source, planOnly: l.planOnly, devices: l.devices, read: l.read ?? t?.read, failed: l.failed ?? t?.failed ?? 0, stopped: l.stopped ?? t?.stopped ?? 0, mark: t?.mark ?? null, changes: t?.changes ?? null, known: !!t, counted: !!t && !t.pending };
  });
  const have = new Set(rows.map((r) => r.id));
  for (const r of timeline ?? []) if (!have.has(r.id)) rows.push({ ...r, known: true, counted: !r.pending });
  return rows.sort((a, b) => b.startedMs - a.startedMs);
}

/**
 * What changed against the last run before it that ran to its end, in words.
 * `passed` names that run by its time where it is not the run just before:
 * nothing is counted against a run that was stopped, nor against one
 * pointed at other devices while there is one pointed at the same, and "the
 * run before" would be taken for it. Where the two were pointed at different
 * devices, or this one was cut short, the line says so first: what it lists
 * as changed may only not have been asked.
 */
export function changeSummary(r: TimelineRow, passed?: string | null): string {
  if (!r.counted) return t('timeline.notCounted');
  if (!r.changes) return t('timeline.noBaseline');
  const n = r.changes.counts.reduce((s, c) => s + c.new + c.lost + c.changed, 0);
  const facts = Object.entries(r.changes.facts).reduce((s, [, v]) => s + (v ?? 0), 0);
  const other = r.changes.scope === 'other';
  if (n + facts === 0) return passed ? t(other ? 'timeline.unchangedOther' : r.changes.scope === 'same' ? 'timeline.unchangedSame' : 'timeline.unchangedPast', { run: passed }) : t('timeline.unchanged');
  // What was found (devices, links and the rest) and the table facts read
  // are counted apart, and each says what it counts.
  const found = n ? t('timeline.foundChanged', { count: n }) : t('timeline.foundSame');
  const read = facts ? t('timeline.factsChanged', { count: facts }) : t('timeline.factsSame');
  const line = passed
    ? t(other ? 'timeline.sinceOther' : r.changes.scope === 'same' ? 'timeline.sinceSame' : 'timeline.sincePast', { run: passed, found, facts: read })
    : t('timeline.since', { found, facts: read });
  return cutShort(r) && r.status !== 'running' ? `${t('timeline.cutShort')} ${line}` : line;
}

/** The timeline with one more run counted. */
export function withCounted(timeline: RunTimeline, run: TimelineRun): RunTimeline {
  // Its counts only: a mark set while it was being counted stays.
  return { ...timeline, runs: timeline.runs.map((r) => (r.id === run.id ? { ...r, changes: run.changes, pending: run.pending } : r)) };
}

/** The run a row's changes are counted against, where it is not the run
 *  before, or was pointed at other devices; none where it is neither. */
export function countedPast<R extends RunLike & { changes: TimelineRun['changes'] }>(rows: readonly R[], r: R): R | null {
  const against = r.changes && rows.find((x) => x.id === r.changes!.previous);
  if (!against) return null;
  return r.changes!.scope !== 'other' && checkableBefore([...rows], r.id)?.id === against.id ? null : against;
}

/**
 * What a run's devices came to, each device once: the ones read to their
 * end, the ones that failed, the ones the run was stopped on. The same
 * three counts the run's own last line gave when it ended and its result
 * gives when it is opened again, so a run is never 2 devices in one place
 * and 1 device, 1 failed in another. A device that had answered something
 * before it failed is one that failed here as it is there.
 */
export function runTold(r: { devices: number; read?: number; failed?: number; stopped?: number }): { read: number; failed: number; stopped: number } {
  // An answer that does not say how many were read to their end: the
  // devices the run has anything from.
  return { read: r.read ?? r.devices, failed: r.failed ?? 0, stopped: r.stopped ?? 0 };
}

/** Those counts as the timeline writes them. A run that only planned read
 *  no device: each was recognised and its commands planned. */
export function runCounts(r: { devices: number; read?: number; failed?: number; stopped?: number; planOnly?: boolean }): string {
  const told = runTold(r);
  const parts = [t(r.planOnly ? 'timeline.devicesPlanned' : 'timeline.devices', { count: told.read })];
  if (told.failed) parts.push(t('timeline.failed', { count: told.failed }));
  if (told.stopped) parts.push(t('timeline.stopped', { count: told.stopped }));
  return parts.join(' · ');
}

/** Two runs are compared at a time: ticking a third unticks the earlier
 *  of the two, and says which. */
export function tick(picked: readonly string[], id: string): { picked: string[]; dropped: string | null } {
  if (picked.includes(id)) return { picked: picked.filter((x) => x !== id), dropped: null };
  if (picked.length < 2) return { picked: [...picked, id], dropped: null };
  return { picked: [picked[1]!, id], dropped: picked[0]! };
}

/** An instant in UTC to the second, where nothing says how to write it. */
const utc = (ms: number) => new Date(ms).toISOString().replace('T', ' ').slice(0, 19) + ' UTC';

/** A cite as a chip: the device by the name the comparison gives it, the
 *  command, and when the reply arrived (or the import ran), written with
 *  `write`: on the screen, the Times setting. Neither the id the run keeps
 *  the device under nor the run's own is shown: the side the cite is on
 *  says which run. */
export function citeLabel(
  c: CommandCite,
  atKind: 'reply' | 'import',
  device: string,
  write: (ms: number) => string = utc,
): { text: string; title: string } {
  const when = c.at == null ? '' : write(c.at);
  return {
    text: `${device} · ${c.command}`,
    title: [`${device}: ${c.command}`, when ? `${atKind === 'import' ? 'imported' : 'reply'} ${when}` : ''].filter(Boolean).join(' · '),
  };
}

const FACTS_IN_PROMPT = 20;

/** What the assistant is told about a comparison: the facts, each with its command, capped. */
export function askContext(diff: SourcedDiff): string {
  // Times here are ISO 8601 in UTC whatever the Times setting: this is text
  // for the assistant, which compares them, not a line a person reads.
  const side = (cites: CommandCite[]) => cites.map((c) => `${c.deviceId} "${c.command}"${c.at != null ? ` at ${new Date(c.at).toISOString()}` : ''}`).join('; ') || 'none';
  const line = (f: SourcedFact) =>
    `- ${f.device} ${f.table} ${f.key || '(table)'}: ${f.change}` +
    (f.columns.length ? ` (${f.columns.map((c) => `${c.column}: ${c.before || '-'} -> ${c.after || '-'}`).join(', ')})` : '') +
    ` [before: ${side(f.beforeCite)}; after: ${side(f.afterCite)}]`;
  const shown = diff.facts.slice(0, FACTS_IN_PROMPT).map(line);
  const more = diff.facts.length > shown.length ? [`- and ${diff.facts.length - shown.length} more facts not listed`] : [];
  return [`collection run ${diff.before.id} compared with ${diff.after.id}; cited to the command, not the row`, ...shown, ...more].join('\n');
}
