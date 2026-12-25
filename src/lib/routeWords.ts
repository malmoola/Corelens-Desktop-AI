/**
 * A route of a device's table in the words two readings of it are compared
 * in, whichever engine read it and whichever version kept it.
 *
 * A connected network is on an interface and has no next hop, though some
 * platforms print one: the device's own address, or the loopback. And a
 * protocol is itself, not the kind of route it learned (`O_ASE2`) nor the
 * name of its process (`ospf-UNDERLAY`).
 */
import { portKey, shortInterface } from './shortInterface';

export interface RouteSaid {
  protocol?: string | null;
  nextHops: readonly string[];
  interface?: string | null;
}

/** The protocol of a route; undefined for one nobody named. */
export function protocolOf(r: RouteSaid): string | undefined {
  const said = r.protocol?.trim().toLowerCase().split(/[\s,]/)[0] ?? '';
  // `other` is a protocol nobody named, and a device's own address on
  // a connected subnet is `local` to one reader and connected to another.
  if (!said || said === 'other') return undefined;
  if (said === 'local' || said === 'direct') return 'connected';
  return said.startsWith('o_') ? 'ospf' : said.replace(/^(ospf|bgp|eigrp|isis|rip)-.*$/, '$1');
}

/** Where a route sends: by what it is compared and by what it is shown;
 *  empty where nothing names it. */
export function waysOf(r: RouteSaid): { key: string; shown: string }[] {
  if (r.nextHops.length && protocolOf(r) !== 'connected') return r.nextHops.map((h) => ({ key: h.toLowerCase(), shown: h }));
  return r.interface ? [{ key: portKey(r.interface), shown: shortInterface(r.interface) }] : [];
}
