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
import type { KeptStatus, KeptWritten, LockView } from './ipc';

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

const holder = (lock: LockView | null | undefined): string =>
  lock && !lock.mine ? ` by ${lock.engineer} on ${lock.machine}` : '';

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
 */
export function copyToOpen(
  localUpdatedAt: number,
  shared: KeptStatus | null,
  when: Clock,
): { use: 'local' | 'shared' | 'ask'; notice: string | null } {
  if (!shared) return { use: 'local', notice: null };
  if (!shared.exists || shared.updatedAt === null) {
    return { use: 'local', notice: `The shared copy in ${shared.folder} is missing, so this is this machine's copy.` };
  }
  const opened = { use: 'shared' as const, notice: `Opened the shared copy saved ${when(shared.updatedAt)}${holder(shared.lock)}.` };
  const mine = { use: 'local' as const, notice: null };
  if (shared.updatedAt === localUpdatedAt) return mine;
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

/** The banner while somebody else has the project open; nothing when
 *  the lock is free, this machine's, or left behind by a session that is
 *  gone. */
export function heldBy(lock: LockView | null | undefined, when: Clock): string | null {
  if (!lock || lock.mine || lock.stale) return null;
  return `${lock.engineer} on ${lock.machine} has this project open since ${when(lock.sinceMs)}. If you both save, the later save wins.`;
}

/** What a save says when it replaced a shared copy newer than the one
 *  this machine last saw. */
export function overwroteNotice(written: KeptWritten, when: Clock): string | null {
  if (written.overwrote === null) return null;
  return `Saved over a shared copy from ${when(written.overwrote)}${holder(written.lock)}; theirs is gone.`;
}
