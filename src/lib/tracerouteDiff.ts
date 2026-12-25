import type { TracerouteHopDto } from './ipc';

/** A trace's hops, and whether it ran to its own end. */
export interface Trace {
  hops: TracerouteHopDto[];
  complete: boolean;
}

/**
 * Which hop numbers answered from a different set of routers than the
 * previous run against the same target — proof a path actually
 * moved after a failover, rather than reading two hop lists side by side
 * by eye. `null` previous (no earlier run this session) changes nothing.
 *
 * A hop counts as changed whenever its set of routers differs at all: a
 * new router, a lost one, or a hop that used to time out now answering
 * (or vice versa) are all real differences worth a look, not just a
 * router-for-router swap. A hop one of the two traces never came to, since
 * it was stopped or ran out of time, says nothing of the path.
 */
export function changedHops(
  previous: Trace | null,
  current: Trace,
): Set<number> {
  const changed = new Set<number>();
  if (!previous) return changed;
  const prevByHop = new Map(previous.hops.map((h) => [h.hop, hostSet(h)]));
  const cutAt = previous.complete ? null : lastHop(previous);
  const cutHere = current.complete ? null : lastHop(current);
  for (const hop of current.hops) {
    // Past where the last trace was cut short nobody looked.
    if (cutAt !== null && hop.hop > cutAt) continue;
    const prevHosts = prevByHop.get(hop.hop);
    const hosts = hostSet(hop);
    if (prevHosts && sameSet(prevHosts, hosts)) continue;
    // The hop a trace was cut short at may still have been waiting for
    // some of its probes: fewer routers there is not a change.
    if (prevHosts && hop.hop === cutAt && within(prevHosts, hosts)) continue;
    if (prevHosts && hop.hop === cutHere && within(hosts, prevHosts)) continue;
    changed.add(hop.hop);
  }
  return changed;
}

/** The last hop both traces were asked about, where one of them was cut
 *  short before the other ended, and whether that was the earlier one;
 *  null where neither was. */
export function comparedUpTo(previous: Trace, current: Trace): { hop: number; lastWasCut: boolean } | null {
  const cut = [previous, current].filter((t) => !t.complete);
  if (!cut.length) return null;
  const hop = Math.min(...cut.map(lastHop));
  if (hop >= Math.max(lastHop(previous), lastHop(current))) return null;
  return { hop, lastWasCut: !previous.complete && lastHop(previous) === hop };
}

const lastHop = (t: Trace): number => t.hops.reduce((n, h) => Math.max(n, h.hop), 0);

const within = (a: Set<string>, b: Set<string>): boolean => [...a].every((x) => b.has(x));

function hostSet(hop: TracerouteHopDto): Set<string> {
  return new Set(hop.probes.map((p) => p.host).filter((h): h is string => h != null));
}

function sameSet(a: Set<string>, b: Set<string>): boolean {
  if (a.size !== b.size) return false;
  for (const x of a) {
    if (!b.has(x)) return false;
  }
  return true;
}
