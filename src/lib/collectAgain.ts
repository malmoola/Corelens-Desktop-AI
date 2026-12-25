/**
 * Collecting a run's scope again, and the run it is then compared with.
 *
 * A live run keeps what it was pointed at (its targets, limits, subnets and
 * saved logins by id). "Collect again" sends that scope as the next run's
 * input, and when that run finishes the plain comparison of two runs opens
 * with the newest earlier run of the same scope on the left. That run is
 * chosen by its scope alone: it is not a run marked as working, which only
 * "what changed since it last worked" uses, and which is never inferred.
 * Nothing here reads the backend or contacts a device.
 */
import type { CollectionInput, CollectionRunSummary, CollectionScope, DeviceClassName } from './ipc';
import { DEVICE_LIMIT_DEFAULT, type JumpServerChoice } from './scanMemory';
import { isPublicRange } from './subnetReach';
import { scannedOf } from './subnetScan';

/**
 * The platforms Discover's form offers to name a run's devices as: each is
 * a catalog's OS. The hosts too: Linux and Proxmox (`hosts`).
 */
export const OFFERED_PLATFORMS: readonly string[] = ['cisco_ios', 'cisco_nxos', 'cisco_iosxr', 'arista_eos', 'juniper_junos', 'fortios', 'panos', 'aoscx', 'aoss', 'cisco_asa', 'cisco_wlc_aireos', 'hosts'];

/**
 * `scope` as this version collects it. A run taken by an earlier version
 * may name a platform that has no catalog any more; sent again, every
 * device of the run would end as not recognised without being asked what
 * it is. Such a platform is left out, so each device is recognised by its
 * own answer; everything else the run was pointed at stays.
 */
export function withOfferedPlatform(scope: CollectionScope): CollectionScope {
  if (scope.osHint === undefined || OFFERED_PLATFORMS.includes(scope.osHint)) return scope;
  const now = { ...scope };
  delete now.osHint;
  return now;
}

const words = (text: string | undefined): string[] =>
  [...new Set((text ?? '').split(/[\s,;]+/).map((w) => w.trim().toLowerCase()).filter(Boolean))].sort();

const sorted = (list: string[] | undefined): string[] => [...new Set((list ?? []).flatMap((s) => words(s)))].sort();

/**
 * Where a scope goes and how far, written one way: the targets, the port,
 * the OS and role given, whether only light commands are sent, how far
 * neighbours are followed and within which subnets, the subnets scanned and
 * the kinds of device logged into. Order and spelling do not count, and
 * neither does which login is used: a run with a changed password is still
 * the same estate. A platform this version does not offer counts as none,
 * as it does when the run is collected again: the run sent without it is
 * the same scope as the run that carried it. Null for a run that kept no
 * scope.
 */
export function scopeKey(scope: CollectionScope | null | undefined): string | null {
  if (!scope) return null;
  const follow = scope.follow
    ? { hops: scope.follow.maxHops, devices: scope.follow.maxDevices, within: words(scope.follow.subnetLimit), anywhere: !!scope.follow.followAnywhere }
    : null;
  return JSON.stringify({
    targets: words(scope.targets),
    port: scope.port,
    os: withOfferedPlatform(scope).osHint ?? '',
    role: scope.roleOverride ?? '',
    light: !!scope.lightOnly,
    follow,
    scan: sorted(scope.scanSubnets),
    classes: sorted(scope.loginClasses),
  });
}

/** A live run that finished and collected something: one whose tables can be compared. A stopped run, or one that reached no device, would read as devices gone. */
export const comparableRun = (r: CollectionRunSummary): boolean => r.source === 'live' && r.status === 'finished' && !r.planOnly && r.devices > 0;

/**
 * The newest run that started before `runId`, finished, collected
 * something and was pointed at the same scope; none when there is no such
 * run, `runId` kept no scope, or `runId` itself has nothing to compare.
 */
export function previousRunOfSameScope(runs: CollectionRunSummary[], runId: string): CollectionRunSummary | null {
  const target = runs.find((r) => r.id === runId);
  const key = scopeKey(target?.scope);
  if (!target || !key || !comparableRun(target)) return null;
  return (
    runs
      .filter((r) => r.id !== runId && r.startedMs < target.startedMs && comparableRun(r) && scopeKey(r.scope) === key)
      .sort((a, b) => b.startedMs - a.startedMs)[0] ?? null
  );
}

/** The choices that belong to one press, made again for this one. */
export type PressChoices = { keepDiagnostic: boolean; askAgain: boolean };

/** The subnets a kept run was held inside, none for a run with no
 *  boundary; undefined for a run that kept no scope. */
export const withinOf = (run: Pick<CollectionRunSummary, 'scope'>): string[] | undefined => (run.scope ? rangesIn(run.scope.follow?.subnetLimit) : undefined);

