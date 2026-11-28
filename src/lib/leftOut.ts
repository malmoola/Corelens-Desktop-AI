/**
 * What a collection run did not visit, in words.
 *
 * The run keeps a reason for every address a device named and it did not
 * go to: the device limit, the hop limit, the subnet boundary, a kind of
 * device not logged into, no address to reach it on. A run the device
 * limit cut short says so first; the rest is a list by reason.
 */
import type { LeftOut } from './ipc';
import { t } from '../i18n';

/** The addresses the device limit left waiting. */
function cutByLimit(left: LeftOut): number {
  const limit = `the limit of ${left.deviceLimit} devices`;
  return left.notFollowed.filter((n) => n.reason.startsWith(limit)).length;
}

/** One line when the device limit ended the run with addresses left; nothing otherwise. */
export function leftOutLine(left: LeftOut | undefined | null): string | null {
  if (!left || left.deviceLimit === null || left.deviceLimit === undefined) return null;
  const count = cutByLimit(left) || left.notFollowed.length;
  if (count === 0) return null;
  return t('discover.stoppedAtLimit', { limit: left.deviceLimit, count });
}

/** The addresses not visited, grouped by why, the largest group first. */
export function leftOutGroups(left: LeftOut | undefined | null): { reason: string; addresses: string[] }[] {
  const groups = new Map<string, string[]>();
  for (const n of left?.notFollowed ?? []) {
    const reason = n.reason.charAt(0).toUpperCase() + n.reason.slice(1);
    groups.set(reason, [...(groups.get(reason) ?? []), n.address]);
  }
  return [...groups.entries()].map(([reason, addresses]) => ({ reason, addresses })).sort((a, b) => b.addresses.length - a.addresses.length);
}
