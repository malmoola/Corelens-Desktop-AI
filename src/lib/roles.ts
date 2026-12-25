/**
 * What part each crawled device plays: core, distribution, access,
 * edge, firewall, load balancer or wireless.
 *
 * Laid a diagram out top to bottom from each device's *type* and its
 * default route. A crawl calls every switch a switch, so the core and a closet
 * switch landed on the same row. This reads the evidence a crawl already has —
 * the platform string, spanning-tree root, how many trunks and access ports are
 * up, how many hosts are plugged in, which other switches it links to — and
 * says which role fits, with the reasons, so the operator can see why and
 * overrule it.
 *
 * Every rule is evidence, not a vendor's model list: model words are used only
 * where the product line is unambiguous about its job (a FortiGate is a
 * firewall), and never to tell a core switch from an access one.
 *
 * A switch's role is where it sits among the other switches, which no one
 * switch's own counts can say: an access switch with two uplinks and the
 * cores' management ports plugged into it has four switch neighbours, and
 * a distribution switch that routes looks like a core by itself. So the
 * switches are placed together (`tiersOf`): the top is where the network
 * leaves, each other switch is as many cables below it as it is, and a
 * switch with others below it aggregates them while one with none is where
 * the hosts are. A name is the weakest hint and is read last.
 *
 * A leaf-spine fabric is not such a tree: the network leaves by a leaf, and
 * it is the spines everything crosses. It is known by its VXLAN tunnels or
 * by its cabling (`fabricsIn`); its spines are the core and every leaf is
 * the same role, whatever is plugged into it. Two sites, or two pods, are a
 * fabric each; switches that join the spines of several are the core of them
 * all, and the spines the distribution.
 */
import { t } from '../i18n';
import type { CrawledDevice, DeviceClassName } from './ipc';
import { cabledNeighbours, defaultNextHops, isManagementPort, isWayOut } from './neighbourKinds';
import { portKey as shortPort } from './rings';
import type { DeviceType } from '../types/domain';

export type Role = 'core' | 'distribution' | 'access' | 'edge' | 'firewall' | 'load-balancer' | 'wireless';

export interface InferredRole {
  role: Role;
  reasons: string[];
}

export const ROLE_LABEL: Record<Role, string> = {
  core: 'Core',
  distribution: 'Distribution',
  access: 'Access',
  edge: 'Edge',
  firewall: 'Firewall',
  'load-balancer': 'Load balancer',
  wireless: 'Wireless',
};

/** The glyph a role draws with, so the layout puts it on the right row. */
export const ROLE_TYPE: Record<Role, DeviceType> = {
  core: 'core-switch',
  distribution: 'distribution-switch',
  access: 'access-switch',
  edge: 'router',
  firewall: 'firewall',
  'load-balancer': 'load-balancer',
  wireless: 'wireless-controller',
};

const FIREWALL = /\b(fortigate|fortiwifi|asa\s?\d|firepower|pa-\d|palo alto|srx\d|check ?point|sonicwall|sophos xg)\b/i;
const LOAD_BALANCER = /\b(big-?ip|netscaler|citrix adc|a10 thunder|kemp|avi vantage)\b/i;
const INFRA: ReadonlySet<DeviceClassName> = new Set(['switch', 'router', 'firewall']);

const key = (s: string) => s.trim().toLowerCase();

/** What a switch's own tables and its neighbours say about where it sits. */
interface SwitchFacts {
  device: CrawledDevice;
  /** The other switches it is cabled to, by a port that carries traffic. */
  peers: Set<string>;
  /** How the ports towards each of them carry it, where the switch says:
   *  as a link that is routed, or as one that is bridged. */
  carries: Map<string, 'routed' | 'bridged'>;
  /** Whether it is one end of VXLAN tunnels. */
  vtep: boolean;
  /** The firewalls and routers it is cabled to, as they are written. */
  gateways: string[];
  /** The providers' addresses its own default route leaves for. */
  waysOut: string[];
  /** Every address its default route names as a next hop. */
  nextHops: string[];
  /** Alone on a switch port. */
  hosts: number;
  /** Ports with a host on them, or a phone and the host behind it, or an
   *  access point, a phone, a camera or a printer heard on them. */
  edgePorts: number;
  upAccess: number;
  upTrunks: number;
  rootOf: number;
  trees: number;
  mostlyRoot: boolean;
  routed: boolean;
  /** Every switch, router and firewall it is cabled to, as before. */
  infra: number;
  /** The switches its spanning tree's root port and an unnumbered default
   *  route lead to, by the port each leaves by: a link-local next hop is
   *  whatever is at the other end of the link. */
  rootAt: Set<string>;
  routesOver: Set<string>;
  /** The other half of its MLAG pair. */
  pairedWith: Set<string>;
}

const EDGE_CLASSES: ReadonlySet<DeviceClassName> = new Set(['access-point', 'phone', 'camera', 'printer', 'endpoint', 'server']);

