/**
 * Projects kept in a folder every engineer's machine sees — the rules the
 * page applies to what Rust reports about the shared copy and its lock.
 *
 * Each machine's database is the working copy; the shared copy is written
 * after every save and read before every open. Which copy opens, what the
 * status line says about it, and what a lock held by somebody else means
 * are decided here, in words the screen shows as they are.
 */
import { t } from '../i18n';
import type { KeptStatus, LockView, SharedPerson } from './ipc';

/** How a time is written into a notice. */
export type Clock = (ms: number) => string;

/** The folder a project is kept under: its name as a plain folder name,
 *  or the fallback when nothing of the name survives. */
export function folderName(name: string, fallback: string): string {
  const plain = name
    .normalize('NFKD')
    .replace(/[^\w\s-]/g, '')
    .trim()
    .replace(/[\s_]+/g, '-')
    .replace(/-+/g, '-')
    .replace(/^-|-$/g, '')
    .toLowerCase();
  return plain || fallback;
}

/** Somebody as they are named to a colleague; null for nobody. */
export function personName(who: SharedPerson | null | undefined): string | null {
  return who ? `${who.engineer} on ${who.machine}` : null;
}

/** Who saved the shared copy: as it says, or, from before it said, as the
 *  lock beside it suggests. */
const saver = (shared: KeptStatus): string => {
  const who = personName(shared.savedBy) ?? (shared.lock && !shared.lock.mine ? personName(shared.lock) : null);
  return who ? ` by ${who}` : '';
};

/**
 * Which copy of a kept project opens, and what to say about it.
 *
 * Judged against the shared copy this machine last read or wrote, when it
 * has one on record (`seenAt`): the side whose stamp differs from that is
 * the side that has moved on. Only the shared one: it opens. Only this
 * machine's: it opens, and its next save writes it to the folder. Both:
 * neither is picked, and the engineer is asked.
 *
 * By the clock alone, as it was, a local copy stamped later for any
 * reason opened in place of a colleague's newer work, and its next save
 * replaced that work with nothing said. The clock still decides for a
 * project kept before this was on record.
 *
 * Asked as well where this machine's copy is one that was set aside for the
 * shared one: a colleague chose theirs over it, and what is in it is not in
 * the shared copy, however much later that was saved.
 */
export function copyToOpen(
  localUpdatedAt: number,
  shared: KeptStatus | null,
  when: Clock,
): { use: 'local' | 'shared' | 'ask'; notice: string | null } {
  if (!shared) return { use: 'local', notice: null };
  if (shared.problem) return { use: 'local', notice: t('shared.notReached', { why: shared.problem }) };
  if (!shared.exists || shared.updatedAt === null) {
    return { use: 'local', notice: `The shared copy in ${shared.folder} is missing, so this is this machine's copy.` };
  }
  const opened = { use: 'shared' as const, notice: `Opened the shared copy saved ${when(shared.updatedAt)}${saver(shared)}.` };
  const mine = { use: 'local' as const, notice: null };
  if (shared.updatedAt === localUpdatedAt) return mine;
  if (shared.setAside?.includes(localUpdatedAt)) return { use: 'ask', notice: null };
  const seen = shared.seenAt ?? null;
  if (seen === null) return shared.updatedAt > localUpdatedAt ? opened : mine;
  if (shared.updatedAt === seen) return mine;
  if (localUpdatedAt === seen) return opened;
  return { use: 'ask', notice: null };
}

/**
 * The stamp of the stored copy a save would not replace, or `null` for a
 * save that was made. Only a stamp is a refusal: whatever else comes back
 * is a save, and must not raise the banner or keep a project from closing.
 */
export function refusedBy(answer: unknown): number | null {
  return typeof answer === 'number' && Number.isFinite(answer) ? answer : null;
}

/** The name a copy set aside is kept under. */
export function asideName(name: string, which: 'local' | 'shared' | 'window' | 'unsaved', when: Clock, at: number): string {
  const what = which === 'shared' ? 'shared copy' : which === 'window' ? "this window's copy" : which === 'unsaved' ? t('shared.aside.unsaved') : "this computer's copy";
  return `${name} (${what}, ${when(at)})`;
}

/** The banner while somebody else has the project open: who holds its lock,
 *  or, to the one who holds it, who has come since. Nothing when nobody
 *  else has it open, or the lock was left behind by a session that is
 *  gone. */
export function heldBy(lock: LockView | null | undefined, when: Clock): string | null {
  if (!lock || lock.stale) return null;
  const others = lock.others ?? [];
  const theirs = lock.mine ? others : [lock, ...others];
  const [first, ...rest] = theirs;
  if (!first) return null;
  const said = t(lock.mine ? 'shared.held.also' : 'shared.held.first', { who: personName(first) ?? '', when: when(first.sinceMs) });
  const more = rest.length ? ` ${t('shared.held.more', { who: rest.map((x) => `${personName(x)} (${when(x.sinceMs)})`).join(', ') })}` : '';
  return `${said}${more} ${t('shared.held.rule')}`;
}
