/**
 * The cables between the devices a run found, and the rings of them that
 * bridge.
 *
 * A ring of cables is a loop only where frames can go round it: every port
 * on it bridges, and spanning tree, which was read on every device of it,
 * forwards on every one of those ports in one and the same VLAN. So a port
 * counts for what its own device's spanning tree lists, and nothing is
 * concluded from a port it does not list and that nothing says bridges: a
 * routed port, a management port, a firewall's ports and a pair's heartbeat
 * are in no spanning tree and in no bridging loop. A device that says it
 * runs no spanning tree blocks nothing: each of its trunk and access ports
 * forwards in the VLANs it carries. Where a ring's ports could bridge and
 * spanning tree was not read on one of its devices, whether something blocks
 * it is not known, and that is what is said of it. So is a trunk or an
 * access port the device's tree leaves out.
 *
 * Which cables there are, and what joins what:
 *
 * - One cable is reported from both its ends, and the ends do not always
 *   agree on the names: an end is named by its own device where that device
 *   reported the cable, and the other end's word for it is used only to
 *   find the two reports of one cable.
 * - The cables of a bundle are one link, whichever end says they are
 *   bundled. A bundle that goes to two devices goes to a pair that answers
 *   as one (vPC, MLAG, VSX), and the pair is one bridge.
 * - A port several devices are heard on leads to something that joins them:
 *   one segment, not a cable to each.
 */
import type { CrawledDevice, DeviceClassName, Neighbor } from './ipc';
import { cabledNeighbours, isManagementPort } from './neighbourKinds';
import { portKey, shortInterface } from './shortInterface';

/** A device's name as it is compared by. */
export const deviceKey = (name: string): string => name.trim().toLowerCase();

/** A port as every table of one device can be compared by. */
export { portKey };

/** One end of a cable. */
export interface CableEnd {
  /** The device, by {@link deviceKey}. */
  device: string;
  /** Its port by {@link portKey}, or the bundle the port is in; empty where nothing named it. */
  port: string;
  /** The same as a diagram writes it. */
  shown: string;
  /** Whether `port` is a bundle. */
  bundled: boolean;
}

export interface Cable {
  a: CableEnd;
  b: CableEnd;
  /** Two addresses of one point-to-point subnet, which no protocol heard: a routed link. */
  routed: boolean;
}

/** What one end says of a cable. */
interface Report {
  local: string;
  localShown: string;
  remote: string;
  remoteShown: string;
  routed: boolean;
}

const nameOf = (n: Neighbor) => deviceKey(n.shortName || n.deviceId);

const bundlesRead = new WeakMap<object, ReadonlyMap<string, { name: string }>>();

/** The bundle each member port is in, by {@link portKey}: read once for a
 *  list of bundles, since a large switch asks for it by every port of every
 *  VLAN's tree. */
function bundlesOf(d: CrawledDevice | undefined): ReadonlyMap<string, { name: string }> | undefined {
  if (!d?.portChannels) return undefined;
  let by = bundlesRead.get(d.portChannels) as Map<string, { name: string }> | undefined;
  if (!by) {
    by = new Map();
    for (const c of d.portChannels) for (const m of c.members) if (!by.has(portKey(m))) by.set(portKey(m), c);
    bundlesRead.set(d.portChannels, by);
  }
  return by;
}

/** The bundle a port belongs to on a device, or the port itself. */
export function bundleOf(d: CrawledDevice, port: string): string {
  const bundle = port ? bundlesOf(d)?.get(port) : undefined;
  return bundle ? portKey(bundle.name) : port;
}

function endOf(device: string, d: CrawledDevice | undefined, port: string, shown: string): CableEnd {
  const bundle = port ? bundlesOf(d)?.get(port) : undefined;
  return bundle
    ? { device, port: portKey(bundle.name), shown: shortInterface(bundle.name), bundled: true }
    : { device, port, shown, bundled: false };
}

