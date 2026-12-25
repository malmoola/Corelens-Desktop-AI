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

/**
 * Whether a port is a device's management port rather than one of its
 * data ports: `mgmt0`, `Management1`, `fxp0`, `me0`, `oob`; and on a switch
 * `Gi0/0`, `Fa0` or, on one that runs Linux, `eth0`, the out-of-band port of
 * the chassis. On a router those are ordinary ports, which is why the device is asked about.
 */
export function isManagementPort(port: string, onSwitch: boolean): boolean {
  const p = port.trim().toLowerCase().replace(/\s+/g, '');
  if (!p) return false;
  if (/^(mgmt|mgmteth|management|ma|oob|fxp|vme|me|em)\d+([/.:]\d+)*$/.test(p) || p === 'oob' || p === 'mgmt') return true;
  // As it is written: `Eth0` is a SONiC switch's first data port, `Ethernet0`.
  if (onSwitch && port.trim() === 'eth0') return true;
  return onSwitch && /^(gi|gigabitethernet|gig)0\/0$|^(fa|fastethernet)0$/.test(p);
}

/** The neighbours a device is cabled to, as far as anything said. */
export function cabledNeighbours(d: Pick<CrawledDevice, 'neighbors'>): Neighbor[] {
  return (d.neighbors ?? []).filter((n) => !isWayOut(n));
}

/**
 * Whether a device was read for its neighbours, by the protocol named or by
 * any: whether one it does not list is one it does not see. A platform with
 * no such table, or one that refused the command, says nothing of what it
 * is plugged into. A result that does not say which tables were read is
 * taken at its word.
 */
export function hearsNeighbours(d: Pick<CrawledDevice, 'neighborTables'>, protocol?: 'cdp' | 'lldp'): boolean {
  const read = d.neighborTables;
  if (!read) return true;
  return protocol ? read.includes(protocol) : read.length > 0;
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