function factsOf(d: CrawledDevice, byName: ReadonlyMap<string, CrawledDevice>, roles: ReadonlyMap<string, InferredRole>): SwitchFacts {
  const self = key(d.hostname);
  const peers = new Set<string>();
  const gateways: string[] = [];
  const busy = new Set<string>();
  const edge = new Set<string>();
  const carries: SwitchFacts['carries'] = new Map();
  const channelOf = new Map((d.portChannels ?? []).flatMap((c) => c.members.map((m) => [shortPort(m), shortPort(c.name)] as const)));
  const rootPorts = new Set((d.spanningTree ?? []).flatMap((i) => [...(i.rootPort ? [i.rootPort] : []), ...i.ports.filter((p) => /^root/i.test(p.role)).map((p) => p.port)]).map(shortPort));
  const unnumbered = new Set((d.defaultNextHops ?? []).filter((h) => h.interface && /^fe[89ab][0-9a-f]:/i.test(h.address)).map((h) => shortPort(h.interface!)));
  const rootAt = new Set<string>();
  const routesOver = new Set<string>();
  const modeOf = new Map((d.portVlans ?? []).map((p) => [shortPort(p.port), p.mode]));
  // Its cables. The next hop of a default route is an address a routing
  // table names, not a switch or a router heard on a port.
  const cabled = cabledNeighbours(d);
  for (const n of cabled) {
    const name = (n.shortName || n.deviceId).trim();
    const k = key(name);
    if (!k || k === self) continue;
    const known = byName.get(k);
    const klass = known?.class ?? n.class;
    const role = roles.get(k)?.role;
    const port = n.localInterface ? shortPort(n.localInterface) : '';
    if (EDGE_CLASSES.has(klass)) {
      if (port) edge.add(port);
      continue;
    }
    if (port) busy.add(port);
    // A cable into a management port carries no traffic of the network:
    // a core's out-of-band port plugged into an access switch does not
    // put that switch beside the core.
    const farIsSwitch = klass === 'switch' && role === undefined;
    if (isManagementPort(n.localInterface ?? '', true) || isManagementPort(n.remoteInterface ?? '', farIsSwitch)) continue;
    if (role === 'firewall' || role === 'edge' || klass === 'firewall' || klass === 'router') {
      if (!gateways.includes(name)) gateways.push(name);
    } else if (farIsSwitch) {
      peers.add(k);
      const leaves = (ports: ReadonlySet<string>) => ports.has(port) || ports.has(channelOf.get(port) ?? '');
      if (port && leaves(rootPorts)) rootAt.add(k);
      if (port && leaves(unnumbered)) routesOver.add(k);
      const mode = modeOf.get(port);
      if (mode) carries.set(k, mode === 'routed' ? 'routed' : 'bridged');
    }
  }
  const infra = new Set(
    cabled.filter((n) => INFRA.has(n.class) || byName.has(key(n.shortName))).map((n) => key(n.shortName || n.deviceId)),
  ).size;
  // Alone on a switch port. What an interface lists is a network, however
  // it is counted.
  const onPorts = d.attached.filter((a) => (a.portKind ?? 'switch_port') === 'switch_port');
  const hosts = onPorts.filter((a) => a.portPopulation === 1).length;
  for (const a of onPorts) {
    const port = shortPort(a.port);
    if (a.portPopulation <= 2 && !busy.has(port)) edge.add(port);
  }
  const modes = d.portVlans ?? [];
  const up = new Set((d.ports ?? []).filter((p) => p.status === 'connected').map((p) => p.port));
  const stp = d.spanningTree ?? [];
  const rootOf = stp.filter((i) => i.isRoot).length;
  return {
    device: d,
    peers,
    carries,
    vtep: !!d.vtep || !!d.overlay?.vtep || (d.overlay?.segments ?? []).length > 0 || (d.tunnels ?? []).some((x) => x.kind.toLowerCase() === 'vxlan'),
    gateways,
    waysOut: d.neighbors.filter(isWayOut).map((n) => n.addresses[0]?.ip || n.shortName || n.deviceId),
    nextHops: defaultNextHops(d),
    hosts,
    edgePorts: edge.size,
    upAccess: modes.filter((m) => m.mode === 'access' && up.has(m.port)).length,
    upTrunks: modes.filter((m) => m.mode === 'trunk' && up.has(m.port)).length,
    rootOf,
    trees: stp.length,
    mostlyRoot: stp.length > 0 && rootOf / stp.length > 0.5,
    routed: (d.routes ?? []).some((r) => !['connected', 'local', 'static'].includes(r.protocol)),
    infra,
    rootAt,
    routesOver,
    pairedWith: new Set(d.ha?.kind === 'mlag' ? d.ha.peers.map(key) : []),
  };
}

/** What a switch's own name says of it. A weak hint, read only where
 *  nothing a device reports says: a name is what somebody typed. */
const NAMED_CORE = /(?:^|[^a-z])core(?:[^a-z]|$)/i;
const NAMED_AGGREGATION = /(?:^|[^a-z])(?:dist|distro|distribution|agg|aggr|aggregation)(?:[^a-z]|$)/i;

/** What the top of the network was told from, strongest first. */
type TopBy = 'leaves' | 'evidence' | 'root' | 'name' | 'count';

