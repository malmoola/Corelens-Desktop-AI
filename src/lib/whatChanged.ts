/**
 * "What changed since it last worked" as the panels show it and as a
 * question for the chat. The run compared with is the one the backend
 * names (marked working, or named); nothing here picks one.
 */
import type { HistoryCite, HistoryFact, WhatChanged } from './ipc';

/** How many facts the question carries before it says how many more. */
const FACTS_IN_QUESTION = 20;

/** Every fact of the answer, most relevant first. */
export function answerFacts(a: WhatChanged): HistoryFact[] {
  return a.groups.flatMap((g) => g.facts);
}

/** A cite as a chip: device and command, and when in its title. */
export function historyCiteLabel(c: HistoryCite, times: string): { text: string; title: string } {
  return { text: `${c.device} · ${c.command}`, title: [`${c.device}: ${c.command}`, c.when ? `${c.when} (${times})` : ''].filter(Boolean).join(' · ') };
}

const cites = (cs: HistoryCite[]) => cs.map((c) => `${c.device} "${c.command}"${c.when ? ` at ${c.when}` : ''}`).join('; ') || 'none';

/**
 * The answer as a question for the person to send: the two runs, how the
 * earlier one was chosen, and each fact with the command behind each side,
 * capped. Sent whole through the chat, so its redaction reads every word.
 */
export function whatChangedQuestion(a: WhatChanged): string {
  const how = a.before.chosen === 'knownGood' ? 'the newest earlier run marked as working' : 'the run named to compare with';
  const facts = answerFacts(a);
  const shown = facts.slice(0, FACTS_IN_QUESTION).map(
    (f) =>
      `- ${f.device} ${f.table} ${f.key || '(table)'}: ${f.change}` +
      (f.columns.length ? ` (${f.columns.map((c) => `${c.column}: ${c.before || '-'} -> ${c.after || '-'}`).join(', ')})` : '') +
      ` [before: ${cites(f.before)}; after: ${cites(f.after)}]`,
  );
  const left = a.total - Math.min(facts.length, FACTS_IN_QUESTION);
  return [
    `What changed in collection run ${a.after.run} since it last worked? It is compared with run ${a.before.run}, ${how}${a.before.note ? ` ("${a.before.note}")` : ''}; each fact is cited to the command, not the row.`,
    ...shown,
    ...(left > 0 ? [`- and ${left} more facts and changes not listed`] : []),
    'Which of these could explain the problem? Cite the device, command and time for each.',
  ].join('\n');
}
