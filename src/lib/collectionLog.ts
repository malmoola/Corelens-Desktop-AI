/**
 * What a run's command log holds that only an earlier version wrote.
 *
 * That version had a second session engine, written in Python, and could
 * read one reply with two parsers and compare what each made of it. A run
 * it kept says so line by line: the engine that carried the command, and
 * where two parsers read the reply, whether they agreed. This version has
 * one session engine and one parser and writes neither, so the Collect
 * view's command log has a column for it only while the run shown holds
 * such a line.
 */
import { t } from '../i18n';
import type { CollectionLogEntry } from './ipc';

type Line = Pick<CollectionLogEntry, 'engine' | 'shadow'>;

/** The word a kept run holds for the earlier version's Python session engine. */
const EARLIER_PYTHON_ENGINE = 'sidecar';

/** Whether any line of a run's command log was carried by the earlier
 *  version's Python session engine, or read by two parsers and compared. */
export function keptByEarlierEngine(log: readonly Line[]): boolean {
  return log.some((l) => l.engine === EARLIER_PYTHON_ENGINE || !!l.shadow);
}

/** What the column says of one line: the session engine that carried its
 *  command, where the run says, then how two parsers compared, where they
 *  were. Empty for a line that came another way (SNMP, an API) or says
 *  neither. */
export function earlierEngineNote(l: Line): string {
  const engine = l.engine === EARLIER_PYTHON_ENGINE ? t('collect.enginePython') : l.engine === 'rust' ? t('collect.engineRust') : '';
  const compared = l.shadow ? t('collect.parsersCompared', { verdict: l.shadow }) : '';
  return [engine, compared].filter(Boolean).join(' · ');
}

/** Whether the two parsers of a kept line disagreed, or one of them failed. */
export function parsersDisagreed(l: Line): boolean {
  return l.shadow === 'mismatch' || l.shadow === 'error';
}