/** Every cable the devices report, once each, whichever end reports it. */
export function cablesBetween(devices: readonly CrawledDevice[]): Cable[] {
  const byName = new Map(devices.map((d) => [deviceKey(d.hostname), d]));
  const reports = new Map<string, Map<string, Report[]>>();
  for (const d of devices) {
    const self = deviceKey(d.hostname);
    for (const n of cabledNeighbours(d)) {
      const other = nameOf(n);
      if (!other || other === self) continue;
      const pair = [self, other].sort().join('|');
      if (!reports.has(pair)) reports.set(pair, new Map());
      const sides = reports.get(pair)!;
      const mine = sides.get(self) ?? [];
      sides.set(self, mine);
      const said: Report = {
        local: portKey(n.localInterface),
        localShown: shortInterface(n.localInterface ?? ''),
        remote: portKey(n.remoteInterface),
        remoteShown: shortInterface(n.remoteInterface ?? ''),
        routed: n.discoveredBy === 'subnet',
      };
      // The same device heard twice on one port is on one cable.
      if (said.local && mine.some((r) => r.local === said.local)) continue;
      mine.push(said);
    }
  }
  const out: Cable[] = [];
  for (const [pair, sides] of reports) {
    const [a, b] = pair.split('|') as [string, string];
    const fromA = sides.get(a) ?? [];
    const left = [...(sides.get(b) ?? [])];
    const answers = new Map<Report, Report>();
    const matching = (test: (x: Report, y: Report) => boolean) => {
      for (const x of fromA) {
        if (answers.has(x)) continue;
        const at = left.findIndex((y) => test(x, y));
        if (at >= 0) answers.set(x, left.splice(at, 1)[0]!);
      }
    };
    const near = (x: Report, y: Report) => x.local !== '' && x.local === y.remote;
    const far = (x: Report, y: Report) => y.local !== '' && x.remote === y.local;
    matching((x, y) => near(x, y) && far(x, y));
    matching((x, y) => near(x, y) || far(x, y));
    // One report left on each side: the same cable, its far port named
    // otherwise by each end.
    if (left.length === 1 && fromA.filter((x) => !answers.has(x)).length === 1) matching(() => true);
    const end = (device: string, own: [string, string] | undefined, told: [string, string] | undefined) => {
      const [port, shown] = own?.[0] ? own : told?.[0] ? told : ['', ''];
      return endOf(device, byName.get(device), port, shown);
    };
    const add = (x: Report | undefined, y: Report | undefined) =>
      out.push({
        a: end(a, x && [x.local, x.localShown], y && [y.remote, y.remoteShown]),
        b: end(b, y && [y.local, y.localShown], x && [x.remote, x.remoteShown]),
        routed: (x?.routed ?? true) && (y?.routed ?? true),
      });
    for (const x of fromA) add(x, answers.get(x));
    for (const y of left) add(undefined, y);
  }
  return out;
}

/** What a device's spanning tree does on one port, by its VLANs or trees. */
interface OnPort {
  blocked: boolean;
  /** The trees it forwards in: a VLAN's number, or null for a tree that is no one VLAN's. */
  forwards: (number | null)[];
  /** Each tree by name, its VLAN's number or its own name, that it is
   *  blocked in and that it forwards in: a port that is blocked in some
   *  VLANs carries the others. */
  blockedIn: string[];
  forwardsIn: string[];
}

/** Every port a device's spanning tree lists, a bundle under the bundle's name. */
export function treePorts(d: CrawledDevice): Map<string, OnPort> {
  const out = new Map<string, OnPort>();
  for (const i of d.spanningTree ?? []) {
    for (const p of i.ports) {
      const at = bundleOf(d, portKey(p.port));
      const had = out.get(at) ?? { blocked: false, forwards: [], blockedIn: [], forwardsIn: [] };
      const tree = i.vlan ? String(i.vlan) : i.instance;
      if (['BLK', 'DIS', 'BKN'].includes(p.state) || ['Altn', 'Back'].includes(p.role)) {
        had.blocked = true;
        had.blockedIn.push(tree);
      } else if (p.state === 'FWD') {
        had.forwards.push(i.vlan || null);
        had.forwardsIn.push(tree);
      }
      out.set(at, had);
    }
  }
  return out;
}

