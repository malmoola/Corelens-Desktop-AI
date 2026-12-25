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
 *
 * The form's own ticks and choices are kept here too, for as long as the
 * project is open: which devices are ticked, the saved login chosen (as the
 * id the vault knows it by), the port, what to take. Never what was typed
 * as a login. What to take is also kept with the project by the panel, as
 * its command list is. The project's own kept login is offered first on
 * the form and never chosen for the person: a backup logs in to every
 * device ticked, and that starts with a login they chose for it.
 */
import type { HandedTarget } from './backupTargets';
import { t } from '../i18n';
import type { PlannedGroup } from './collectionGroups';
import { ipc, type BackupEvent, type BackupTarget, type LoginName, type LoginRefused } from './ipc';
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

export type SavedLine = {
  name: string;
  /** The address the device was read at: two devices can call themselves
   *  the same. */
  address?: string;
  /** The port it was read on, where another device of the run shares its address. */
  port?: number;
  path: string;
  bytes: number;
  unchanged: boolean;
  endsEarly?: boolean;
  /** The show commands the device did not accept. */
  refused?: string[];
};
/** `port`: where another device of the run shares its address. */
export type FailedLine = { name: string; address: string; port?: number; reason: string };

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
export function retryTargets<T extends { address: string; sshPort?: number; telnetPort?: number }>(failed: FailedLine[], listed: T[], unlisted: (f: FailedLine) => T): T[] {
  const seen = new Set<string>();
  const out: T[] = [];
  for (const f of failed) {
    const address = f.address?.trim();
    const place = `${address}|${f.port ?? ''}`;
    if (!address || seen.has(place)) continue;
    seen.add(place);
    // Of several devices at the address, the one on the port that failed:
    // the one that keeps it, else the one that keeps none.
    const there = listed.filter((t) => t.address.trim() === address);
    const own = f.port === undefined ? undefined : there.find((t) => t.sshPort === f.port || t.telnetPort === f.port);
    out.push(own ?? (there.length > 1 ? there.find((t) => !t.sshPort && !t.telnetPort) : undefined) ?? there[0] ?? unlisted(f));
  }
  return out;
}

/** How many of the lines saved whole a run lists without being asked for
 *  them: more than this are folded under their count. */
export const SAVED_LISTED = 8;

/**
 * A run's results in the order they are read: what failed first; then what
 * was saved with something to say of it (a configuration whose closing line
 * is missing), which is never folded away; then what was saved whole. In a
 * run of several hundred devices the last is nearly every line, and the few
 * that matter were somewhere among them. Each by name.
 */
export function backupResults(saved: readonly SavedLine[], failed: readonly FailedLine[]): { failed: FailedLine[]; warned: SavedLine[]; whole: SavedLine[]; folded: boolean } {
  const lines = byName([...saved]);
  const whole = lines.filter((s) => !s.endsEarly);
  return { failed: byName([...failed]), warned: lines.filter((s) => s.endsEarly), whole, folded: whole.length > SAVED_LISTED };
}

/** Each show command a device did not accept, with how many devices did
 *  not, in the order of the commands' names. A device is its name at its
 *  address: two switches both still named `Switch` are two. */
export function refusedCommands(saved: readonly SavedLine[]): { command: string; devices: number }[] {
  const by = new Map<string, Set<string>>();
  for (const s of saved) {
    for (const c of s.refused ?? []) {
      const key = c.trim();
      if (!key) continue;
      if (!by.has(key)) by.set(key, new Set());
      by.get(key)!.add(`${s.name}\n${s.address?.trim() ?? ''}\n${s.port ?? ''}`);
    }
  }
  return [...by].map(([command, names]) => ({ command, devices: names.size })).sort((a, b) => a.command.localeCompare(b.command));
}

/** A login as a sentence names it: the one typed, or the saved one by its
 *  name, each with its user. */
function loginSaid(login: LoginName, which: 'refused' | 'used'): string {
  return login.label === null
    ? t(which === 'refused' ? 'backup.login.typed' : 'backup.login.unnamed', { user: login.user })
    : t(which === 'refused' ? 'backup.login.savedRefused' : 'backup.login.saved', { name: login.label, user: login.user });
}

/** How many devices a line names before it counts the rest. */
const NAMED = 12;

/**
 * Where the login of a run was refused and another of the project's was
 * used: one line for each pair, with the devices. A run in which every
 * device took another login than the one being tried reads "7 saved, 0
 * failed", which alone says that login works.
 */
export function loginsRefused(lines: readonly LoginRefused[]): { devices: number; said: string[] } {
  const pairs = new Map<string, { refused: string; used: string; names: Map<string, string> }>();
  for (const l of lines) {
    const refused = loginSaid(l.refused, 'refused');
    const used = loginSaid(l.used, 'used');
    const key = `${refused}\n${used}`;
    if (!pairs.has(key)) pairs.set(key, { refused, used, names: new Map() });
    pairs.get(key)!.names.set(l.address, l.name);
  }
  return {
    devices: new Set(lines.map((l) => l.address)).size,
    said: [...pairs.values()].map(({ refused, used, names }) => {
      const all = [...names.values()].sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
      const listed = all.slice(0, NAMED).join(', ');
      return t('backup.login.refused', {
        count: all.length, refused, used,
        names: all.length > NAMED ? t('backup.login.andMore', { names: listed, count: all.length - NAMED }) : listed,
      });
    }),
  };
}

/** The port telnet is tried on, as the backend has it: the form's where
 *  telnet alone was chosen and the port is not SSH's, else telnet's own. */