interface Tiers {
  /** How many cables below the top each placed switch sits; the top is 0. */
  depth: Map<string, number>;
  /** Each switch as it is written, the ones only a neighbour names too. */
  written: Map<string, string>;
  /** What the top was told from; absent where nothing told it. */
  by?: TopBy;
  /** The leaf-spine fabrics among them. */
  fabrics: Fabric[];
}

/** A leaf-spine fabric: the spines, and the leaves cabled to them. */
interface Fabric {
  spines: Set<string>;
  leaves: Set<string>;
  /** The switches above the spines of this fabric and another: super-spines. */
  above: Set<string>;
  /** Known by its tunnels, and not by how it is cabled alone. */
  tunnelled: boolean;
}

/** Whether `n` is all of `of`, or nearly: one in four may be missing, for a
 *  link that is down or a switch that was not read. */
const nearlyAll = (n: number, of: number) => n > 0 && n >= of - Math.floor(of / 4);

/**
 * The leaf-spine fabrics among the switches, a connected group at a time.
 *
 * By its tunnels: two or more switches that are ends of VXLAN tunnels are
 * leaves, and the switches that are not and are cabled to them, on links
 * that do not bridge, are the spines. The tunnels may join sites and pods
 * whose spines have no leaf in common: spines that share most of their
 * leaves are one pod's, each cabled to nearly all of that pod's leaves. A
 * switch cabled to a few leaves that other switches have more leaves beside
 * is no spine, nor is one hung off two leaves by a trunk. A campus may run
 * tunnels too, from its cores to its access switches over distribution
 * switches that have none, cabled as a fabric with two border leaves is:
 * only the names tell them apart, and are believed.
 *
 * By its cabling, where nothing tells of tunnels: every switch of the group
 * is a spine or a leaf, each cabled to nearly all of the other kind; no
 * spine is cabled to a spine, and a leaf to one other leaf at most, the
 * other half of its pair. There are more leaves than spines, or the hosts
 * are on the leaves and on no spine. Two access layers
 * under a pair of cores that are not cabled together look the same, and so
 * does a campus whose access switches route, with a pair of cores in place
 * of two leaves. So it is not taken for a fabric where a link between the
 * two kinds is known to bridge, where the network leaves by a would-be leaf
 * and the would-be spines route nothing and only have a gateway of their
 * own, where a would-be spine's default route goes to a would-be leaf, or
 * where the names say otherwise.
 */
