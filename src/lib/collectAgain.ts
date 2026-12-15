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
import type { CollectionInput, CollectionRunSummary, CollectionScope } from './ipc';
import { isPublicRange } from './subnetReach';

const words = (text: string | undefined): string[] =>
  [...new Set((text ?? '').split(/[\s,;]+/).map((w) => w.trim().toLowerCase()).filter(Boolean))].sort();

const sorted = (list: string[] | undefined): string[] => [...new Set((list ?? []).flatMap((s) => words(s)))].sort();

/**
 * Where a scope goes and how far, written one way: the targets, the port,
 * the OS and role given, whether only light commands are sent, how far
 * neighbours are followed and within which subnets, the subnets scanned and
 * the kinds of device logged into. Order and spelling do not count, and
 * neither does which login is used: a run with a changed password is still
 * the same estate. Null for a run that kept no scope.
 */
export function scopeKey(scope: CollectionScope | null | undefined): string | null {
  if (!scope) return null;
  const follow = scope.follow
    ? { hops: scope.follow.maxHops, devices: scope.follow.maxDevices, within: words(scope.follow.subnetLimit), anywhere: !!scope.follow.followAnywhere }
    : null;
  return JSON.stringify({
    targets: words(scope.targets),
    port: scope.port,
    os: scope.osHint ?? '',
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

/** The input that collects `scope` again in the open project. */
export function againInput(scope: CollectionScope, projectId: string, choices: PressChoices): CollectionInput {
  return { ...scope, projectId, planOnly: false, keepDiagnostic: choices.keepDiagnostic, askAgain: choices.askAgain };
}

const rangesIn = (text: string | undefined): string[] => (text ?? '').split(/[\s,;]+/).map((r) => r.trim()).filter(Boolean);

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
