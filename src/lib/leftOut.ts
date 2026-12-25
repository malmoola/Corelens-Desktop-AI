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

/**
 * The addresses the device limit left waiting, each once, in the order the
 * run had them: what the next run may start from. Nothing when the limit
 * did not end the run.
 */
export function limitAddresses(left: LeftOut | undefined | null): string[] {
  if (!left || left.deviceLimit === null || left.deviceLimit === undefined) return [];
  const limit = `the limit of ${left.deviceLimit} devices`;
  return [...new Set(left.notFollowed.filter((n) => n.reason.startsWith(limit)).map((n) => n.address))];
}

/** One line when the device limit ended the run with addresses left; nothing otherwise. */
export function leftOutLine(left: LeftOut | undefined | null): string | null {
  if (!left || left.deviceLimit === null || left.deviceLimit === undefined) return null;
  const count = cutByLimit(left) || left.notFollowed.length;
  if (count === 0) return null;
  return t('discover.stoppedAtLimit', { devices: t('plural.device', { count: left.deviceLimit }), count });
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

/** How much of a group is ticked: what its own tick-all box shows. */
export function groupPicked(picked: readonly string[], group: readonly string[]): 'all' | 'some' | 'none' {
  const have = new Set(picked);
  const n = group.filter((a) => have.has(a)).length;
  return n === 0 ? 'none' : n === group.length ? 'all' : 'some';
}

/** The ticks after a group is ticked, or unticked, at once: every other
 *  address stays as it was, and none is ticked twice. */
export function withGroupPicked(picked: readonly string[], group: readonly string[], on: boolean): string[] {
  const of = new Set(group);
  const rest = picked.filter((a) => !of.has(a));
  return on ? [...rest, ...new Set(group)] : rest;
}

/** The most targets a collection run takes at once; the backend refuses
 *  a run with more (`DEVICES_MOST` in src-tauri/src/collection.rs). */
export const SEEDS_MOST = 5000;

/** What adding addresses to the seeds came to: the seeds, one per line,
 *  how many were added, and how many were not because the list would
 *  then hold more than a run takes. */
export type SeedsAdded = { text: string; added: number; leftOut: number };

/** The seeds typed so far with `more` after them, each once, one per line,
 *  never more than `most` of them in all: those past it are left out and
 *  counted, so the next run is not refused for its size. */
export function withSeedsCounted(typed: string, more: string[], most: number = SEEDS_MOST): SeedsAdded {
  const have = [...new Set(typed.split(/[\s,;]+/).map((s) => s.trim()).filter(Boolean))];
  const seen = new Set(have);
  const fresh = [...new Set(more.map((s) => s.trim()).filter(Boolean))].filter((a) => !seen.has(a));
  const room = Math.max(0, most - have.length);
  const taken = fresh.slice(0, room);
  return { text: [...have, ...taken].join('\n'), added: taken.length, leftOut: fresh.length - taken.length };
}

/** The seeds typed so far with `more` after them, each once, one per line. */
export function withSeeds(typed: string, more: string[]): string {
  return withSeedsCounted(typed, more).text;
}

/** The heading of what was not visited: the network devices' addresses are
 *  counted, and where only hosts were left it is no more than a note. */
export function notVisited(left: LeftOut): { title: string; onlyHosts: boolean } {
  const devices = left.notFollowed.filter((n) => !n.host).length;
  return devices > 0
    ? { title: t('discover.notVisitedTitle', { count: devices }), onlyHosts: false }
    : { title: t('discover.hostsNotVisitedTitle', { count: left.notFollowed.length }), onlyHosts: true };
}

/** The addresses not visited, grouped by why, the largest group first, and
 *  the hosts' in a group of their own after them. */
export function leftOutGroups(left: LeftOut | undefined | null): { reason: string; addresses: string[] }[] {
  const groups = new Map<string, string[]>();
  const hosts = (left?.notFollowed ?? []).filter((n) => n.host).map((n) => n.address);
  for (const n of (left?.notFollowed ?? []).filter((n) => !n.host)) {
    const reason = n.reason.charAt(0).toUpperCase() + n.reason.slice(1);
    groups.set(reason, [...(groups.get(reason) ?? []), n.address]);
  }
  return [...groups.entries()].map(([reason, addresses]) => ({ reason, addresses })).sort((a, b) => b.addresses.length - a.addresses.length)
    .concat(hosts.length > 0 ? [{ reason: t('discover.hostsNotVisited'), addresses: hosts }] : []);
}
