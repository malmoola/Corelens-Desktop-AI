/**
 * A device a run read in part.
 *
 * A run that is stopped while a device is being read, that gives one
 * device only so long, or whose session with it fails part-way, keeps what it had of the device by then. Its tables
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
export function incompleteNote(inc: ReadPart): string {
  const notRead = tablesOf(inc);
  return [
    why(inc),
    ...(notRead.length ? [t('crawl.incomplete.notRead', { what: notRead.join(', ') })] : []),
    ...(inc.keptEarlier ? [t('crawl.incomplete.keptEarlier')] : []),
  ].join(' ');
}

type ReadPart = { reason: string; notRead?: readonly string[]; keptEarlier?: boolean };

/** What was not read, each once. */
const tablesOf = (inc: ReadPart): string[] => [...new Set((inc.notRead ?? []).map((x) => x.trim()).filter(Boolean))];

/** Why the reading was cut. */
function why(inc: ReadPart): string {
  return (
    inc.reason === 'stopped'
      ? t('crawl.incomplete.stopped')
      : inc.reason === 'time-limit'
        ? t('crawl.incomplete.timeLimit')
        : inc.reason === 'failed'
          ? t('crawl.incomplete.failed')
          : inc.reason === 'enable-refused'
            ? t('crawl.incomplete.enableRefused')
            : inc.reason === 'enable-missing'
              ? t('crawl.incomplete.enableMissing')
              : t('crawl.incomplete.other')
  );
}

/**
 * The notes of several devices of one run. A run that is stopped leaves
 * every device it was at with the same dozen tables unread, and the whole
 * list under each of them was the length of the page: what none of them was
 * read for is said once (`common`), and on a device (`of`) only why, and
 * what is its own. One device, or several with nothing in common, say all
 * of it themselves, and `common` is null.
 */
export function partNotes(list: readonly ReadPart[]): { common: string | null; of: (inc: ReadPart) => string } {
  const [first, ...others] = list.map(tablesOf);
  const shared = first && others.length ? first.filter((x) => others.every((o) => o.includes(x))) : [];
  if (!shared.length) return { common: null, of: incompleteNote };
  const allKept = list.every((inc) => inc.keptEarlier);
  return {
    common: [
      t('crawl.incomplete.commonNotRead', { count: list.length, what: shared.join(', ') }),
      ...(allKept ? [t('crawl.incomplete.keptEarlierAll')] : []),
    ].join(' '),
    of: (inc) => {
      const own = tablesOf(inc).filter((x) => !shared.includes(x));
      return [
        why(inc),
        ...(own.length ? [t('crawl.incomplete.alsoNotRead', { what: own.join(', ') })] : []),
        ...(inc.keptEarlier && !allKept ? [t('crawl.incomplete.keptEarlier')] : []),
      ].join(' ');
    },
  };
}

/** How far a result can be judged: `none`, nothing was read; `whole`, every
 *  device in full by a run that ended by itself; `stopped`, the run was
 *  stopped; `part`, so many devices were read in part or refused the login. */
export type Judged = { kind: 'none' } | { kind: 'whole' } | { kind: 'stopped' } | { kind: 'part'; devices: number };

/**
 * Whether a result with nothing flagged is a clean one. It is not where the
 * run was stopped, or where a device was read in part: nothing is concluded
 * from what was not read, so nothing flagged does not mean nothing wrong.
 * And where no device was read at all there is nothing to judge.
 */
export function howJudged(result: { devices: readonly Pick<CrawledDevice, 'incomplete' | 'refused'>[]; cancelled?: boolean }): Judged {
  // One that refused the login is listed and was not read.
  if (result.devices.every((d) => d.refused)) return { kind: 'none' };
  if (result.cancelled) return { kind: 'stopped' };
  const part = result.devices.filter((d) => readInPart(d) || d.refused).length;
  return part ? { kind: 'part', devices: part } : { kind: 'whole' };
}