/** Whether a kept run was cut short, however it ended: what it does not
 *  have it may only not have got to. */
export const cutShort = (run: Pick<CollectionRunSummary, 'status'>): boolean => run.status !== 'finished';

/** The input that collects `scope` again in the open project, as this version collects it. */
export function againInput(scope: CollectionScope, projectId: string, choices: PressChoices): CollectionInput {
  return { ...withOfferedPlatform(scope), projectId, planOnly: false, keepDiagnostic: choices.keepDiagnostic, askAgain: choices.askAgain };
}

/** The subnets a limit names, as it was typed. */
export const rangesIn = (text: string | undefined): string[] => (text ?? '').split(/[\s,;]+/).map((r) => r.trim()).filter(Boolean);

/**
 * The public ranges `scope` lets a run into: those among the subnets its
 * neighbours are followed inside, and those it scans. A run logs in to a
 * device on a public address only because such a range is listed, and an
 * earlier run may hold one nobody typed (a firewall's WAN subnets, put
 * there with the rest of a project's register), so collecting again shows
 * them before anything is sent. The targets are not looked at: each was
 * named by the person, and the form shows them.
 */
export function publicRangesOf(scope: CollectionScope): string[] {
  const listed = [...rangesIn(scope.follow?.subnetLimit), ...(scope.scanSubnets ?? []).flatMap(rangesIn)];
  return [...new Set(listed.filter(isPublicRange))];
}

/** `scope` with its public ranges taken out of the limit and of the scan; all else as it was. */
export function withoutPublicRanges(scope: CollectionScope): CollectionScope {
  const kept = (r: string) => !isPublicRange(r);
  return {
    ...scope,
    ...(scope.follow ? { follow: { ...scope.follow, subnetLimit: rangesIn(scope.follow.subnetLimit).filter(kept).join(', ') || undefined } } : {}),
    ...(scope.scanSubnets ? { scanSubnets: scope.scanSubnets.flatMap(rangesIn).filter(kept) } : {}),
  };
}

/**
 * Whether `scope` still has a limit once its public ranges are left out.
 * A run held only to public ranges would, without them, follow every
 * private neighbour wherever it is: wider than what was collected, so
 * leaving them out is not offered there. A run that follows nothing has
 * no limit to lose.
 */
export function leavesALimit(scope: CollectionScope): boolean {
  if (!scope.follow) return true;
  const limit = rangesIn(scope.follow.subnetLimit);
  return limit.length === 0 || limit.some((r) => !isPublicRange(r));
}

/**
 * Why pressing "Collect again" sends nothing yet, or null when one press
 * collects: the earlier run's login was typed at the time and has to be
 * typed again, or its subnets hold public ranges, which the person is
 * shown and then keeps or leaves out before the run starts.
 */
export function waitsForThePerson(scope: CollectionScope): { typeLogin: boolean; publicRanges: string[] } | null {
  const publicRanges = publicRangesOf(scope);
  const typeLogin = !scope.credentialId;
  return typeLogin || publicRanges.length ? { typeLogin, publicRanges } : null;
}

/** Where a run goes and how, as Discover's form holds it: how far
 *  neighbours are followed and inside which subnets, the ones scanned, the
 *  kinds of device logged in to, and the way each device is reached. */
export type WhereForm = {
  maxHops: number;
  maxDevices: number;
  subnets: string[];
  /** The subnets among them whose scan box is ticked. */
  sweep: string[];
  followAnywhere: boolean;
  loginClasses: DeviceClassName[];
  transport: 'ssh' | 'telnet' | 'sshThenTelnet';
  hopThrough: boolean;
  jump: JumpServerChoice;
};

/** The kinds of device a run that named none logs in to. */
export const INFRASTRUCTURE_KINDS: readonly DeviceClassName[] = ['router', 'switch', 'firewall', 'wireless-controller'];

/** The input's fields the form's `WhereForm` is sent as. */
type WhereInput = Pick<CollectionInput, 'follow' | 'scanSubnets' | 'loginClasses' | 'transport' | 'hopThrough' | 'jumpServer'>;

/** That part of the form as a run is sent it. */
export function whereInput(f: WhereForm): WhereInput {
  return {
    follow: { maxHops: f.maxHops, maxDevices: f.maxDevices, subnetLimit: f.subnets.join(', ') || undefined, followAnywhere: f.followAnywhere },
    scanSubnets: scannedOf(f.subnets, f.sweep),
    loginClasses: f.loginClasses,
    transport: f.transport,
    hopThrough: f.hopThrough,
    jumpServer: f.jump.on ? { host: f.jump.host.trim(), port: f.jump.port, credentialId: f.jump.credentialId ?? '', reach: f.jump.reach.trim() } : undefined,
  };
}

