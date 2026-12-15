/**
 * Choosing which silent devices belong on the diagram.
 *
 * A switch knows about everything plugged into it, and on a flat /24 that can
 * be two hundred things. Drawing all of them buries the topology the diagram
 * exists to show, so nothing is drawn unless it is asked for.
 *
 * The filter is deliberately about what someone is looking for — a vendor, a
 * subnet, a particular port — rather than a count. "Show me the Axis cameras"
 * is a question about a network; "show me the first fifty" is not.
 */
import type { AttachedDevice, CrawledDevice, Neighbor } from './ipc';
import { subnetOf } from './subnetGroups';
import { cabledNeighbours, namedBy } from './neighbourKinds';
import { identity, macKey, shortInterface } from './topology';

export interface AttachedFilter {
  /** Substring of the maker's name, case-insensitive. Empty matches any. */
  vendor?: string;
  /** Only devices whose address is in this /24. Empty matches any. */
  subnet?: string;
  /** Substring of the port name, case-insensitive. Empty matches any. */
  port?: string;
  /** Skip anything on a switch port carrying more than this many addresses.
   *  A port with twenty leads to another switch, and what is behind it
   *  belongs to that switch's diagram rather than this one. Says nothing of
   *  what is listed on an interface or a wireless network. */
  maxPerPort?: number;
  /** Only devices whose address is known. Something with no address can be
   *  drawn but never checked. */
  addressedOnly?: boolean;
}

/**
 * What kind of place a sighting names, nearest first.
 *
 * A switch's MAC table and a firewall's device list both say "this address,
 * on this port", and they do not mean the same thing. A switch port is a
 * socket; a firewall's interface, an SSID and a VLAN interface each carry a
 * whole network, and a count of what is on one says nothing about cabling.
 */
export type SightingPlace =
  /** A client of this access point or controller. */
  | 'radio'
  /** A switch port, from the MAC table. */
  | 'port'
  /** Behind a device, on no port of it that anything named. */
  | 'behind'
  /** A layer-3 interface: the network behind it, not a socket. */
  | 'interface'
  /** A router or firewall that knows the address and named no interface. */
  | 'nowhere';

/** One silent device, and which switch port it hangs off. */
export interface AttachedOn {
  device: AttachedDevice;
  /** Hostname of the switch that learned it. */
  host: string;
  /** And its address: two switches can share a name. */
  hostAddress?: string;
  /** What kind of place that is. Worked out from the sighting alone where
   *  it is absent. */
  place?: SightingPlace;
  /** The device that port leads to, where one end of the cable said so:
   *  what was learned there is behind that device, not plugged in here. For
   *  a wireless client, the access point its controller names. */
  behind?: { host: string; hostAddress?: string };
  /** A device the crawl knows by other means: one it reached, or one a
   *  neighbour reported. Kept only as evidence of a cable. */
  known?: boolean;
}

/** An interface that belongs to a VLAN rather than to a socket. The
 *  spellings other than `Vlan` are from vendor documentation (Junos `irb`
 *  and `vlan` units, Comware `Vlan-interface`, VRP `Vlanif`, IOS `BVI` and
 *  `BDI`, FastIron `ve`). */
const VLAN_INTERFACE = /^(?:vlan-interface|vlanif|vlan|vl|irb|bvi|bdi|ve)[ .\-_]?\d+$/i;

const portKey = (name: string) => shortInterface(name).toLowerCase();