function fabricsIn(facts: ReadonlyMap<string, SwitchFacts>, links: ReadonlyMap<string, ReadonlySet<string>>): Fabric[] {
  const out: Fabric[] = [];
  const on = (k: string) => links.get(k) ?? new Set<string>();
  const seen = new Set<string>();
  for (const start of links.keys()) {
    if (seen.has(start)) continue;
    const group = [start];
    seen.add(start);
    for (let i = 0; i < group.length; i += 1) {
      for (const p of on(group[i]!)) if (!seen.has(p)) { seen.add(p); group.push(p); }
    }
    if (group.length < 3) continue;
    const pods = byTunnels(group);
    if (pods) out.push(...pods);
    else {
      const fabric = byCabling(group);
      if (fabric) out.push(fabric);
    }
  }
  return out;

  /** How a link carries what crosses it, by whichever end says. */
  function carried(a: string, b: string) {
    return facts.get(a)?.carries.get(b) ?? facts.get(b)?.carries.get(a);
  }

  /** Whether a switch's name says a fabric's tiers are a campus's. */
  function namedOtherwise(spines: ReadonlySet<string>, leaves: ReadonlySet<string>) {
    const name = (k: string) => facts.get(k)?.device.hostname ?? '';
    return [...leaves].some((l) => NAMED_CORE.test(name(l))) || [...spines].some((s) => NAMED_AGGREGATION.test(name(s)));
  }

  /** The fabrics of one connected group, a pod each; undefined where no
   *  tunnel tells of any, and none where tunnels run over something else. */
  function byTunnels(group: readonly string[]): Fabric[] | undefined {
    const ends = new Set(group.filter((k) => facts.get(k)?.vtep));
    if (ends.size < 2) return undefined;
    // What each switch that is no end has of them.
    const under = new Map<string, string[]>();
    for (const k of group) {
      if (ends.has(k)) continue;
      const to = [...on(k)].filter((e) => ends.has(e));
      if (to.length >= 2 && to.every((e) => carried(k, e) !== 'bridged')) under.set(k, to);
    }
    const most = new Map<string, number>();
    for (const to of under.values()) for (const e of to) most.set(e, Math.max(most.get(e) ?? 0, to.length));
    for (const [k, to] of [...under]) if (to.filter((e) => nearlyAll(to.length, most.get(e)!)).length * 2 < to.length) under.delete(k);

    const pods: Fabric[] = [];
    const left = new Set(under.keys());
    for (const first of [...under.keys()].sort((a, b) => under.get(b)!.length - under.get(a)!.length)) {
      if (!left.has(first)) continue;
      const own = new Set(under.get(first)!);
      const members = [...left].filter((k) => under.get(k)!.filter((e) => own.has(e)).length * 2 > Math.max(own.size, under.get(k)!.length));
      for (const k of members) left.delete(k);
      const of = new Set(members.flatMap((k) => under.get(k)!));
      const spines = new Set(members.filter((k) => nearlyAll(under.get(k)!.length, of.size)));
      if (spines.size > 0) pods.push({ spines, leaves: new Set(), above: new Set(), tunnelled: true });
    }
    if (pods.length === 0) return undefined;
    const routedTo = (k: string, pod: Fabric) => [...pod.spines].filter((s) => on(k).has(s) && carried(k, s) !== 'bridged').length;
    for (const k of group) {
      if (pods.some((p) => p.spines.has(k))) continue;
      const to = pods.filter((p) => (ends.has(k) ? routedTo(k, p) > 0 : nearlyAll(routedTo(k, p), p.spines.size)));
      // On the spines of several and the end of no tunnel: it joins them.
      if (!ends.has(k) && to.length > 1) for (const p of to) p.above.add(k);
      else for (const p of to.slice(0, 1)) p.leaves.add(k);
    }
    return pods.filter((p) => !namedOtherwise(p.spines, p.leaves));
  }

  function byCabling(group: readonly string[]): Fabric | undefined {
    if (group.length < 5) return undefined;
    // Every spine has as many switches on it as any switch has, or, where
    // there are few leaves, as a paired leaf does.
    const most = Math.max(...group.map((k) => on(k).size));
    const tried = new Set<string>();
    let tries = 0;
    for (const x of group) {
      if (on(x).size !== most || tried.has(x)) continue;
      // Any spine is enough to find the rest by, so a few tries tell.
      tries += 1;
      if (tries > 8) break;
      const spines = new Set(group.filter((k) => k === x || (!on(x).has(k) && [...on(k)].filter((p) => on(x).has(p)).length * 2 > on(k).size)));
      for (const s of spines) tried.add(s);
      const leaves = new Set(group.filter((k) => !spines.has(k)));
      if (isFabric(spines, leaves)) return { spines, leaves, above: new Set(), tunnelled: false };
      // More spines than leaves: it is a leaf that has the most on it.
      if (isFabric(leaves, spines)) return { spines: leaves, leaves: spines, above: new Set(), tunnelled: false };
    }
    return undefined;
  }

  function isFabric(spines: ReadonlySet<string>, leaves: ReadonlySet<string>): boolean {
    if (spines.size < 2 || leaves.size < 2) return false;
    const to = (k: string, others: ReadonlySet<string>) => [...on(k)].filter((p) => others.has(p)).length;
    for (const s of spines) if (to(s, spines) > 0 || !nearlyAll(to(s, leaves), leaves.size)) return false;
    for (const l of leaves) if (to(l, leaves) > 1 || !nearlyAll(to(l, spines), spines.size)) return false;
    const hosts = (k: string) => (facts.get(k)?.edgePorts ?? 0) > 0;
    const above = [...spines].some(hosts);
    const below = [...leaves].some(hosts);
    if (above && !below) return false;
    if (leaves.size <= spines.size && (above || !below)) return false;
    const ways = new Set([...spines].flatMap((s) => [...leaves].filter((l) => on(s).has(l)).map((l) => carried(s, l))));
    if (ways.has('bridged')) return false;
    const read = [...spines].flatMap((s) => facts.get(s) ?? []);
    const onlyAGateway = (f: SwitchFacts) => !f.routed && f.nextHops.length > 0 && ![...f.carries.values()].includes('routed');
    if (read.length > 0 && read.every(onlyAGateway) && [...leaves].some((l) => facts.has(l) && saysItLeaves(facts.get(l)!))) return false;
    if (namedOtherwise(spines, leaves)) return false;
    const holds = new Map<string, string>();
    for (const l of leaves) {
      const d = facts.get(l)?.device;
      for (const ip of d ? [d.address, ...d.addresses.map((a) => a.ip)] : []) if (ip) holds.set(ip, l);
    }
    return ![...spines].some((s) => (facts.get(s)?.nextHops ?? []).some((hop) => holds.has(hop)));
  }
}

/**
 * The tiers of the switches: the top, and each other switch as many cables
 * below it as it is.
 *
 * The top is the switches the network leaves through. One whose own default
 * route goes to a provider says so itself, and so does one cabled to a
 * firewall or a router that also routes or is the spanning-tree root. A
 * cable to a firewall or a router with nothing else says less: a branch
 * router, a voice gateway or a guest firewall is plugged into an access
 * switch as well. Beside a switch that says so itself, a switch the cable
 * alone speaks for is at the top only with switches of its own below it.
 * Where no switch says so itself, the cable is believed, but not for a
 * switch with no smaller switch hanging on it while another switch with a
 * claim of its own is cabled to more switches than it, unless it joins
 * groups of switches that have no cable between them, as a core does.
 * Where nothing says where the network leaves, the top is the switches that
 * are the spanning-tree root or learn routes from a routing protocol; where
 * none says so itself, the switch the others' root ports lead to; where
 * nothing says that either, a switch somebody named a core; and failing
 * that, the switch with the most other switches on it, three at least.
 * A switch whose own default route goes to another switch is below that
 * switch whatever else it does, and a switch at the edge of the cabling is
 * not the top while another candidate sits in the middle of it.
 */