/** Whether a port of a device routes or manages it, and so bridges nothing. */
function bridgesNothing(d: CrawledDevice, port: string): boolean {
  if (isManagementPort(port, d.class === 'switch')) return true;
  const on = (name: string | null | undefined) => {
    const at = portKey(name);
    return at !== '' && (at === port || bundleOf(d, at) === port);
  };
  // Junos writes a port's address on its unit (`et-0/0/1.0`), and a routed
  // sub-interface makes a routed port of the one under it. A VLAN's own
  // interface (`irb.10`) is on no port.
  const under = (name: string | null) => name?.replace(/\.\d+$/, '');
  return (
    (d.portVlans ?? []).some((p) => p.mode === 'routed' && on(p.port)) ||
    (d.ports ?? []).some((p) => p.vlan === 'routed' && on(p.port)) ||
    (d.addresses ?? []).some((x) => on(x.interface) || on(under(x.interface)))
  );
}

/** The VLANs a trunk or an access port of a device carries: null where the
 *  device does not say which, undefined where it does not say the port is
 *  one, and none where it carries no VLAN the device has. */
function carriedOn(d: CrawledDevice, port: string): number[] | null | undefined {
  const p = (d.portVlans ?? []).find((x) => x.mode !== 'routed' && [portKey(x.port), bundleOf(d, portKey(x.port))].includes(port));
  if (!p) return undefined;
  if (p.mode === 'access') return p.vlan ? [p.vlan] : null;
  if (!p.trunkVlans.length) return null;
  const has = new Set((d.vlans ?? []).map((v) => v.id));
  return has.size > 0 ? p.trunkVlans.filter((v) => has.has(v)) : p.trunkVlans;
}

/** What is known of one end of a cable as a port of a bridge. */
type EndState =
  /** Its device's spanning tree lists it. */
  | { is: 'listed'; on: OnPort }
  /** Its device runs no spanning tree, and it carries these VLANs, or ones nothing names. */
  | { is: 'free'; vlans: number[] | null }
  /** Its device's spanning tree leaves it out, though it carries VLANs. */
  | { is: 'outside' }
  /** Spanning tree was not read on its device, or it runs none and does not
   *  say what the port is. */
  | { is: 'unread' }
  /** Spanning tree was read there, and nothing says which port this is. */
  | { is: 'unnamed' }
  /** It bridges nothing. */
  | { is: 'out' };

/** Whether a device's trees list a bundle the device names no members of. */
function unknownBundle(d: CrawledDevice, ports: ReadonlyMap<string, OnPort>): boolean {
  const known = new Set((d.portChannels ?? []).map((c) => portKey(c.name)));
  return [...ports.keys()].some((p) => /^(?:po|port-channel|lag|trk|ae|agg|bond|bagg|bridge-aggregation|eth-trunk|bundle-ether|be|lg) ?-?\d/.test(p) && !known.has(p));
}

/** The cables of one link or segment, between the bridges it joins. */
interface Segment {
  cables: Cable[];
}

export interface Ring {
  /** The devices on it, by {@link deviceKey}. */
  devices: string[];
  /** Its cables, each bundle once. */
  cables: Cable[];
}

export interface Loop extends Ring {
  /** The VLANs every port on it forwards in; empty where its trees are no one VLAN's. */
  vlans: number[];
  /** The devices on it that run no spanning tree. */
  off: string[];
}

export interface OutsideRing extends Ring {
  /** The ports on it their own device's spanning tree leaves out. */
  ports: CableEnd[];
}

export interface UnreadRing extends Ring {
  /** The devices on it spanning tree was not read on. */
  unread: string[];
}

/** Sets joined two at a time. */
class Joined {
  private parent = new Map<string, string>();
  find(x: string): string {
    let root = x;
    for (let up = this.parent.get(root); up !== undefined; up = this.parent.get(root)) root = up;
    // Straight to the root from here on, however long the way was.
    for (let at = x; at !== root; ) {
      const up = this.parent.get(at)!;
      this.parent.set(at, root);
      at = up;
    }
    return root;
  }
  join(x: string, y: string): void {
    const [a, b] = [this.find(x), this.find(y)];
    if (a !== b) this.parent.set(a, b);
  }
}