/**
 * What kind of place one sighting names.
 *
 * **The engine's word first, where it gave one.** A sighting says what it
 * is: a MAC table's entry on a port, a host a firewall or router lists on
 * an interface, a client of a wireless network. A wireless client listed
 * under an access point or a controller is that radio's client. A host
 * merely learned towards an access point comes as a switch-port sighting
 * with no port: it is behind the access point, by wire or by radio nobody
 * said. What the device says of its own ports still refines the rest: a
 * port the device calls routed, a VLAN's interface and a port with an
 * address on it are no sockets, and a port it printed a switchport mode
 * for is one.
 *
 * **Without it, worked out here**, for a result kept from before the
 * engines said: from what the device is and says about its ports, never
 * from the look of a name. Whatever an access point or a controller lists
 * is its client. A firewall's `internal` is a layer-3 interface because a
 * firewall learns its neighbours from ARP, leases and its own device list,
 * which are kept per interface; a router or firewall has a switch port
 * only where it printed a switchport mode for one; a count of zero was one
 * engine's mark for "not a port count".
 */
export function placeOf(a: AttachedDevice, host?: CrawledDevice): SightingPlace {
  const said = a.portKind;
  const radio = host?.class === 'access-point' || host?.class === 'wireless-controller';
  if (radio && (said === undefined || said === 'ssid')) return 'radio';
  const routes = host?.class === 'firewall' || host?.class === 'router';
  const port = a.port.trim();
  if (!port) {
    // A device that answered for itself and named no interface knows the
    // address and not where it is. One that was only reported has hosts
    // behind it because something else placed them there.
    return routes && host?.reachedBy !== 'reported' ? 'nowhere' : 'behind';
  }
  // A wireless network is never a socket.
  if (said === 'ssid') return 'interface';
  if (said === undefined && a.portPopulation === 0) return 'interface';
  if (VLAN_INTERFACE.test(port)) return 'interface';
  const mode = host?.portVlans?.find((p) => portKey(p.port) === portKey(port))?.mode;
  if (mode === 'routed') return 'interface';
  if (mode) return 'port';
  if (said === 'l3_interface') return 'interface';
  // Not by the addresses it lists: the interface its management address is
  // on can arrive with no interface named beside it.
  if (said === undefined && routes) return 'interface';
  const addressed = (host?.addresses ?? []).some((x) => x.interface?.trim() && portKey(x.interface) === portKey(port));
  return addressed ? 'interface' : 'port';
}

const PLACE_RANK: Record<SightingPlace, number> = { radio: 0, port: 1, behind: 2, interface: 3, nowhere: 4 };

const placeOfSighting = (s: AttachedOn): SightingPlace => s.place ?? (s.behind ? 'behind' : placeOf(s.device));

/** A name as an identity, or nothing where it is no name at all. */
function nameKey(name: string | null | undefined): string | null {
  const key = identity(name ?? '', '');
  return key.startsWith('n:') ? key : null;
}

const macId = (mac: string | null | undefined) => {
  const key = macKey(mac);
  return key ? `m:${key}` : null;
};
const addressId = (ip: string | null | undefined) => (ip?.trim() ? `a:${ip.trim()}` : null);
const present = (ids: (string | null)[]) => ids.filter((x): x is string => x !== null);

/** Everything a device the crawl reached is known by: its addresses, its
 *  names, its bridge and member MACs. */
export function deviceIdentifiers(d: CrawledDevice): string[] {
  return present([
    ...[d.address, d.probeTarget, ...(d.addresses ?? []).map((x) => x.ip)].map(addressId),
    ...(d.spanningTree ?? []).map((i) => macId(i.bridgeAddress)),
    ...(d.stack?.members ?? []).map((m) => macId(m.mac)),
    ...(d.ownMacs ?? []).map((m) => macId(m.mac)),
    nameKey(d.hostname),
    nameKey(d.dnsName),
  ]);
}

/** Everything a reported neighbour is known by. */
export function neighborIdentifiers(n: Neighbor): string[] {
  return present([
    macId(n.chassisId),
    macId(n.peerMac),
    ...n.addresses.map((x) => addressId(x.ip)),
    nameKey(n.shortName || n.deviceId),
  ]);
}

/** What a sighting can be recognised by, strongest first. */
export function sightingIdentifiers(a: AttachedDevice): string[] {
  return present([macId(a.mac), addressId(a.address), nameKey(a.hostname)]);
}

