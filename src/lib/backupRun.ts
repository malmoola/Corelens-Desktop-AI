/**
 * A backup run, kept while the Backups panel is not on the screen.
 *
 * The run is the backend's: it goes on when another tab is shown. What it
 * has done so far, and the ordered collection it is one group of, are kept
 * here and heard by a listener that is never removed, so the next group is
 * started and a failure is listed whether or not anybody is looking. Kept
 * in the panel, all of it went when the panel left the screen: no Stop, no
 * results, and the groups still waiting were never run.
 *
 * The collection in flight starts each of its groups with the login the
 * form held when Back up was pressed. That is held in a variable of its
 * own for as long as the collection lasts and no longer: never in a kept
 * value, never given back to the form.
 */
import { t } from '../i18n';
import type { PlannedGroup } from './collectionGroups';
import { ipc, type BackupEvent, type BackupTarget } from './ipc';
import { kept } from './keptState';
import { onProjectLeft } from './projectLeft';

/** One step of an ordered collection, as the progress list shows it. */
export type GroupProgress = {
  id: string;
  name: string;
  devices: number;
  state: 'waiting' | 'running' | 'done' | 'notRun';
  saved: number;
  failed: number;
};

export type SavedLine = { name: string; path: string; bytes: number; unchanged: boolean; endsEarly?: boolean };
export type FailedLine = { name: string; address: string; reason: string };

/** Lines of a run's results in the order of the devices' names, whatever
 *  order the devices, read side by side, finished in. */
export function byName<T extends { name?: string }>(lines: T[]): T[] {
  return [...lines].sort((a, b) => (a.name ?? '').localeCompare(b.name ?? '', undefined, { numeric: true, sensitivity: 'base' }));
}

/**
 * What "Back up the N that failed" backs up: each device that failed, once,
 * as the list has it now (its commands and group as they are), or, where
 * the list no longer has it, as its failure named it.
 */
export function retryTargets<T extends { address: string }>(failed: FailedLine[], listed: T[], unlisted: (f: FailedLine) => T): T[] {
  const seen = new Set<string>();
  const out: T[] = [];
  for (const f of failed) {
    const address = f.address?.trim();
    if (!address || seen.has(address)) continue;
    seen.add(address);
    out.push(listed.find((t) => t.address.trim() === address) ?? unlisted(f));
  }
  return out;
}

export const backupRunning = kept(() => false);
/** Set while a collection waits between groups: which comes next, and why
 *  it stopped. */
export const backupAwaiting = kept<{ index: number; name: string; why: string } | null>(() => null);
export const backupProgress = kept<GroupProgress[]>(() => []);
export const backupStatus = kept<string | null>(() => null);
export const backupPush = kept<string | null>(() => null);
/** The device the second-factor prompt in `backupPush` is for. Devices are
 *  read side by side, so another one ending says nothing of this one's. */
let pushFrom: string | null = null;
/** Takes the prompt down when the device it is for has ended; an end that
 *  names no device takes down whatever is up. */
function pushEnded(address: string | undefined): void {
  if (pushFrom !== null && address !== undefined && address.trim() !== pushFrom) return;
  pushFrom = null;
  backupPush.set(null);
}
export const backupProblem = kept<string | null>(() => null);
export const backupSaved = kept<SavedLine[]>(() => []);
export const backupFailed = kept<FailedLine[]>(() => []);
/**
 * What the run said of a device without failing it: that a startup
 * configuration was skipped and why, why SNMP fell back to SSH, that the
 * tables could not be read. Each was put on the status line as it came and
 * written over by the next thing said there, the run's own total last of
 * all, so what the engineer was left with was a saved line and no reason.
 */
export const backupNotes = kept<{ address: string; text: string }[]>(() => []);
/** How many groups have ended: what is on disk has changed with each. */
export const backupGroupsEnded = kept(() => 0);

/**
 * The collection in flight. A snapshot taken when Back up is pressed, so
 * editing the form while paused cannot change what the next group does.
 * `started` is set only by the backend's own started event, which always
 * precedes finished: a repeated finished event arriving after the next
 * group was launched finds it not yet started and is ignored, instead of
 * launching a third group over the second.
 */
type Collection = {
  plan: PlannedGroup<BackupTarget>[];
  index: number;
  started: boolean;
  pause: boolean;
  stopOnFailure: boolean;
  /** Stop was pressed: whatever the group under way ends as, no other is
   *  started. */
  stopped: boolean;
  send: (targets: BackupTarget[]) => Promise<void>;
};
let collection: Collection | null = null;
// A project closed takes its collection with it: the group under way ends
// by itself, and nothing of this project is started in the next.
onProjectLeft(() => {
  collection = null;
});