/**
 * What the form gives a held scope when the run starts, whatever the scope
 * says: the targets, the port, the OS and role given, light commands only,
 * the login, the API login and the FMC, what belongs to the press (a preview
 * or not, the diagnostic, asking again) and the collector's pace where the
 * form sets one. The saved-login rules stay the earlier run's.
 */
const FROM_THE_FORM = [
  'projectId', 'targets', 'port', 'osHint', 'roleOverride', 'planOnly', 'lightOnly', 'credentialId', 'keepDiagnostic', 'askAgain',
  'apiCredentialId', 'fmcHost', 'sessionRetries', 'loginGapSecs', 'jumpGapSecs', 'commandPauseMs',
] as const satisfies readonly (keyof CollectionInput)[];

/** What the form gives it only where it was changed there: shown, and left
 *  as it is, each goes out exactly as the earlier run was sent it. */
const WHERE = ['follow', 'scanSubnets', 'loginClasses', 'transport', 'hopThrough', 'jumpServer'] as const satisfies readonly (keyof WhereInput)[];

/**
 * The input that collects a held scope with what the form now holds: the
 * scope, and over it each of the form's own fields it sends, so that what
 * the form shows is what the run is sent. The SNMP login is the form's where
 * it names one and the earlier run's otherwise.
 */
export function heldInput(scope: CollectionScope, form: CollectionInput): CollectionInput {
  const input: CollectionInput = { ...scope, projectId: form.projectId, planOnly: form.planOnly, keepDiagnostic: form.keepDiagnostic };
  const into = input as Record<string, unknown>;
  for (const key of FROM_THE_FORM) if (key in form) into[key] = form[key];
  const shown = whereInput(formOf(scope));
  for (const key of WHERE) if (key in form && JSON.stringify(form[key]) !== JSON.stringify(shown[key])) into[key] = form[key];
  if (form.snmpCredentialId) input.snmpCredentialId = form.snmpCredentialId;
  return input;
}

/**
 * The fields of Discover's form a held scope is shown in. They are also
 * fields the project keeps of its own scan, which a held run is not.
 */
export type ScopeForm = WhereForm & {
  engine: 'collector' | 'classic';
  seed: string;
  port: number;
  osHint: string;
  role: string;
  lightOnly: boolean;
  credentialId: string | null;
  apiCredentialId: string | undefined;
  fmcHost: string;
};

/**
 * What a scope puts in those fields for the person to read, and to type
 * its login over: its devices on one line, its port, the OS and role it
 * was given, light commands only, its logins by id and its FMC; how far it
 * followed and inside which subnets, where none is no boundary; on the
 * collector, which is what collected it.
 */
export function formOf(scope: CollectionScope): ScopeForm {
  const scanned = (scope.scanSubnets ?? []).flatMap(rangesIn);
  const jump = scope.jumpServer;
  return {
    engine: 'collector',
    seed: scope.targets.split(/\n/).map((x) => x.trim()).filter(Boolean).join(', '),
    port: scope.port || 22,
    osHint: scope.osHint ?? '',
    role: scope.roleOverride ?? '',
    lightOnly: !!scope.lightOnly,
    credentialId: scope.credentialId ?? null,
    apiCredentialId: scope.apiCredentialId,
    fmcHost: scope.fmcHost ?? '',
    maxHops: scope.follow?.maxHops ?? 0,
    maxDevices: scope.follow?.maxDevices || DEVICE_LIMIT_DEFAULT,
    subnets: [...new Set([...rangesIn(scope.follow?.subnetLimit), ...scanned])],
    sweep: scanned,
    followAnywhere: !!scope.follow?.followAnywhere,
    loginClasses: scope.loginClasses?.length ? (scope.loginClasses as DeviceClassName[]) : [...INFRASTRUCTURE_KINDS],
    transport: scope.transport ?? 'ssh',
    hopThrough: !!scope.hopThrough,
    jump: { on: !!jump, host: jump?.host ?? '', port: jump?.port || 22, credentialId: jump?.credentialId || undefined, reach: jump?.reach ?? '' },
  };
}

/**
 * What the project keeps of those fields: what the form held before a run
 * was put in it, while one is held, and what it shows otherwise. A held
 * run is for one press, so collecting an earlier run again changes nothing
 * of the scan the project remembers.
 */
export function savedOf(shown: ScopeForm, before: ScopeForm | null | undefined): ScopeForm {
  return before ?? shown;
}

/**
 * Whether the form holds a login a run can start with: a saved one, or a
 * user name typed with its password. For a held run a user name is
 * enough: the login it was collected with may have had no password, and
 * the collector asks for no more than a name.
 */
export function loginGiven(form: { credentialId: string | null | undefined; username: string; password: string }, held: boolean): boolean {
  if (form.credentialId) return true;
  return held ? !!form.username.trim() : !!(form.username && form.password);
}