/**
 * A virtual router's address: the protocol and the group it stands for.
 *
 * These prefixes are reserved for a protocol, so the registry that owns one
 * is not who built the router answering on it. VRRP's `00:00:5e:00:01:xx`
 * (and `:02:` for IPv6) is the standard's; the HSRP and GLBP forms are from
 * Cisco's documentation.
 */
export function virtualRouterOf(mac: string | null | undefined): { protocol: 'VRRP' | 'HSRP' | 'GLBP'; group: number } | null {
  const hex = macKey(mac);
  if (!hex) return null;
  const tail = (from: number) => parseInt(hex.slice(from), 16);
  if (hex.startsWith('00005e0001') || hex.startsWith('00005e0002')) return { protocol: 'VRRP', group: tail(10) };
  if (hex.startsWith('00000c07ac')) return { protocol: 'HSRP', group: tail(10) };
  if (hex.startsWith('00000c9ff') || hex.startsWith('000573a00')) return { protocol: 'HSRP', group: tail(9) };
  // Six zero bits, then ten of group, then the forwarder's number.
  if (hex.startsWith('0007b40') && parseInt(hex[7]!, 16) <= 3) return { protocol: 'GLBP', group: parseInt(hex.slice(6, 10), 16) };
  return null;
}

/**
 * Who made the thing, where a MAC can say.
 *
 * A virtual router's address is registered to whoever keeps the protocol's
 * block — for VRRP the address registry itself — and that is not who built
 * the router answering on it.
 */
export function makerOf(a: Pick<AttachedDevice, 'mac' | 'vendor'>): string | null {
  return virtualRouterOf(a.mac) ? null : (a.vendor ?? null);
}

/**
 * Which device each port leads to, for every port either end of a cable
 * named.
 *
 * A device that heard a neighbour on a port names it itself. One that heard
 * nothing may still be named by the far end — an access point that says
 * which switch port it is plugged into, on a switch that does not listen.
 */
function portsThatLead(devices: CrawledDevice[]): Map<CrawledDevice, Map<string, { host: string; hostAddress?: string }>> {
  const leads = new Map<CrawledDevice, Map<string, { host: string; hostAddress?: string }>>();
  const lead = (d: CrawledDevice, port: string | null, to: { host: string; hostAddress?: string }) => {
    if (!port?.trim() || !to.host) return;
    const ports = leads.get(d) ?? new Map<string, { host: string; hostAddress?: string }>();
    if (!ports.has(portKey(port))) ports.set(portKey(port), to);
    leads.set(d, ports);
  };
  const byId = new Map<string, CrawledDevice[]>();
  for (const d of devices) {
    for (const id of deviceIdentifiers(d)) byId.set(id, [...(byId.get(id) ?? []), d]);
  }
  for (const d of devices) {
    // Cables only: the next hop of a default route is an address a routing
    // table names, and what is learned on the port it leaves by is not
    // behind it.
    for (const n of cabledNeighbours(d)) {
      const address = n.addresses.find((x) => x.ip?.trim())?.ip.trim();
      lead(d, n.localInterface, { host: n.shortName || n.deviceId, ...(address ? { hostAddress: address } : {}) });
      // The far end, where it is one device of this run and no other.
      const far = neighborIdentifiers(n)
        .map((id) => byId.get(id))
        .find((found) => found?.length === 1 && found[0] !== d)?.[0];
      if (far) lead(far, n.remoteInterface, { host: d.hostname, hostAddress: d.address });
    }
  }
  return leads;
}

/**
 * The devices of a run by the name each is known under, for a sighting
 * that names one: a wireless client's access point, as its controller
 * names it.
 *
 * A name two boxes answer to names neither. Access points left with their
 * default name are told apart by their chassis MAC, and devices that were
 * each reached by their address.
 */