function tiersOf(facts: ReadonlyMap<string, SwitchFacts>, switchAt: ReadonlyMap<string, string>): Tiers {
  // The cabling between switches, each cable from whichever end reports
  // it. A switch only a neighbour names is in it, with nothing known of
  // its own.
  const links = new Map<string, Set<string>>();
  const written = new Map<string, string>();
  const join = (a: string, b: string) => {
    if (!links.has(a)) links.set(a, new Set());
    links.get(a)!.add(b);
  };
  for (const [k, f] of facts) {
    written.set(k, f.device.hostname);
    if (!links.has(k)) links.set(k, new Set());
    for (const p of f.peers) {
      join(k, p);
      join(p, k);
    }
    for (const n of f.device.neighbors) {
      const name = (n.shortName || n.deviceId).trim();
      if (name && !written.has(key(name))) written.set(key(name), name);
    }
  }
  for (const [k, f] of facts) for (const p of links.get(k) ?? []) f.peers.add(p);

  const cabledTo = (k: string): string[] => [...(links.get(k) ?? [])];
  const cabled = (a: string, b: string) => links.get(a)?.has(b) ?? false;
  const count = (k: string) => links.get(k)?.size ?? 0;
  /** The other switches that hold a next hop of a switch's default route. */
  const routesTo = (k: string, f: SwitchFacts) => {
    const owners = new Set<string>(f.routesOver);
    for (const hop of f.nextHops) {
      const owner = switchAt.get(hop);
      if (owner === undefined || owner === k) continue;
      // A switch with nothing on it but this one is a way out that hangs
      // on it, as a router beside a core does, where this one joins the
      // others and routes or is their root. Not one with a claim of its
      // own, named a core or with the way out on it: a core with a single
      // distribution switch under it has nothing else on it either. Nor
      // one nobody read, since what is on it is not known.
      const o = facts.get(owner);
      const hangs = o !== undefined && !leavesBy(o) && !NAMED_CORE.test(o.device.hostname);
      if (hangs && count(owner) <= 1 && count(k) >= 3 && toldBy(f)) continue;
      owners.add(owner);
    }
    return owners;
  };
  const all = (test: (f: SwitchFacts) => boolean) => [...facts].filter(([k, f]) => test(f) && routesTo(k, f).size === 0).map(([k]) => k);
  const underRoot = (k: string) => [...facts].filter(([, f]) => f.rootAt.has(k)).map(([x]) => x);
  const inside = (keys: string[]) => keys.filter((k) => count(k) >= 2);
  const pick = (keys: string[]) => {
    const within = inside(keys);
    return within.length > 0 ? within : keys;
  };
  const named = (f: SwitchFacts) => NAMED_CORE.test(f.device.hostname);
  // Three at least: the middle of a chain of three switches has two on
  // it, and nothing says which end of such a chain is its top.
  const mostOnOne = Math.max(0, ...[...facts.keys()].map(count));
  const hubs = mostOnOne >= 3 ? [...facts.keys()].filter((k) => count(k) === mostOnOne) : [];

  let by: TopBy | undefined;
  let top: string[] = [];
  const leaves = all(leavesBy);
  const itself = leaves.filter((k) => saysItLeaves(facts.get(k)!));
  const byCable = leaves.filter((k) => !itself.includes(k));
  const sure = inside(itself);
  if (sure.length > 0) {
    // Beside them, a switch the cable alone speaks for is at the top with
    // switches of its own below it: two at least, cabled to none of them.
    const ownOf = (k: string) => cabledTo(k).filter((p) => !sure.includes(p) && !sure.some((x) => cabled(x, p)));
    top = [...sure, ...byCable.filter((k) => ownOf(k).length >= 2)];
    by = 'leaves';
  } else if (leaves.length > 0) {
    // No switch that says so itself sits in the middle of the cabling. A
    // cable is then believed for a switch with a smaller one hanging on
    // it. For one with none, the cable is set aside where another switch
    // has a claim of its own (it routes, is the root, is named a core, or
    // has the most switches on it) and is cabled to more switches, or to
    // as many and to this one: a router plugged into an access switch
    // does not put it above the cores.
    // Nor is it set aside for a switch that joins groups of switches with
    // no cable between them, which is what a core does and an access switch
    // does not: on a large site each distribution switch has more switches
    // on it than the core above it. Nor for a switch that sends what leaves
    // to it: that one is below it.
    const rivals = [...all(toldBy), ...all(named), ...hubs].filter((k) => !leaves.includes(k));
    const joinsGroups = (k: string) => {
      const on = cabledTo(k);
      // Its other half shares most of what is on it, and joins nothing for it.
      const rest = new Set(on.filter((p) => on.filter((q) => q !== p && cabled(p, q)).length * 2 <= on.length - 1));
      const members = rest.size;
      let groups = 0;
      while (rest.size > 0) {
        groups += 1;
        const reach = [[...rest][0]!];
        rest.delete(reach[0]!);
        for (let i = 0; i < reach.length; i += 1) {
          for (const q of [...rest]) if (cabled(reach[i]!, q)) { rest.delete(q); reach.push(q); }
        }
      }
      return groups >= 2 && members >= 4;
    };
    const setAside = (k: string) =>
      !joinsGroups(k) && !cabledTo(k).some((p) => count(p) < count(k)) && rivals.some((r) => !routesTo(r, facts.get(r)!).has(k) && (count(r) > count(k) || (count(r) === count(k) && cabled(k, r))));
    const kept = leaves.filter((k) => itself.includes(k) || !setAside(k));
    if (kept.length > 0) {
      top = pick(kept);
      by = 'leaves';
    }
  }
  if (top.length === 0) {
    const tests: [TopBy, (f: SwitchFacts) => boolean][] = [
      ['evidence', toldBy],
      // Where the root says nothing itself, the switches below it do: it
      // is at the end of their root ports and has none of its own.
      ['root', (f) => f.rootAt.size === 0 && underRoot(key(f.device.hostname)).length > 0],
      ['name', named],
    ];
    for (const [how, test] of tests) {
      top = pick(all(test));
      if (top.length > 0) {
        by = how;
        break;
      }
    }
  }
  if (top.length === 0 && hubs.length > 0) {
    top = hubs;
    by = 'count';
  }
  // The other half of the top: a switch beside a top switch, cabled to
  // nothing that switch is not cabled to, that routes or is a root itself.
  // One that only a cable to a firewall or a router speaks for, or whose
  // own default route goes to the top (a core that learns it from the
  // other core), is the other half only where it is cabled to half at
  // least of the switches below that top switch, not counting one taken
  // for a half of the top itself: an access switch that routes to the
  // cores, or has a router plugged into it, is cabled to the cores and to
  // little or nothing of what hangs on them.
  const first = new Set(top);
  const halves: { k: string; beside: string[]; sharing: boolean }[] = [];
  for (const [k, f] of facts) {
    if (first.has(k) || !(toldBy(f) || f.gateways.length > 0)) continue;
    const owners = [...routesTo(k, f)];
    // Its default route goes to a switch that is not the top: it is
    // below that switch.
    if (owners.some((o) => !first.has(o))) continue;
    const mine = cabledTo(k);
    // One cabled to a top switch alone, which has other switches on it,
    // shares nothing with it: it hangs off it as they do.
    const beside = top.filter((x) => mine.includes(x) && mine.every((p) => p === x || cabled(x, p) || first.has(p)) && (mine.length > 1 || count(x) === 1));
    if (beside.length > 0) halves.push({ k, beside, sharing: owners.length > 0 || !toldBy(f) });
  }
  const isTop = new Set(top);
  for (const h of halves) {
    const shares = (x: string) => {
      const below = cabledTo(x).filter((p) => p !== h.k && !first.has(p));
      const both = below.filter((p) => cabled(h.k, p) && !halves.some((o) => o.k === p));
      return both.length > 0 && both.length * 2 >= below.length;
    };
    if (!h.sharing || h.beside.some(shares)) isTop.add(h.k);
  }

  // A fabric's top is its spines, wherever the network leaves it. One
  // known by its cabling alone that reads as two tiers already is left so.
  const fabrics = fabricsIn(facts, links).filter(
    (f) => f.tunnelled || ![...f.spines].every((s) => isTop.has(s)) || [...f.leaves].some((l) => isTop.has(l)),
  );
  for (const f of fabrics) {
    for (const l of f.leaves) isTop.delete(l);
    for (const s of f.spines) if (f.above.size > 0) isTop.delete(s);
    for (const s of f.above.size > 0 ? f.above : f.spines) isTop.add(s);
  }

  // The two halves of an MLAG pair are one tier: the peer link between them
  // is no step down, whichever of them the way up is read from.
  const halfOf = (k: string) => [...facts].filter(([x, f]) => f.pairedWith.has(k) || (x === k)).flatMap(([x, f]) => (x === k ? [...f.pairedWith] : [x])).filter((x) => cabled(k, x));
  const withHalves = (keys: string[], at: number) => {
    for (const k of keys) depth.set(k, at);
    return keys.concat(keys.flatMap(halfOf).filter((k) => {
      if (depth.has(k)) return false;
      depth.set(k, at);
      return true;
    }));
  };
  const depth = new Map<string, number>();
  let rank = withHalves([...isTop], 0);
  while (rank.length > 0) {
    const next: string[] = [];
    for (const k of rank) {
      for (const p of links.get(k) ?? []) {
        if (depth.has(p) || next.includes(p)) continue;
        next.push(p);
      }
    }
    rank = withHalves(next, (depth.get(rank[0]!) ?? 0) + 1);
  }
  return { depth, written, by, fabrics };
}