/** The one link or segment each cable is part of: cables that share a
 *  bundle, or a port, are one. */
function segmentsOf(cables: readonly Cable[]): Segment[] {
  const joined = new Joined();
  cables.forEach((c, i) => {
    for (const e of [c.a, c.b]) if (e.port) joined.join(`c${i}`, `e${e.device}|${e.port}`);
  });
  const by = new Map<string, Segment>();
  cables.forEach((c, i) => {
    const root = joined.find(`c${i}`);
    if (!by.has(root)) by.set(root, { cables: [] });
    by.get(root)!.cables.push(c);
  });
  return [...by.values()];
}

/** Each link once: the cables, with a bundle's members as one of them. */
export function linksOf(cables: readonly Cable[]): Cable[] {
  const out: Cable[] = [];
  for (const s of segmentsOf(cables)) {
    const seen = new Set<string>();
    for (const c of s.cables) {
      const at = c.a.bundled || c.b.bundled ? `${c.a.device}|${c.b.device}` : `${c.a.device}|${c.a.port}|${c.b.device}|${c.b.port}`;
      if (seen.has(at)) continue;
      seen.add(at);
      out.push(c);
    }
  }
  return out;
}

export interface Rings {
  loops: Loop[];
  unread: UnreadRing[];
  outside: OutsideRing[];
}

/** What a run's devices say of its cables, their trees and their rings. */
export interface Cabling extends Rings {
  cables: Cable[];
  trees: ReadonlyMap<string, ReadonlyMap<string, OnPort>>;
}

const cablingRead = new WeakMap<readonly CrawledDevice[], Cabling>();

/** {@link Cabling} of a run, worked out once for it: the findings are asked
 *  for again at every change of the diagram, and none of this moves with
 *  it. A run's list of devices is replaced and never changed in place. */
export function cablingOf(devices: readonly CrawledDevice[]): Cabling {
  const had = cablingRead.get(devices);
  if (had) return had;
  const heardAs = new Map<string, DeviceClassName>();
  for (const d of devices) {
    for (const n of d.neighbors ?? []) {
      const k = deviceKey(n.shortName || n.deviceId);
      if (n.class !== 'unknown' && !heardAs.has(k)) heardAs.set(k, n.class);
    }
  }
  const cables = cablesBetween(devices);
  const trees = new Map(devices.map((d) => [deviceKey(d.hostname), treePorts(d)]));
  const out = { cables, trees, ...ringsOf(devices, cables, trees, (k) => heardAs.get(k)) };
  cablingRead.set(devices, out);
  return out;
}

/**
 * The bridging loops, and the rings nothing can be said of because spanning
 * tree was not read on a device of them.
 *
 * `classOf`: what a device nobody logged in to is, as its neighbours tell it.
 */
