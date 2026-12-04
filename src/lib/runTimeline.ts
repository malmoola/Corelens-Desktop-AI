/**
 * Pure helpers for the run timeline: which run is the baseline for "what
 * changed since it last worked", the cite chips of a fact, and the plain text
 * handed to the assistant. Nothing here reads the backend.
 */
import type { CommandCite, SourcedDiff, SourcedFact, TimelineRun } from './ipc';

/** The newest run marked known-good that started before `targetId`; none when there is no such mark. Never inferred. */
export function knownGoodBefore(runs: TimelineRun[], targetId: string): TimelineRun | null {
  const target = runs.find((r) => r.id === targetId);
  if (!target) return null;
  return (
    runs
      .filter((r) => r.id !== targetId && r.mark?.knownGood && !r.planOnly && r.startedMs < target.startedMs)
      .sort((a, b) => b.startedMs - a.startedMs)[0] ?? null
  );
}

/** The run a timeline acts on when none is picked: the newest that collected something. */
export function newestComparable(runs: TimelineRun[]): TimelineRun | null {
  return runs.filter((r) => !r.planOnly).sort((a, b) => b.startedMs - a.startedMs)[0] ?? null;
}

/** A cite as a chip: the device, the command and when the reply arrived (or the import ran). */
export function citeLabel(c: CommandCite, atKind: 'reply' | 'import'): { text: string; title: string } {
  const when = c.at == null ? '' : new Date(c.at).toISOString().replace('T', ' ').slice(0, 19) + ' UTC';
  return {
    text: `${c.deviceId} · ${c.command}`,
    title: [`${c.deviceId}: ${c.command}`, when ? `${atKind === 'import' ? 'imported' : 'reply'} ${when}` : '', c.run].filter(Boolean).join(' · '),
  };
}

const FACTS_IN_PROMPT = 20;

/** What the assistant is told about a comparison: the facts, each with its command, capped. */
export function askContext(diff: SourcedDiff): string {
  const side = (cites: CommandCite[]) => cites.map((c) => `${c.deviceId} "${c.command}"${c.at != null ? ` at ${new Date(c.at).toISOString()}` : ''}`).join('; ') || 'none';
  const line = (f: SourcedFact) =>
    `- ${f.device} ${f.table} ${f.key || '(table)'}: ${f.change}` +
    (f.columns.length ? ` (${f.columns.map((c) => `${c.column}: ${c.before || '-'} -> ${c.after || '-'}`).join(', ')})` : '') +
    ` [before: ${side(f.beforeCite)}; after: ${side(f.afterCite)}]`;
  const shown = diff.facts.slice(0, FACTS_IN_PROMPT).map(line);
  const more = diff.facts.length > shown.length ? [`- and ${diff.facts.length - shown.length} more facts not listed`] : [];
  return [`collection run ${diff.before.id} compared with ${diff.after.id}; cited to the command, not the row`, ...shown, ...more].join('\n');
}