/** Whether the network leaves through a switch: by its own default route
 *  to a provider, or by a cable to a firewall or a router. */
const leavesBy = (f: SwitchFacts) => f.waysOut.length > 0 || f.gateways.length > 0;

/** Whether a switch is the spanning-tree root or learns routes from a
 *  routing protocol. */
const toldBy = (f: SwitchFacts) => f.mostlyRoot || f.routed;

/** Whether a switch says itself that the network leaves through it: its
 *  own default route goes to a provider, or it is cabled to a firewall or
 *  a router and routes or is the root as well. The cable alone does not
 *  say it. */
const saysItLeaves = (f: SwitchFacts) => f.waysOut.length > 0 || (f.gateways.length > 0 && toldBy(f));

/** Why a switch is the top of the network, in the order the reasons weigh. */
function topReasons(f: SwitchFacts, by: TopBy | undefined): string[] {
  const reasons: string[] = [];
  if (f.waysOut.length > 0) reasons.push(t('roles.reason.wayOut', { addresses: f.waysOut.join(', ') }));
  if (f.gateways.length > 0) reasons.push(t('roles.reason.gateway', { names: f.gateways.join(', ') }));
  if (f.mostlyRoot) reasons.push(`spanning-tree root for ${f.rootOf} of ${f.trees} instances`);
  if (f.routed) reasons.push('learns routes from a routing protocol');
  if (reasons.length === 0 && by === 'root') reasons.push(t('roles.reason.rootOf'));
  if (reasons.length === 0 && by === 'name') reasons.push(t('roles.reason.namedCore'));
  if (reasons.length === 0 && by === 'count') reasons.push(t('roles.reason.mostSwitches', { count: f.peers.size }));
  return reasons;
}