function ringsOf(
  devices: readonly CrawledDevice[],
  cables: readonly Cable[],
  trees: ReadonlyMap<string, ReadonlyMap<string, OnPort>>,
  classOf: (device: string) => DeviceClassName | undefined,
): Rings {
  const byName = new Map(devices.map((d) => [deviceKey(d.hostname), d]));
  const perVlan = new Set(devices.filter((d) => (d.spanningTree ?? []).some((i) => !!i.vlan)).map((d) => deviceKey(d.hostname)));

  const stateOf = (e: CableEnd): EndState => {
    const d = byName.get(e.device);
    const ports = trees.get(e.device);
    const on = e.port ? ports?.get(e.port) : undefined;
    if (on) return { is: 'listed', on };
    const klass = d && d.class !== 'unknown' ? d.class : classOf(e.device);
    if (klass !== 'switch') return { is: 'out' };
    if (d && e.port && bridgesNothing(d, e.port)) return { is: 'out' };
    const carried = d && e.port ? carriedOn(d, e.port) : undefined;
    if (carried?.length === 0) return { is: 'out' };
    if (!ports || ports.size === 0) return d?.spanningTreeOff && carried !== undefined ? { is: 'free', vlans: carried } : { is: 'unread' };
    if (!e.port) return { is: 'unnamed' };
    // A tree that lists a bundle nothing names the members of may have this
    // port in it.
    return carried !== undefined && !unknownBundle(d!, ports) ? { is: 'outside' } : { is: 'out' };
  };

  // A bundle that goes to two devices goes to a pair, one bridge between
  // them, and so do two boxes that say they are one.
  const bridges = new Joined();
  for (const d of devices) {
    if (d.ha?.kind !== 'mlag') continue;
    for (const p of d.ha.peers) bridges.join(deviceKey(d.hostname), deviceKey(p));
  }
  const segments = segmentsOf(cables.filter((c) => !c.routed));
  for (const s of segments) {
    const goesTo = new Map<string, string>();
    for (const c of s.cables) {
      for (const [near, far] of [[c.a, c.b], [c.b, c.a]] as const) {
        if (!near.bundled) continue;
        const at = `${near.device}|${near.port}`;
        const first = goesTo.get(at);
        if (first === undefined) goesTo.set(at, far.device);
        else bridges.join(first, far.device);
      }
    }
  }

  // Each segment as edges between bridges: one edge for a link, and for a
  // segment that joins three or more, an edge from each to a point that is
  // the segment itself.
  interface Edge {
    id: number;
    from: string;
    to: string;
    ends: CableEnd[];
    cables: Cable[];
    states: EndState[];
  }
  const edges: Edge[] = [];
  segments.forEach((s, i) => {
    const ends = new Map<string, CableEnd[]>();
    const seen = new Set<string>();
    for (const e of s.cables.flatMap((c) => [c.a, c.b])) {
      const bridge = bridges.find(e.device);
      const list = ends.get(bridge) ?? [];
      ends.set(bridge, list);
      const at = `${e.device}|${e.port}`;
      if (seen.has(at)) continue;
      seen.add(at);
      list.push(e);
    }
    const names = [...ends.keys()];
    const edge = (from: string, to: string, on: CableEnd[]) => edges.push({ id: edges.length, from, to, ends: on, cables: s.cables, states: on.map(stateOf) });
    if (names.length === 2) edge(names[0]!, names[1]!, [...ends.get(names[0]!)!, ...ends.get(names[1]!)!]);
    else if (names.length > 2) for (const n of names) edge(n, `segment ${i}`, ends.get(n)!);
  });

  const ringFrom = (on: Edge[]): Ring => ({
    devices: [...new Set(on.flatMap((e) => e.ends.map((x) => x.device)))],
    cables: linksOf([...new Set(on.flatMap((e) => e.cables))]),
  });

  // The loops: an edge is in a VLAN's own graph where every end of it
  // forwards in that VLAN. A device that runs one tree for all its VLANs
  // forwards in each of them where nothing on the port is blocked, and one
  // that runs none in each the port carries.
  const forwardsIn = (vlan: number | null) => (e: Edge) =>
    e.states.every((s, i) => {
      if (s.is === 'free') return s.vlans === null || (vlan !== null && s.vlans.includes(vlan));
      if (s.is !== 'listed') return false;
      if (perVlan.has(e.ends[i]!.device)) return vlan !== null && s.on.forwards.includes(vlan);
      return !s.on.blocked && s.on.forwards.length > 0;
    });
  const open = cyclesOf(edges.filter((e) => e.states.every((s) => s.is === 'free' || (s.is === 'listed' && s.on.forwards.length > 0)))).flat();
  const vlans = new Set<number | null>([null]);
  for (const e of open) for (const s of e.states) for (const v of s.is === 'listed' ? s.on.forwards : s.is === 'free' ? s.vlans ?? [] : []) vlans.add(v);
  const loops = new Map<string, { on: Edge[]; vlans: number[] }>();
  for (const v of [...vlans].sort((x, y) => (x ?? 0) - (y ?? 0))) {
    for (const on of cyclesOf(open.filter(forwardsIn(v)))) {
      const at = on.map((e) => e.id).sort((x, y) => x - y).join(',');
      const had = loops.get(at) ?? { on, vlans: [] };
      if (v !== null && on.some((e) => e.states.some((s, i) => perVlan.has(e.ends[i]!.device) || (s.is === 'free' && s.vlans !== null)))) had.vlans.push(v);
      loops.set(at, had);
    }
  }

  const maybe = edges.filter((e) => e.states.every((s) => s.is !== 'out' && !(s.is === 'listed' && (s.on.blocked || s.on.forwards.length === 0))));
  const unread = cyclesOf(maybe)
    .map((on) => {
      const not = new Set(on.flatMap((e) => e.ends.filter((_, i) => e.states[i]!.is === 'unread').map((x) => x.device)));
      return { ...ringFrom(on), unread: [...not] };
    })
    .filter((r) => r.unread.length > 0);

  const endsThat = (on: Edge[], is: EndState['is']) => on.flatMap((e) => e.ends.filter((_, i) => e.states[i]!.is === is));
  const passes = (s: EndState) => s.is === 'free' || s.is === 'outside' || (s.is === 'listed' && !s.on.blocked && s.on.forwards.length > 0);
  const outside = cyclesOf(edges.filter((e) => e.states.every(passes)))
    .map((on) => ({ ...ringFrom(on), ports: endsThat(on, 'outside') }))
    .filter((r) => r.ports.length > 0);

  return {
    loops: [...loops.values()].map((l) => ({ ...ringFrom(l.on), vlans: l.vlans, off: [...new Set(endsThat(l.on, 'free').map((x) => x.device))] })),
    unread,
    outside,
  };
}