function devicesByName(devices: CrawledDevice[], notVisited: Neighbor[]): Map<string, { host: string; hostAddress?: string }> {
  const seen = new Map<string, { host: string; hostAddress?: string; chassis: Set<string>; reachedAt: Set<string> }>();
  const under = (name: string | null | undefined) => {
    const key = nameKey(name);
    if (!key) return null;
    const had = seen.get(key) ?? { host: name!.trim(), chassis: new Set<string>(), reachedAt: new Set<string>() };
    seen.set(key, had);
    return had;
  };
  for (const d of devices) {
    const entry = under(d.hostname);
    if (!entry) continue;
    if (d.address?.trim()) {
      entry.reachedAt.add(d.address.trim());
      entry.hostAddress = d.address.trim();
    }
  }
  const heard = (n: Neighbor) => {
    const entry = under(n.shortName || n.deviceId);
    if (!entry) return;
    const mac = macKey(n.chassisId);
    if (mac) entry.chassis.add(mac);
    entry.hostAddress ??= n.addresses.find((x) => x.ip?.trim())?.ip.trim();
  };
  for (const d of devices) for (const n of namedBy(d)) heard(n);
  for (const n of notVisited) heard(n);
  const one = new Map<string, { host: string; hostAddress?: string }>();
  for (const [key, e] of seen) {
    if (e.chassis.size > 1 || e.reachedAt.size > 1) continue;
    one.set(key, { host: e.host, ...(e.hostAddress ? { hostAddress: e.hostAddress } : {}) });
  }
  return one;
}

/**
 * Everything the crawl saw attached, before any filtering: each sighting
 * with the kind of place it names.
 *
 * A device's own tables list the device itself, and that is not a sighting
 * of anything, so it is left out here. A sighting of another device the
 * crawl knows is kept and marked, because on a quiet switch port it is
 * evidence of a cable.
 *
 * A wireless client whose controller names its access point is that access
 * point's client, where the run knows one device of that name: the place a
 * radio's own client list would give it, and nearer than any switch port
 * the same client is heard through.
 */
export function allAttached(devices: CrawledDevice[], notVisited: Neighbor[] = []): AttachedOn[] {
  const leads = portsThatLead(devices);
  const byName = devicesByName(devices, notVisited);
  const known = new Set<string>();
  for (const d of devices) {
    for (const id of deviceIdentifiers(d)) known.add(id);
    for (const n of namedBy(d)) for (const id of neighborIdentifiers(n)) known.add(id);
  }
  for (const n of notVisited) for (const id of neighborIdentifiers(n)) known.add(id);

  return devices.flatMap((d) => {
    const own = new Set(deviceIdentifiers(d));
    return (d.attached ?? []).flatMap((a): AttachedOn[] => {
      const ids = sightingIdentifiers(a);
      if (ids.some((id) => own.has(id))) return [];
      const where = placeOf(a, d);
      const radioKey = nameKey(a.accessPoint);
      const radio = radioKey && !own.has(radioKey) ? byName.get(radioKey) : undefined;
      const behind = radio ?? (where === 'port' ? leads.get(d)?.get(portKey(a.port)) : undefined);
      const maker = makerOf(a);
      return [{
        device: maker === (a.vendor ?? null) ? a : { ...a, vendor: maker },
        host: d.hostname,
        hostAddress: d.address,
        place: radio ? 'radio' : behind ? 'behind' : where,
        ...(behind ? { behind } : {}),
        ...(ids.some((id) => known.has(id)) ? { known: true } : {}),
      }];
    });
  });
}

/**
 * What someone typed, as a /24 to compare against.
 *
 * People write a subnet three ways — "192.168.77.0/24", "192.168.77.0" and
 * just "192.168.77" — and `subnetOf` only understands the middle one, because
 * a prefix length is not an octet.
 */