/** A switch nothing places among the others, read by itself. */
function aloneRole(f: SwitchFacts): InferredRole | undefined {
  const reasons: string[] = [];
  if (f.hosts >= 4 || (f.upAccess >= 4 && f.upAccess >= f.upTrunks * 2)) {
    if (f.hosts >= 4) reasons.push(`${f.hosts} hosts plugged straight in`);
    if (f.upAccess >= 4) reasons.push(`${f.upAccess} access ports up`);
    if (f.infra <= 2) reasons.push(`${f.infra} switch or router neighbour${f.infra === 1 ? '' : 's'}`);
    return { role: 'access', reasons };
  }
  if (f.mostlyRoot && f.infra >= 2) {
    reasons.push(`spanning-tree root for ${f.rootOf} of ${f.trees} instances`, `${f.infra} switch or router neighbours`);
    if (f.routed) reasons.push('learns routes from a routing protocol');
    return { role: 'core', reasons };
  }
  if (f.routed && f.infra >= 2) {
    return { role: 'core', reasons: ['learns routes from a routing protocol', `${f.infra} switch or router neighbours`] };
  }
  if (f.infra >= 3) {
    return { role: 'distribution', reasons: [`${f.infra} switch or router neighbours`, `${f.hosts} ${f.hosts === 1 ? 'host' : 'hosts'} plugged straight in`] };
  }
  return undefined;
}