/**
 * The groups of edges that lie on a cycle: every edge that is not a bridge,
 * grouped by the component those edges form. Two edges between the same two
 * ends are a cycle too: two cables not bundled.
 */
function cyclesOf<E extends { from: string; to: string }>(edges: readonly E[]): E[][] {
  const adjacent = new Map<string, { to: string; id: number }[]>();
  const at = (n: string) => {
    if (!adjacent.has(n)) adjacent.set(n, []);
    return adjacent.get(n)!;
  };
  edges.forEach((e, id) => {
    at(e.from).push({ to: e.to, id });
    at(e.to).push({ to: e.from, id });
  });
  // Depth first with a stack of its own: a chain of thousands of switches
  // is deeper than calls may nest.
  const found = new Map<string, number>();
  const low = new Map<string, number>();
  const cuts = new Set<number>();
  for (const root of adjacent.keys()) {
    if (found.has(root)) continue;
    const stack = [{ node: root, via: -1, next: 0 }];
    found.set(root, found.size);
    low.set(root, found.get(root)!);
    while (stack.length > 0) {
      const top = stack[stack.length - 1]!;
      const step = adjacent.get(top.node)![top.next];
      if (step === undefined) {
        stack.pop();
        const under = stack[stack.length - 1];
        if (!under) continue;
        low.set(under.node, Math.min(low.get(under.node)!, low.get(top.node)!));
        if (low.get(top.node)! > found.get(under.node)!) cuts.add(top.via);
        continue;
      }
      top.next += 1;
      if (step.id === top.via) continue;
      if (found.has(step.to)) {
        low.set(top.node, Math.min(low.get(top.node)!, found.get(step.to)!));
      } else {
        found.set(step.to, found.size);
        low.set(step.to, found.get(step.to)!);
        stack.push({ node: step.to, via: step.id, next: 0 });
      }
    }
  }
  const joined = new Joined();
  edges.forEach((e, id) => {
    if (!cuts.has(id)) joined.join(e.from, e.to);
  });
  const groups = new Map<string, E[]>();
  edges.forEach((e, id) => {
    if (cuts.has(id)) return;
    const root = joined.find(e.from);
    groups.set(root, [...(groups.get(root) ?? []), e]);
  });
  return [...groups.values()];
}