/** Starts one group of the collection in flight. */
export function launchGroup(index: number): void {
  const q = collection;
  const step = q?.plan[index];
  if (!q || !step) return;
  q.index = index;
  q.started = false;
  backupAwaiting.set(null);
  backupRunning.set(true);
  backupProgress.set((prev) => prev.map((p, i) => (i === index ? { ...p, state: 'running' } : p)));
  q.send(step.targets).catch((err: unknown) => {
    // Refused before anything ran: nothing will finish, so it stops here.
    if (collection !== q) return;
    collection = null;
    backupRunning.set(false);
    backupProblem.set(err instanceof Error ? err.message : String(err));
    backupProgress.set((prev) => prev.map((p, i) => (i >= index ? { ...p, state: 'notRun' } : p)));
  });
}

/** A collection begun: its groups in order, the first started at once. */
export function startCollection(c: Pick<Collection, 'plan' | 'pause' | 'stopOnFailure' | 'send'>): void {
  backupProblem.set(null);
  backupSaved.set([]);
  backupFailed.set([]);
  backupNotes.set([]);
  collection = { ...c, index: 0, started: false, stopped: false };
  backupProgress.set(c.plan.map((s) => ({ id: s.id, name: s.name, devices: s.targets.length, state: 'waiting', saved: 0, failed: 0 })));
  launchGroup(0);
}

/**
 * Stop, while a group runs. The backend is asked to stop, and the
 * collection is told: a group whose last device was already being read ends
 * by itself and reads as not cut short, and the next group was then started
 * on the devices that had just been stopped.
 */
export function stopBackup(): void {
  if (collection) collection.stopped = true;
  void ipc.cancelBackup();
}

/** The collection given up between two groups: what waited is not run. */
export function stopCollection(): void {
  const q = collection;
  collection = null;
  backupAwaiting.set(null);
  backupRunning.set(false);
  if (q) backupProgress.set((prev) => prev.map((p) => (p.state === 'waiting' ? { ...p, state: 'notRun' } : p)));
}

/** One group finished: go on, wait, or stop. */
function groupFinished(groupSaved: number, groupFailed: number, ended: boolean): void {
  backupGroupsEnded.set((n) => n + 1);
  const q = collection;
  const cancelled = ended || Boolean(q?.stopped);
  if (!q) {
    backupRunning.set(false);
    return;
  }
  // A finished event for a group that has not started is a repeat of the
  // previous group's. Ignored, and without touching `running`, because the
  // group just launched is still going.
  if (!q.started) return;
  q.started = false;
  const i = q.index;
  const next = q.plan[i + 1];
  backupProgress.set((prev) =>
    prev.map((p, k) => (k === i ? { ...p, state: 'done', saved: groupSaved, failed: groupFailed } : cancelled && k > i ? { ...p, state: 'notRun' } : p)),
  );
  if (cancelled || !next) {
    collection = null;
    backupRunning.set(false);
    return;
  }
  const name = q.plan[i]!.name;
  if (q.stopOnFailure && groupFailed > 0) {
    backupRunning.set(false);
    backupAwaiting.set({ index: i + 1, name: next.name, why: `${name} had ${t('plural.failure', { count: groupFailed })}` });
    return;
  }
  if (q.pause) {
    backupRunning.set(false);
    backupAwaiting.set({ index: i + 1, name: next.name, why: `${name} is done` });
    return;
  }
  launchGroup(i + 1);
}

/** What a backup event changes. Apart from the listener so it can be tested. */
export function hearBackup(e: BackupEvent): void {
  switch (e.kind) {
    case 'started':
      backupStatus.set(`Backing up ${t('plural.device', { count: e.devices })}…`);
      // The group launched last is now really running.
      if (collection) collection.started = true;
      break;
    case 'ssh': {
      const detail = e as unknown as { host?: string; message?: string };
      if (detail.message) {
        backupPush.set(detail.message);
        pushFrom = detail.host?.trim() || null;
      } else if (detail.host) backupStatus.set(`Connecting to ${detail.host}…`);
      break;
    }
    case 'note':
      // What a device was asked over SNMP, and why one fell back to SSH:
      // shown where the connection line is, as it happens, and kept for
      // the results, where it is still there when the run is over.
      backupStatus.set(`${e.address}: ${e.text}`);
      backupNotes.set((prev) => (prev.some((n) => n.address === e.address && n.text === e.text) ? prev : [...prev, { address: e.address, text: e.text }]));
      break;
    case 'saved':
      pushEnded(e.address);
      backupSaved.set((prev) => [...prev, e]);
      break;
    case 'failed':
      pushEnded(e.address);
      backupFailed.set((prev) => [...prev, { name: e.name, address: e.address, reason: e.reason }]);
      break;
    case 'finished':
      pushEnded(undefined);
      backupStatus.set(e.cancelled || collection?.stopped ? `Stopped — ${e.saved} saved, ${e.failed} failed` : `${e.saved} saved, ${e.failed} failed`);
      groupFinished(e.saved, e.failed, e.cancelled);
      break;
  }
}

let watching = false;
/** Hears the backup's events for as long as the page lives. */
export function watchBackupRuns(): void {
  if (watching) return;
  watching = true;
  void ipc.onBackupEvent(hearBackup);
}