export function inferRoles(devices: readonly CrawledDevice[]): Map<string, InferredRole> {
  const out = new Map<string, InferredRole>();
  const byName = new Map(devices.map((d) => [key(d.hostname), d]));
  const addresses = new Set(devices.flatMap((d) => [d.address, ...d.addresses.map((a) => a.ip)]));
  const switches: CrawledDevice[] = [];
  /** Each address a switch holds, and the switch that holds it. */
  const switchAt = new Map<string, string>();
  for (const d of devices) {
    if (d.class !== 'switch') continue;
    for (const ip of [d.address, ...d.addresses.map((a) => a.ip)]) if (ip && !switchAt.has(ip)) switchAt.set(ip, key(d.hostname));
  }

  for (const d of devices) {
    const text = [d.platform, d.version].filter(Boolean).join(' ');
    if (d.class === 'firewall' || FIREWALL.test(text)) {
      out.set(key(d.hostname), { role: 'firewall', reasons: [d.class === 'firewall' ? 'identified as a firewall' : `platform ${d.platform ?? d.version}`] });
      continue;
    }
    if (LOAD_BALANCER.test(text)) {
      out.set(key(d.hostname), { role: 'load-balancer', reasons: [`platform ${d.platform ?? d.version}`] });
      continue;
    }
    if (d.class === 'wireless-controller' || d.class === 'access-point') {
      out.set(key(d.hostname), { role: 'wireless', reasons: ['identified as wireless'] });
      continue;
    }
    if (d.class === 'router') {
      // Each way out counts: with two providers the first next hop may be
      // a crawled device and the second not.
      const outside = defaultNextHops(d).filter((hop) => !addresses.has(hop));
      out.set(key(d.hostname), {
        role: 'edge',
        reasons: [outside.length ? `a router whose default route leaves the crawled network (${outside.join(', ')})` : 'a router'],
      });
      continue;
    }
    if (d.class !== 'switch') continue;
    switches.push(d);
  }

  // The switches, placed by where they sit: which of them the network
  // leaves through, and how far below those each of the others hangs.
  const facts = new Map(switches.map((d) => [key(d.hostname), factsOf(d, byName, out)]));
  const tiers = tiersOf(facts, switchAt);
  for (const d of switches) {
    const k = key(d.hostname);
    const f = facts.get(k)!;
    const depth = tiers.depth.get(k);
    const below = depth === undefined ? [] : [...f.peers].filter((p) => (tiers.depth.get(p) ?? -1) > depth);
    const over = (of: SwitchFacts) => (depth === undefined ? [] : [...of.peers].filter((p) => (tiers.depth.get(p) ?? depth) < depth));
    // One half of an MLAG pair with no cable up of its own is under what the
    // other half is under.
    const halves = [...facts].filter(([x, o]) => x !== k && (f.pairedWith.has(x) || o.pairedWith.has(k))).map(([, o]) => o);
    const above = over(f).length > 0 ? over(f) : [...new Set(halves.flatMap(over))];
    const named = (keys: string[]) => keys.map((x) => tiers.written.get(x) ?? x).join(', ');
    const aggregation = NAMED_AGGREGATION.test(d.hostname);
    const fabric = tiers.fabrics.find((x) => x.spines.has(k) || x.leaves.has(k));
    if (fabric?.spines.has(k)) {
      const leaves = [...f.peers].filter((p) => fabric.leaves.has(p));
      const reasons = [t('roles.reason.spine', { count: leaves.length, names: named(leaves) })];
      if (fabric.above.size > 0) reasons.push(t('roles.reason.underSuperSpines', { count: fabric.above.size, names: named([...fabric.above]) }));
      out.set(k, { role: fabric.above.size > 0 ? 'distribution' : 'core', reasons });
      continue;
    }
    const joined = tiers.fabrics.filter((x) => x.above.has(k));
    if (joined.length > 0) {
      const spines = [...new Set(joined.flatMap((x) => [...x.spines]))].filter((s) => f.peers.has(s));
      out.set(k, { role: 'core', reasons: [t('roles.reason.superSpine', { count: spines.length, names: named(spines) })] });
      continue;
    }
    if (fabric) {
      const spines = [...f.peers].filter((p) => fabric.spines.has(p));
      const reasons = [t('roles.reason.leaf', { count: spines.length, names: named(spines) })];
      if (f.vtep) reasons.push(t('roles.reason.vtep'));
      out.set(k, { role: 'access', reasons });
      continue;
    }
    if (depth === 0 && below.length > 0) {
      const under = t('roles.reason.below', { count: below.length, names: named(below) });
      // The top of what was found, with nothing showing the network
      // leaving through it and a name that says what is above it was not
      // found: its name is believed.
      out.set(
        k,
        aggregation && !leavesBy(f)
          ? { role: 'distribution', reasons: [under, t('roles.reason.namedAggregationTop')] }
          : { role: 'core', reasons: [...topReasons(f, tiers.by), under] },
      );
      continue;
    }
    if (depth !== undefined && depth > 0) {
      const edge = Math.max(f.edgePorts, f.upAccess);
      // One more switch chained off a switch full of hosts does not make
      // it an aggregation switch.
      const chained = below.length === 1 && edge >= 4;
      if (below.length > 0 && !chained) {
        out.set(k, { role: 'distribution', reasons: [t('roles.reason.between', { above: named(above), count: below.length, names: named(below) })] });
        continue;
      }
      // Nothing found below it and next to nothing plugged into it says
      // little either way, and there its name is believed.
      if (below.length === 0 && edge < 4 && aggregation) {
        out.set(k, { role: 'distribution', reasons: [t('roles.reason.namedAggregation', { above: named(above) })] });
        continue;
      }
      const reasons: string[] = [];
      if (f.hosts >= 4) reasons.push(`${f.hosts} hosts plugged straight in`);
      if (f.upAccess >= 4) reasons.push(`${f.upAccess} access ports up`);
      reasons.push(
        chained
          ? t('roles.reason.chained', { above: named(above), names: named(below) })
          : t('roles.reason.nothingBelow', { above: named(above) }),
      );
      out.set(k, { role: 'access', reasons });
      continue;
    }
    // Nothing places it: a switch on its own, or one the network leaves
    // through with no switch below it. It is read by itself.
    const alone = aloneRole(f);
    if (alone) out.set(k, alone);
  }

  // Second pass: a switch between an inferred core and inferred access
  // switches, with nothing else said about it, is distribution; a switch hung
  // off one other switch with nothing else is access.
  for (const d of devices) {
    if (d.class !== 'switch' || out.has(key(d.hostname))) continue;
    const cabled = cabledNeighbours(d);
    const roles = cabled.map((n) => out.get(key(n.shortName || n.deviceId))?.role);
    if (roles.includes('core') && roles.includes('access')) {
      out.set(key(d.hostname), { role: 'distribution', reasons: ['links a core switch to access switches'] });
    } else if (roles.includes('core') && cabled.length <= 2 && NAMED_AGGREGATION.test(d.hostname)) {
      // Beside a core, with nothing found on it: its name is believed, as
      // it is of a switch one cable further down.
      const core = cabled.filter((n) => out.get(key(n.shortName || n.deviceId))?.role === 'core').map((n) => n.shortName || n.deviceId);
      out.set(key(d.hostname), { role: 'distribution', reasons: [t('roles.reason.namedAggregation', { above: [...new Set(core)].join(', ') })] });
    } else if (roles.filter((r) => r === 'core' || r === 'distribution').length >= 1 && cabled.length <= 2) {
      out.set(key(d.hostname), { role: 'access', reasons: ['hangs off a core or distribution switch with nothing below it'] });
    }
  }
  return out;
}
