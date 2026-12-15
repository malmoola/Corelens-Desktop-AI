/**
 * What kind of statement a neighbour record is.
 *
 * Most are a device heard on a port by a discovery protocol, or a cable
 * something else established. Two are not, and anything that counts cables
 * has to know: a device another one manages over the network with no port
 * named (kept apart, in `managed`), and the next hop of a default route,
 * which is an address a routing table names and nothing anyone heard.
 */
import type { CrawledDevice, Neighbor } from './ipc';

/** The next hop of a default route: the way out, known by its address. */
export function isWayOut(n: Pick<Neighbor, 'discoveredBy'>): boolean {
  return n.discoveredBy === 'defaultRoute';
}

/** The neighbours a device is cabled to, as far as anything said. */
export function cabledNeighbours(d: Pick<CrawledDevice, 'neighbors'>): Neighbor[] {
  return (d.neighbors ?? []).filter((n) => !isWayOut(n));
}

/** Every other device a device names, cabled or not: its neighbours, the
 *  devices it manages, the way out. For whether a device is known at all. */
export function namedBy(d: Pick<CrawledDevice, 'neighbors' | 'managed'>): Neighbor[] {
  return [...(d.neighbors ?? []), ...(d.managed ?? [])];
}

/** Every address a device's default route names as its next hop, each
 *  once, the device's one default next hop first: two providers at equal
 *  cost are two. A result kept from before a run listed them has the one. */
export function defaultNextHops(d: Pick<CrawledDevice, 'defaultNextHop' | 'defaultNextHops'>): string[] {
  const out: string[] = [];
  for (const hop of [d.defaultNextHop, ...(d.defaultNextHops ?? []).map((h) => h.address)]) {
    const address = hop?.trim();
    if (address && !out.includes(address)) out.push(address);
  }
  return out;
}