function asSubnet(query: string): string | null {
  const bare = query.trim().split('/')[0]?.trim() ?? '';
  if (!bare) return null;
  const octets = bare.split('.').filter((p) => p !== '');
  if (octets.length === 3) return subnetOf(`${octets.join('.')}.0`);
  if (octets.length === 4) return subnetOf(bare);
  return null;
}

/**
 * Whether a count of what shares a place is a count of what shares a port.
 *
 * Only on a switch port. What a firewall, a router or a controller lists on
 * an interface or a wireless network is the network there: one engine sends
 * no count for it and the other the size of that network, and neither says
 * anything is behind another switch.
 */
function countedAsPort(a: AttachedDevice, place?: SightingPlace): boolean {
  if (place) return place === 'port' || place === 'behind';
  return (a.portKind ?? 'switch_port') === 'switch_port';
}

/**
 * Whether one device answers the question being asked.
 *
 * `place` is what kind of place it was seen at, where the caller has
 * worked that out; without it the engine's own word for the sighting is
 * all there is.
 */
export function matchesFilter(a: AttachedDevice, filter: AttachedFilter, place?: SightingPlace): boolean {
  const { vendor, subnet, port, maxPerPort, addressedOnly } = filter;

  if (vendor?.trim()) {
    const want = vendor.trim().toLowerCase();
    if (!(a.vendor ?? '').toLowerCase().includes(want)) return false;
  }
  if (subnet?.trim()) {
    const want = asSubnet(subnet);
    if (!want) return false;
    if (!a.address || subnetOf(a.address) !== want) return false;
  }
  if (port?.trim()) {
    if (!a.port.toLowerCase().includes(port.trim().toLowerCase())) return false;
  }
  if (maxPerPort !== undefined && countedAsPort(a, place) && a.portPopulation > maxPerPort) return false;
  if (addressedOnly && !a.address) return false;
  return true;
}

/**
 * Which sighting of one MAC to believe.
 *
 * A MAC is learned by every switch between it and the seed, so the same
 * printer is reported by three of them. Something has to choose, and what this
 * used to choose was *the first sighting*, meaning the switch nearest the
 * seed — which is a fact about where the crawl started rather than about where
 * the printer is plugged in.
 *
 * **The rule, and it is the one every network management system uses: the
 * switch that sees it on the quietest port wins.** A switch seeing a MAC among
 * thirty others is seeing it through something; a switch seeing it alone on a
 * port has it in front of it. Port population is a count the switch itself
 * reported, so this is arithmetic over evidence rather than a guess.
 *
 * **Before the count, the kind of place.** A firewall lists every address on
 * the network behind an interface, by name, and its count is not a port
 * count at all; read as one it beat every switch port, and a camera a switch
 * had on a port of its own was drawn hanging off the firewall. So a client
 * of an access point is there; then a switch port; then "behind this
 * device"; and a layer-3 interface only when nothing nearer saw it.
 *
 * Ties are broken towards the sighting that knows more — an address resolved
 * from ARP — and then by host name, so the answer does not depend on the order
 * devices happened to be crawled in.
 */
export function bestSighting(sightings: AttachedOn[]): AttachedOn {
  return sightings.reduce((best, one) => {
    const [mine, theirs] = [PLACE_RANK[placeOfSighting(one)], PLACE_RANK[placeOfSighting(best)]];
    if (mine !== theirs) return mine < theirs ? one : best;
    if (one.device.portPopulation !== best.device.portPopulation) {
      return one.device.portPopulation < best.device.portPopulation ? one : best;
    }
    const knows = (s: AttachedOn) => (s.device.address ? 1 : 0);
    if (knows(one) !== knows(best)) return knows(one) > knows(best) ? one : best;
    return one.host.localeCompare(best.host) < 0 ? one : best;
  });
}