export function telnetPortOf(form: Pick<BackupForm, 'transport' | 'port'>): number {
  return form.transport === 'telnet' && form.port !== 22 ? form.port : 23;
}

/** Chooses how devices are reached. The port follows from one protocol's
 *  own to the other's; one typed for a port of the devices' own stays. */
export function setBackupTransport(next: BackupForm['transport']): void {
  backupForm.set((form) => {
    const own = (t: BackupForm['transport']) => (t === 'telnet' ? 23 : 22);
    return { ...form, transport: next, port: form.port === own(form.transport) ? own(next) : form.port };
  });
}

/** The file a saved line names: the last part of its path. */
export function savedFile(line: Pick<SavedLine, 'path'>): string {
  return (line.path ?? '').split(/[\\/]/).pop() ?? '';
}

/** What a backup cannot start without, in the order the form has it. */
export type BackupMissing = 'devices' | 'login' | 'port' | 'snmpLogin' | 'snmpServer' | 'take' | 'fileNames';

/**
 * Why Back up cannot be pressed: each thing the form still lacks.
 *
 * A backup over SNMP is asked for with its own saved login, and needs the
 * server the device sends its file to; it does not need the SSH login.
 * Anything else does.
 */
export function backupMissing(form: {
  /** How many ticked devices are in the list. */
  devices: number;
  /** A saved login is chosen, or a username and a password are typed. */
  login: boolean;
  /** Ask over SNMP is ticked; its saved login is chosen; the project has a server. */
  snmp: boolean;
  snmpLogin: boolean;
  snmpServer: boolean;
  /** Something is ticked to take: a configuration, show commands that
   *  there are, or the tables. */
  takes: boolean;
  /** The file-name pattern can be used. */
  fileNames: boolean;
  /** The port field holds a port; left out, it does. */
  port?: boolean;
}): BackupMissing[] {
  const out: BackupMissing[] = [];
  if (form.devices === 0) out.push('devices');
  if (!form.snmp && !form.login) out.push('login');
  if (form.port === false) out.push('port');
  if (form.snmp && !form.snmpLogin) out.push('snmpLogin');
  if (form.snmp && !form.snmpServer) out.push('snmpServer');
  if (!form.takes) out.push('take');
  if (!form.fileNames) out.push('fileNames');
  return out;
}

/**
 * The form's ticks and choices, kept while another tab is shown and let go
 * of when the project is closed. Kept in the panel, forty devices ticked of
 * three hundred were none ticked after one look at the diagram.
 *
 * Not written to disk here. What to take (the configurations and whether
 * show commands run) is kept with the project by the panel, through the
 * project's settings, as its command list is. The login is the person's
 * choice each time the project is opened: the project's kept login is
 * offered, unticked. Never a username, a password or an enable secret,
 * which are typed to be used once and stay in the panel; a saved login is
 * its id in the vault.
 * Nor the tick that asks Cisco devices to send their configuration over
 * SNMP: that is a write to the device, ticked for the run in front of the
 * person and off again whenever the panel is shown.
 */
export type BackupForm = {
  /** The devices ticked in the list, by `targetKey`. */
  picked: Set<string>;
  /** What a crawl's review sent to be backed up: listed though not drawn. */
  handed: HandedTarget[];
  credentialId: string | null;
  port: number;
  transport: 'ssh' | 'telnet' | 'sshThenTelnet';
  kinds: ('running' | 'startup')[];
  showOn: boolean;
  secondFactor: boolean;
  snmpCredentialId: string | undefined;
  pauseBetween: boolean;
  stopOnFailure: boolean;
};
export const backupForm = kept<BackupForm>(() => ({
  picked: new Set(),
  handed: [],
  credentialId: null,
  port: 22,
  transport: 'ssh',
  kinds: ['running'],
  showOn: false,
  secondFactor: false,
  snmpCredentialId: undefined,
  pauseBetween: true,
  stopOnFailure: true,
}));

/** Changes one of the form's choices, as a `useState` setter would. */
export function setBackupChoice<K extends keyof BackupForm>(key: K, next: BackupForm[K] | ((prev: BackupForm[K]) => BackupForm[K])): void {
  backupForm.set((form) => {
    const value = typeof next === 'function' ? (next as (prev: BackupForm[K]) => BackupForm[K])(form[key]) : next;
    return Object.is(value, form[key]) ? form : { ...form, [key]: value };
  });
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
/** The run ended because Stop was pressed: said in its results. */
export const backupStopped = kept(() => false);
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
/** The devices that refused the run's login and took another. */
export const backupLoginsRefused = kept<LoginRefused[]>(() => []);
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
  backupLoginsRefused.set([]);
  backupStopped.set(false);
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
  if (!q) return;
  // Groups that waited were not run: the results are a stopped run's,
  // though the group before them ended by itself.
  if (backupProgress.get().some((p) => p.state === 'waiting')) backupStopped.set(true);
  backupProgress.set((prev) => prev.map((p) => (p.state === 'waiting' ? { ...p, state: 'notRun' } : p)));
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
    case 'loginRefused':
      backupLoginsRefused.set((prev) => [...prev, { address: e.address, name: e.name, refused: e.refused, used: e.used }]);
      break;
    case 'saved':
      pushEnded(e.address);
      backupSaved.set((prev) => [...prev, e]);
      break;
    case 'failed':
      pushEnded(e.address);
      backupFailed.set((prev) => [...prev, { name: e.name, address: e.address, ...(e.port ? { port: e.port } : {}), reason: e.reason }]);
      break;
    case 'finished':
      pushEnded(undefined);
      backupStopped.set(e.cancelled || Boolean(collection?.stopped));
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
