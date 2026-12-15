/**
 * A device a run read in part.
 *
 * A run that is stopped while a device is being read, or that gives one
 * device only so long, keeps what it had of the device by then. Its tables
 * are then partial, and a table that is empty may only not have been read.
 * The crawl says so on the device: why the reading was cut and what was not
 * read, in its own words. Everything that shows such a device says it, and
 * nothing is concluded from what its tables lack.
 */
import { t } from '../i18n';
import type { CrawledDevice, Incomplete } from './ipc';

/** What cut a device's reading short, or null for one read in full. */
export function readInPart(d: Pick<CrawledDevice, 'incomplete'>): Incomplete | null {
  const inc = d.incomplete;
  return inc && typeof inc.reason === 'string' ? inc : null;
}

/** The note a person reads: why the reading was cut, what was not read,
 *  and, where an earlier reading's tables were kept, that they are. */
export function incompleteNote(inc: { reason: string; notRead?: readonly string[]; keptEarlier?: boolean }): string {
  const why =
    inc.reason === 'stopped'
      ? t('crawl.incomplete.stopped')
      : inc.reason === 'time-limit'
        ? t('crawl.incomplete.timeLimit')
        : t('crawl.incomplete.other');
  const notRead = (inc.notRead ?? []).map((x) => x.trim()).filter(Boolean);
  return [
    why,
    ...(notRead.length ? [t('crawl.incomplete.notRead', { what: notRead.join(', ') })] : []),
    ...(inc.keptEarlier ? [t('crawl.incomplete.keptEarlier')] : []),
  ].join(' ');
}