/** Every sighting of every MAC, grouped. */
export function sightingsByMac(devices: CrawledDevice[], notVisited: Neighbor[] = []): Map<string, AttachedOn[]> {
  const byMac = new Map<string, AttachedOn[]>();
  for (const entry of allAttached(devices, notVisited)) {
    const list = byMac.get(entry.device.mac);
    if (list) list.push(entry);
    else byMac.set(entry.device.mac, [entry]);
  }
  return byMac;
}

/**
 * The best sighting, with what the others knew and it did not.
 *
 * The switch that has a device on a port knows a MAC; the firewall that
 * leased it an address knows its name and what it is. The place comes from
 * the first and the rest from whoever had it.
 */
function resolved(sightings: AttachedOn[]): AttachedOn {
  const best = bestSighting(sightings);
  const d = { ...best.device };
  for (const { device: other } of sightings) {
    d.address ??= other.address;
    d.hostname ??= other.hostname;
    d.class ??= other.class;
    d.vendor ??= other.vendor;
    d.vlan ??= other.vlan;
    d.accessPoint ??= other.accessPoint;
  }
  const known = sightings.some((s) => s.known);
  return { ...best, device: d, ...(known ? { known } : {}) };
}

/**
 * Whether a resolved sighting is something to list and draw.
 *
 * Not one that names no place. And a device the crawl knows by other means
 * is not an attached device, with one exception: alone on a switch port it
 * is what shows the cable to it, where no protocol did.
 */
function listed(s: AttachedOn): boolean {
  const place = placeOfSighting(s);
  if (place === 'nowhere') return false;
  return !s.known || (place === 'port' && s.device.portPopulation === 1);
}

/**
 * The devices to draw, one place each.
 *
 * **Resolved before filtered**, which is the order that matters: filtering
 * first and deduplicating afterwards lets a filter knock out the true sighting
 * and leave a worse one standing, so a device would attach to the switch that
 * happened to survive rather than the switch it is on. A MAC that is only ever
 * seen on crowded ports is genuinely behind something — that is the
 * inferred switch, not an endpoint to draw here.
 */
export function selectAttached(
  devices: CrawledDevice[],
  filter: AttachedFilter,
  notVisited: Neighbor[] = [],
): AttachedOn[] {
  const out: AttachedOn[] = [];
  for (const sightings of sightingsByMac(devices, notVisited).values()) {
    const best = resolved(sightings);
    if (listed(best) && matchesFilter(best.device, filter, placeOfSighting(best))) out.push(best);
  }
  return out;
}

/** Every maker seen, with how many of each, for offering as choices. */
export function vendorCounts(devices: CrawledDevice[], notVisited: Neighbor[] = []): { vendor: string; count: number }[] {
  const counts = new Map<string, number>();
  // The same devices the list holds, so the makers offered are makers of
  // something in it.
  for (const { device } of selectAttached(devices, {}, notVisited)) {
    const name = device.vendor ?? 'Unknown maker';
    counts.set(name, (counts.get(name) ?? 0) + 1);
  }
  return [...counts.entries()]
    .map(([vendor, count]) => ({ vendor, count }))
    // Commonest first: the thing someone wants is usually the thing there is
    // a lot of.
    .sort((a, b) => b.count - a.count || a.vendor.localeCompare(b.vendor));
}

/**
 * How many devices behind one port before it is a switch rather than a socket
 *
 * Two is the honest lower bound — two MACs on one access port means something
 * is bridging — but the commonest cause of exactly two is a desk phone with a
 * PC plugged into its back, and a phone *is* a three-port switch. Calling that
 * "an unmanaged switch" is true and useless. Three is where it starts being
 * worth drawing.
 */
export const INFERRED_MINIMUM = 3;

/** A switch nobody manages, deduced from a crowded port. */
export interface InferredSwitch {
  /** The crawled switch that sees the crowd. */
  host: string;
  /** Its port, as the switch writes it. */
  port: string;
  /** The MACs behind it, in the order they were learned. */
  macs: string[];
}

