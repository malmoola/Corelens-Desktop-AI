/**
 * What a collection run did not visit, in words.
 *
 * The run keeps a reason for every address a device named and it did not
 * go to: the device limit, the hop limit, the subnet boundary, a kind of
 * device not logged into, no address to reach it on. A run the device
 * limit cut short says so first; the rest is a list by reason.
 *
 * Beside those, what its tables named and nothing follows (routing
 * neighbours, network makers' MACs in ARP, routed networks no subnet of the
 * run covers): candidates a person may add to the next run's seeds.
 */
import type { LeftOut, Unreached, UnreachedKind } from './ipc';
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

const KINDS: UnreachedKind[] = ['routingNeighbor', 'networkVendor', 'uncoveredPrefix'];

/** One candidate, in words: what said so and why it is one. */
export type UnreachedItem = Unreached & { note: string };

/**
 * What the run saw and nothing followed, grouped by why each is a
 * candidate: routing neighbours, then network makers' MACs, then routed
 * networks. Empty groups are left out.
 */
export function unreachedGroups(left: LeftOut | undefined | null): { kind: UnreachedKind; title: string; items: UnreachedItem[] }[] {
  const all = left?.unreached ?? [];
  return KINDS.map((kind) => {
    const items = all.filter((u) => u.kind === kind).map((u) => ({ ...u, note: t(`unreached.note.${kind}`, { detail: u.detail, seenOn: u.seenOn }) }));
    return { kind, title: t(`unreached.title.${kind}`, { count: items.length }), items };
  }).filter((g) => g.items.length > 0);
}

/** The candidates that can be seeds: addresses, not networks, which are swept first. */
export function seedable(items: Unreached[]): string[] {
  return items.filter((u) => u.kind !== 'uncoveredPrefix' && !u.address.includes('/')).map((u) => u.address);
}

/** The seeds typed so far with `more` after them, each once, one per line. */
export function withSeeds(typed: string, more: string[]): string {
  const have = typed.split(/[\s,;]+/).map((s) => s.trim()).filter(Boolean);
  return [...new Set([...have, ...more.map((s) => s.trim()).filter(Boolean)])].join('\n');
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