/**
 * Ports with several devices behind them and no neighbour that announced
 * itself.
 *
 * **The "no neighbour" half is already decided by the time this runs**, and
 * that is what makes the inference safe: the crawler excludes every port with
 * an LLDP or CDP neighbour from `attached` before the front end sees it, so a
 * crowded port still in this list is one where the crawl asked and nothing
 * answered. The count is a number the switch itself reported. Neither half is
 * a guess; what stays unknown is what the box *is*, and the drawn node says so.
 *
 * **Only a switch port can have a switch on it.** A crowd on a firewall's or
 * router's layer-3 interface, on an SSID or on a VLAN interface is the
 * network that interface serves; an access point's clients are its clients;
 * hosts behind a device on no named port hang off that device; and a crowd
 * on a port that leads to a device either end named is behind that device.
 * None of those is a box nobody found, and a device the crawl knows is not
 * one of a crowd.
 *
 * Takes the already-resolved sightings, so it agrees about where
 * each MAC lives rather than counting the same device on three switches.
 */
export function inferredSwitches(chosen: AttachedOn[], atLeast = INFERRED_MINIMUM): InferredSwitch[] {
  const byPort = new Map<string, InferredSwitch>();
  for (const entry of chosen) {
    const { device, host } = entry;
    if (entry.known || entry.behind || placeOfSighting(entry) !== 'port') continue;
    const key = `${host} :: ${device.port}`;
    const held = byPort.get(key);
    if (held) held.macs.push(device.mac);
    else byPort.set(key, { host, port: device.port, macs: [device.mac] });
  }
  return [...byPort.values()]
    .filter((s) => s.macs.length >= atLeast)
    .sort((a, b) => b.macs.length - a.macs.length || a.host.localeCompare(b.host) || a.port.localeCompare(b.port));
}

/** Whether this sighting sits behind one of the inferred switches. */
export function behindInferred(entry: AttachedOn, inferred: InferredSwitch[]): InferredSwitch | undefined {
  if (entry.known || entry.behind) return undefined;
  return inferred.find((s) => s.port.trim() !== '' && s.host === entry.host && s.port === entry.device.port);
}

/** One attached device as a row somebody can read, before it is
 *  drawn. The subnet is the /24 its address is in, the way the filter
 *  reads it; a device with no address has none. */
export interface AttachedRow {
  address: string;
  mac: string;
  vendor: string;
  hostname: string;
  subnet: string;
  host: string;
  port: string;
  vlan: string;
}

export type AttachedColumn = keyof AttachedRow;

export function attachedRows(chosen: readonly AttachedOn[]): AttachedRow[] {
  return chosen.map(({ device, host }) => ({
    address: device.address ?? '',
    mac: device.mac,
    vendor: device.vendor ?? '',
    hostname: device.hostname ?? '',
    subnet: (device.address ? subnetOf(device.address) : null) ?? '',
    host,
    port: device.port,
    vlan: device.vlan ?? '',
  }));
}

/** Addresses sort as addresses (10.0.0.9 before 10.0.0.10); everything else
 *  as text, case-insensitively; an empty cell always sorts last. */
export function sortAttachedRows(rows: readonly AttachedRow[], key: AttachedColumn, dir: 1 | -1): AttachedRow[] {
  const ip = (s: string) => s.split('.').map(Number);
  const compare = (a: string, b: string) => {
    if (key === 'address' || key === 'subnet') {
      const [x, y] = [ip(a), ip(b)];
      if (x.length === 4 && y.length === 4 && x.every(Number.isFinite) && y.every(Number.isFinite)) {
        for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i]! - y[i]!;
        return 0;
      }
    }
    return a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });
  };
  return [...rows].sort((a, b) => {
    const [x, y] = [a[key], b[key]];
    // An empty cell is last whichever way the column is sorted.
    if (!x || !y) return !x && !y ? 0 : !x ? 1 : -1;
    return dir * compare(x, y);
  });
}

