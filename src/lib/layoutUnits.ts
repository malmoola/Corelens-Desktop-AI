/**
 * What a network's devices are to each other, before anything is placed:
 * which tier each stands in, which stand together as one thing (a redundant
 * pair, a set of spines), which is fed by which, and where a ring is a ring.
 *
 * Arrange by layer and Hub and spoke both draw from this, and the checker
 * of a layout's rules reads it to know a pair from two strangers.
 *
 * 1. **Tier**, by what a device is and what it is plugged into: `tiersFor`.
 *    One thing the cabling settles and the kind cannot: a firewall that
 *    stands between the way out and a router with no way out of its own is
 *    in front of that router, and ranks above it.
 * 2. **Dependents.** A device that its kind ranks at or above everything
 *    it plugs into (a wireless controller on an access switch, a load
 *    balancer on the switch of a DMZ) hangs half a tier below what it
 *    plugs into, where that is itself fed from above. Never a router, a
 *    firewall or a way out, and never against a direction a device proved.
 *    A wireless controller cabled to a switch of its own tier is below it.
 * 3. **Ranks inside a tier**, for devices of one tier linked to each other:
 *    spines stand over their leaves, whichever of them is fed from above;
 *    else by hops from the ones fed from above (a daisy chain goes down);
 *    else from the middle of a hub and its spokes; else, where they are a
 *    ring, they are kept as a ring; else by hops from their middle. Two
 *    linked devices that share their neighbours stand level.
 * 4. **Units.** Devices declared a pair, then linked twins that share their
 *    neighbours, then unlinked peers plugged into the same things, are one
 *    unit each and drawn side by side. Everything else is a unit of one.
 * 5. **Ranks.** A unit is below every unit it links to that stands higher;
 *    its rank is the longest such way up, so every link between ranks
 *    points down. Its parent is the unit one rank up it has most links to.
 *    A unit with nothing above it starts as far down as its tier is from
 *    the top of what it is linked into, so spines stand level with a core
 *    and not beside the way out. One with nothing above it and nothing
 *    hanging off it alone (a firewall on a stick, a second provider)
 *    stands beside the unit it shares its neighbour with.
 *
 * 6. **What decides nothing.** A cable into a switch's management port is
 *    the out-of-band network: it is drawn and kept clear like any other,
 *    but no device is fed, hung or ranked by it. A device linked to nothing
 *    stands in the row of the lowest of what is linked of its tier or
 *    above, never in the first row beside the way out.
 *
 * Everything here is settled by counts and names, never by where a device
 * stands or by the order the page lists it in.
 */
import { tiersFor } from './hierarchyLayout';
import type { DeviceType } from '../types/domain';

const collator = new Intl.Collator('en', { numeric: true, sensitivity: 'base' });
/** Names in the order a person lists them: ACC-2 before ACC-10. */
export const natural = (a: string, b: string): number => collator.compare(a, b) || (a < b ? -1 : a > b ? 1 : 0);

export interface UnitDevice {
  id: string;
  /** What the device is called on the page: the order within everything. */
  name: string;
  deviceType: DeviceType;
  /** Devices declared one pair or cluster carry the same key. */
  pair?: string;
}

export interface UnitLink {
  source: string;
  target: string;
  /** Set only where a device proved it: `forward` means the target is the
   *  way out and stands above the source. */
  direction?: 'none' | 'forward' | 'reverse' | 'both';
  /** How the page draws it, where that is known: in runs with corners when
   *  nothing is said, which is how a link is drawn unless asked otherwise. */
  drawn?: 'straight' | 'curved' | 'cornered';
  /** A cable into a switch's management port. It is drawn and measured like
   *  any other, but says nothing of tiers: what a switch's out-of-band port
   *  is plugged into is not above it. */
  outOfBand?: boolean;
}

/** The links that say which device stands above which: every one but a
 *  cable into a management port. */
export const inBand = <L extends UnitLink>(links: readonly L[]): L[] => links.filter((l) => !l.outOfBand);

export interface Unit {
  /** The first member's id: a name for the unit that outlives the run. */
  id: string;
  /** In natural order of their names: the order they are drawn in. */
  members: string[];
  /** Tier and rank within the tier, as one number. */
  key: number;
  rank: number;
  parent: Unit | null;
  children: Unit[];
  /** Units that stand beside this one, over what they share with it. */
  beside: Unit[];
  /** The unit this one stands beside, when it is such a unit. One that
   *  has a parent of its own is the foot of a chain, which a layout may
   *  draw over it there, or as the tree it is. */
  besideOf: Unit | null;
}

export interface Structure {
  ids: string[];
  /** Each device's neighbours within the structure, once each, sorted. */
  adj: Map<string, string[]>;
  /** How many cables run between two devices. */
  cables: (a: string, b: string) => number;
  tier: Map<string, number>;
  units: Unit[];
  unitOf: Map<string, Unit>;
  /** Units with nothing above them, highest role first, then by name. */
  roots: Unit[];
  /** Rings, each as its devices in the order round it, from the one whose
   *  name comes first. */
  rings: string[][];
  ringOf: Map<string, number>;
  /** The highest tier present. */
  minTier: number;
  name: (id: string) => string;
  unitName: (u: Unit) => string;
}

/** Never hung under what they plug into: they are the way out. */
const WAY_OUT = new Set<string>(['internet', 'cloud', 'private-cloud', 'site', 'mpls-cloud', 'vpn', 'router', 'firewall', 'waf']);
/** The most steps the search for a ring takes before it says there is none. */
const RING_SEARCH = 200_000;
/** How far up from a cable the branches it joins are looked for. */
const CLIMB_MOST = 64;
/** Past this many, the middle of a group is found by two walks and not by
 *  walking from every member. */
const EXACT_MIDDLE = 600;

/** Kinds that are the way out itself, and the two kinds that stand at it. */
export const CLOUDS: ReadonlySet<string> = new Set<string>(['internet', 'cloud', 'private-cloud', 'site', 'mpls-cloud']);
const FIREWALLS = new Set<string>(['firewall', 'waf']);
const ROUTERS = new Set<string>(['router', 'vpn']);
/** What stands between the network and the way out. */
export const EDGE: ReadonlySet<string> = new Set<string>([...FIREWALLS, ...ROUTERS]);
const SWITCHES = new Set<string>(['core-switch', 'distribution-switch', 'access-switch', 'l2-switch', 'l3-switch', 'generic']);
/** Two linked switches are a pair, whatever part each was given, with so
 *  many neighbours in common, and this much of all that each has. */
const PAIR_SHARES = 4;
const PAIR_PART = 0.75;

/**
 * The tier of every device of a scope, by `tiersFor`, and then by the one
 * thing the cabling says of the edge that a device's kind cannot: a
 * firewall linked to the way out, in front of a router that has no link to
 * a way out of its own, ranks above that router. A direction a device
 * proved on the link between the two stands. Before that, two linked
 * switches that share nearly all of their neighbours are given one tier.
 */
export function scopeTiers(devices: readonly UnitDevice[], all: readonly UnitLink[]): Map<string, number> {
  const links = inBand(all);
  const tier = tiersFor(
    devices.map((d) => ({ id: d.id, deviceType: d.deviceType })),
    links.map((l) => ({ source: l.source, target: l.target, direction: l.direction })),
  );
  const kind = new Map(devices.map((d) => [d.id, d.deviceType as string]));
  const next = new Map<string, Set<string>>();
  const said = new Set<string>();
  for (const l of links) {
    if (l.source === l.target || !kind.has(l.source) || !kind.has(l.target)) continue;
    if (!next.has(l.source)) next.set(l.source, new Set());
    if (!next.has(l.target)) next.set(l.target, new Set());
    next.get(l.source)!.add(l.target);
    next.get(l.target)!.add(l.source);
    if (l.direction === 'forward' || l.direction === 'reverse') said.add(l.source < l.target ? `${l.source}\u0001${l.target}` : `${l.target}\u0001${l.source}`);
  }
  // Two linked switches with nearly every neighbour in common are a pair,
  // and stand level, at the height of the higher, whatever part each was
  // given: a discovery that begins at another site may read one of a
  // distant pair of cores as a distribution switch and the other as an
  // access switch.
  for (const d of devices) {
    if (!SWITCHES.has(d.deviceType)) continue;
    const mine = next.get(d.id);
    if (!mine) continue;
    for (const o of mine) {
      if (d.id >= o || !SWITCHES.has(kind.get(o)!) || tier.get(d.id) === tier.get(o)) continue;
      const theirs = next.get(o)!;
      let shared = 0;
      for (const x of mine) if (theirs.has(x)) shared += 1;
      if (shared < PAIR_SHARES || shared < PAIR_PART * (mine.size - 1) || shared < PAIR_PART * (theirs.size - 1)) continue;
      const to = Math.min(tier.get(d.id)!, tier.get(o)!);
      tier.set(d.id, to);
      tier.set(o, to);
    }
  }
  const atWayOut = (id: string) => [...(next.get(id) ?? [])].some((o) => CLOUDS.has(kind.get(o)!));
  for (const d of devices) {
    if (!FIREWALLS.has(d.deviceType) || !atWayOut(d.id)) continue;
    let above = Infinity;
    for (const o of next.get(d.id) ?? []) {
      if (!ROUTERS.has(kind.get(o)!) || atWayOut(o)) continue;
      if (said.has(d.id < o ? `${d.id}\u0001${o}` : `${o}\u0001${d.id}`)) continue;
      if (tier.get(o)! < tier.get(d.id)!) above = Math.min(above, tier.get(o)!);
    }
    if (Number.isFinite(above)) tier.set(d.id, above - 0.5);
  }
  return tier;
}

/** The devices a link proved upstream of another, as `up\u0001down`. */
function proven(links: readonly UnitLink[]): { above: Set<string>; upstream: Set<string> } {
  const above = new Set<string>();
  const upstream = new Set<string>();
  for (const l of links) {
    const up = l.direction === 'forward' ? l.target : l.direction === 'reverse' ? l.source : null;
    if (up === null) continue;
    const down = up === l.target ? l.source : l.target;
    above.add(`${up}\u0001${down}`);
    upstream.add(up);
  }
  return { above, upstream };
}

/** Hops from several starts at once, over `next`. */
function hopsFrom(starts: readonly string[], next: (id: string) => readonly string[]): Map<string, number> {
  const d = new Map<string, number>(starts.map((s) => [s, 0]));
  const queue = [...starts];
  for (let i = 0; i < queue.length; i += 1) {
    const at = queue[i]!;
    const h = d.get(at)! + 1;
    for (const o of next(at)) {
      if (!d.has(o)) {
        d.set(o, h);
        queue.push(o);
      }
    }
  }
  return d;
}

/**
 * The members a group is ranked from: those fewest hops from the rest of
 * it. For a very large group, the middle of the longest way through it
 * that two walks find.
 */
export function middleOf(members: readonly string[], next: (id: string) => readonly string[], name: (id: string) => string): string[] {
  if (members.length <= EXACT_MIDDLE) {
    let least = Infinity;
    const ecc = new Map<string, number>();
    for (const id of members) {
      let far = 0;
      for (const h of hopsFrom([id], next).values()) if (h > far) far = h;
      ecc.set(id, far);
      if (far < least) least = far;
    }
    return members.filter((id) => ecc.get(id) === least);
  }
  const first = [...members].sort((a, b) => natural(name(a), name(b)))[0]!;
  const farthest = (from: string) => {
    const d = hopsFrom([from], next);
    let best = from;
    for (const [id, h] of d) if (h > d.get(best)! || (h === d.get(best)! && natural(name(id), name(best)) < 0)) best = id;
    return { best, d };
  };
  const a = farthest(first).best;
  const { best: b, d: fromA } = farthest(a);
  const fromB = hopsFrom([b], next);
  const half = Math.floor(fromA.get(b)! / 2);
  const mid = members.filter((id) => fromA.get(id) === half && fromB.get(id) === fromA.get(b)! - half);
  return mid.length ? [mid.sort((x, y) => natural(name(x), name(y)))[0]!] : [a];
}

/**
 * A way round every member and back to the first, if a short search finds
 * one: neighbours tried in the order of their names, from the member whose
 * name comes first.
 */
export function ringThrough(members: readonly string[], next: (id: string) => readonly string[], name: (id: string) => string): string[] | null {
  const n = members.length;
  if (n < 4) return null;
  let links = 0;
  for (const id of members) {
    const k = next(id).length;
    if (k < 2) return null;
    links += k;
  }
  links /= 2;
  if (links - n > Math.max(2, n / 4)) return null;
  const order = new Map(members.map((id) => [id, [...next(id)].sort((a, b) => natural(name(a), name(b)))]));
  const start = [...members].sort((a, b) => natural(name(a), name(b)))[0]!;
  // Walked with a stack of its own: a ring of thousands is deeper than the
  // engine's own stack goes.
  const path = [start];
  const used = new Set(path);
  const tried: number[] = [0];
  let work = 1;
  while (path.length) {
    const at = path[path.length - 1]!;
    const options = order.get(at)!;
    if (path.length === n && options.includes(start)) return path;
    let i = tried[tried.length - 1]!;
    while (i < options.length && used.has(options[i]!)) i += 1;
    if (i >= options.length) {
      used.delete(at);
      path.pop();
      tried.pop();
      continue;
    }
    if ((work += 1) > RING_SEARCH) return null;
    tried[tried.length - 1] = i + 1;
    used.add(options[i]!);
    path.push(options[i]!);
    tried.push(0);
  }
  return null;
}

const nextOnRing = (cycle: readonly string[], a: string, b: string): boolean => {
  const by = Math.abs(cycle.indexOf(a) - cycle.indexOf(b));
  return by === 1 || by === cycle.length - 1;
};

/** The places round a ring, clockwise: each a device, or the two of a pair
 *  that is part of it, in the order the ring goes through them. */
export function placesOnRing(s: Pick<Structure, 'unitOf'>, cycle: readonly string[]): string[][] {
  const out: string[][] = [];
  for (const id of cycle) {
    const last = out[out.length - 1];
    if (last && s.unitOf.get(last[0]!) === s.unitOf.get(id)) last.push(id);
    else out.push([id]);
  }
  if (out.length > 1 && s.unitOf.get(out[0]![0]!) === s.unitOf.get(out[out.length - 1]![0]!)) out[0]!.unshift(...out.pop()!);
  return out;
}

export interface StructureOptions {
  /** Tiers worked out over a wider scope, so that blocks agree. */
  tiers?: ReadonlyMap<string, number>;
  /** A discovery's seed: the root of a group nothing else ranks. */
  root?: string;
  /** Also one unit: two devices at the end of the same two or more links,
   *  with nothing below them, no third like them and none that comes
   *  between them by name. Round a hub they would otherwise be two leaves
   *  at different heights. `named` for those alone that are the only two of
   *  their kind by name as well (BORDER-1 and BORDER-2 among the leaves of a
   *  fabric), and not two of a row of switches. */
  twins?: boolean | 'named';
  /** Devices fed from above by something that is not in this block (the
   *  switch of a section, cabled to a firewall outside it). */
  fed?: ReadonlySet<string>;
}

/**
 * The structure of one block of devices: the links between them, and no
 * others, decide it.
 */
export function structureOf(devices: readonly UnitDevice[], links: readonly UnitLink[], options: StructureOptions = {}): Structure {
  const byId = new Map(devices.map((d) => [d.id, d]));
  const ids = devices.map((d) => d.id);
  const name = (id: string) => byId.get(id)!.name || id;
  const sets = new Map<string, Set<string>>(ids.map((id) => [id, new Set<string>()]));
  const inside: UnitLink[] = [];
  const many = new Map<string, number>();
  const both = (a: string, b: string) => (a < b ? `${a}\u0001${b}` : `${b}\u0001${a}`);
  // A cable into a switch's management port is a link like any other to
  // the drawing, but not to what stands above what: `over` leaves it out.
  const bandSets = new Map<string, Set<string>>(ids.map((id) => [id, new Set<string>()]));
  for (const l of links) {
    if (l.source === l.target || !byId.has(l.source) || !byId.has(l.target)) continue;
    sets.get(l.source)!.add(l.target);
    sets.get(l.target)!.add(l.source);
    if (!l.outOfBand) {
      bandSets.get(l.source)!.add(l.target);
      bandSets.get(l.target)!.add(l.source);
    }
    inside.push(l);
    many.set(both(l.source, l.target), (many.get(both(l.source, l.target)) ?? 0) + 1);
  }
  const adj = new Map<string, string[]>([...sets].map(([id, s]) => [id, [...s].sort()]));
  const over = new Map<string, string[]>([...bandSets].map(([id, s]) => [id, [...s].sort()]));
  const deg = (id: string) => adj.get(id)!.length;
  const degOver = (id: string) => over.get(id)!.length;
  const { upstream } = proven(inside);

  // 1. Tiers.
  const base = options.tiers ?? scopeTiers(devices, inside);
  const tier = new Map(ids.map((id) => [id, base.get(id) ?? 0]));

  // 2. Dependents, each judged by the tiers as they stood. What hangs off
  //    the device alone (the servers behind a load balancer) comes with it
  //    and is not what it plugs into.
  const lowered: [string, number][] = [];
  for (const d of ids) {
    const all = over.get(d)!;
    if (all.length === 0) continue;
    if (WAY_OUT.has(byId.get(d)!.deviceType) || upstream.has(d)) continue;
    const td = tier.get(d)!;
    if (!all.every((n) => tier.get(n)! > td)) continue;
    const ns = all.length <= 2 ? all : all.filter((n) => degOver(n) > 1);
    if (ns.length === 0 || ns.length > 2) continue;
    const fed = ns.some((n) => options.fed?.has(n) || over.get(n)!.some((m) => m !== d && !ns.includes(m) && tier.get(m)! < tier.get(n)! && degOver(m) >= 2));
    if (!fed) continue;
    const to = Math.max(...ns.map((n) => tier.get(n)!)) + 0.5;
    if (all.every((n) => ns.includes(n) || tier.get(n)! > to)) lowered.push([d, to]);
  }
  for (const [d, t] of lowered) tier.set(d, t);

  // A wireless controller is ranked with the switches a core is one of, and
  // is plugged into one: it stands below every switch of its own tier it is
  // cabled to, whether anything stands above that one or not.
  for (const d of ids) {
    if (byId.get(d)!.deviceType !== 'wireless-controller' || upstream.has(d)) continue;
    const td = tier.get(d)!;
    if (adj.get(d)!.some((n) => SWITCHES.has(byId.get(n)!.deviceType) && tier.get(n) === td)) tier.set(d, td + 0.5);
  }

  // 3. Ranks inside a tier.
  const sub = new Map(ids.map((id) => [id, 0]));
  const rings: string[][] = [];
  const grouped = new Set<string>();
  for (const start of ids) {
    if (grouped.has(start)) continue;
    const t = tier.get(start)!;
    const comp = [start];
    grouped.add(start);
    for (let i = 0; i < comp.length; i += 1) {
      for (const o of adj.get(comp[i]!)!) {
        if (!grouped.has(o) && tier.get(o) === t) {
          grouped.add(o);
          comp.push(o);
        }
      }
    }
    if (comp.length < 2) continue;
    const within = new Set(comp);
    const sameCache = new Map<string, string[]>();
    const same = (id: string) => {
      let s = sameCache.get(id);
      if (!s) {
        s = adj.get(id)!.filter((o) => within.has(o));
        sameCache.set(id, s);
      }
      return s;
    };
    const rankFrom = (from: readonly string[]) => {
      for (const [id, h] of hopsFrom(from, same)) sub.set(id, h);
    };
    const degs = comp.map((id) => same(id).length).sort((a, b) => a - b);
    const median = degs[Math.floor(degs.length / 2)]!;
    const most = degs[degs.length - 1]!;
    const fed = comp.filter((id) => options.fed?.has(id) || over.get(id)!.some((o) => tier.get(o)! < t));
    // Spines and their leaves: two or more members with the most links in
    // the group and none between themselves, every other member on at
    // least two of them and on at most one member that is no spine (its
    // partner). The spines are the top, whichever leaf carries the way out.
    if (most >= 3) {
      const spines = new Set(comp.filter((id) => same(id).length === most));
      const apart = [...spines].every((id) => same(id).every((o) => !spines.has(o)));
      const leaf = (id: string) => {
        let on = 0;
        let off = 0;
        for (const o of same(id)) {
          if (spines.has(o)) on += 1;
          else off += 1;
        }
        return on >= 2 && off <= 1;
      };
      if (spines.size >= 2 && spines.size < comp.length && apart && comp.every((id) => spines.has(id) || leaf(id))) {
        rankFrom([...spines]);
        continue;
      }
    }
    if (fed.length) {
      rankFrom(fed);
      continue;
    }
    if (most >= 3 && most >= 2 * median + 1) {
      // Where every member is as near the rest as any other (spines and
      // leaves seen as one kind of switch), the top is the well-connected
      // ones that made this a hub and its spokes.
      const middle = middleOf(comp, same, name);
      const hubs = middle.filter((id) => same(id).length >= 2 * median + 1);
      rankFrom(hubs.length ? hubs : middle);
      continue;
    }
    const ring = ringThrough(comp, same, name);
    if (ring) {
      rings.push(ring);
      continue;
    }
    rankFrom(options.root !== undefined && within.has(options.root) ? [options.root] : middleOf(comp, same, name));
  }
  const ringOf = new Map<string, number>();
  rings.forEach((cycle, i) => cycle.forEach((id) => ringOf.set(id, i)));
  const nonLeaf = (id: string, not: string) => adj.get(id)!.filter((o) => o !== not && deg(o) >= 2);
  /** How many neighbours two linked devices share, where that is at least
   *  one and at least half of what each has. */
  const sharing = (a: string, b: string): number => {
    const na = nonLeaf(a, b);
    const nb = new Set(nonLeaf(b, a));
    let shared = 0;
    for (const x of na) if (nb.has(x)) shared += 1;
    return shared >= 1 && shared * 2 >= na.length && shared * 2 >= nb.size ? shared : 0;
  };
  // Two linked devices of one tier that share their neighbours stand
  // level, at the height of the higher: one of them carrying the uplink
  // does not make the other its subordinate.
  for (const a of ids) {
    if (ringOf.has(a)) continue;
    for (const b of adj.get(a)!) {
      if (a >= b || ringOf.has(b) || tier.get(a) !== tier.get(b) || sub.get(a) === sub.get(b)) continue;
      if (Math.abs(sub.get(a)! - sub.get(b)!) !== 1 || sharing(a, b) === 0) continue;
      const low = sub.get(a)! > sub.get(b)! ? a : b;
      const to = Math.min(sub.get(a)!, sub.get(b)!);
      // Not where that would put it level with something else it hangs off.
      if (adj.get(low)!.some((o) => o !== a && o !== b && tier.get(o) === tier.get(low) && sub.get(o) === to)) continue;
      sub.set(low, to);
    }
  }
  const key = (id: string) => tier.get(id)! * 1000 + sub.get(id)!;

  // 4. Units.
  const unitOf = new Map<string, Unit>();
  const units: Unit[] = [];
  const make = (members: readonly string[]) => {
    const sorted = [...members].sort((a, b) => natural(name(a), name(b)));
    const u: Unit = { id: sorted[0]!, members: sorted, key: Math.min(...sorted.map(key)), rank: 0, parent: null, children: [], beside: [], besideOf: null };
    units.push(u);
    for (const m of sorted) unitOf.set(m, u);
  };
  // Declared pairs first; on a ring, where the two are next to each other.
  const declared = new Map<string, string[]>();
  for (const d of devices) {
    if (!d.pair) continue;
    declared.set(d.pair, [...(declared.get(d.pair) ?? []), d.id]);
  }
  for (const k of [...declared.keys()].sort()) {
    const members = declared.get(k)!.filter((id, _, all) => {
      const ring = ringOf.get(id);
      return ring === undefined || (all.length === 2 && all.every((o) => ringOf.get(o) === ring) && nextOnRing(rings[ring]!, all[0]!, all[1]!));
    });
    if (members.length >= 2) make(members);
  }
  // Linked twins.
  const twins: { a: string; b: string; shared: number }[] = [];
  for (const a of ids) {
    if (unitOf.has(a) || ringOf.has(a)) continue;
    for (const b of adj.get(a)!) {
      if (a >= b || unitOf.has(b) || ringOf.has(b) || key(a) !== key(b)) continue;
      const shared = sharing(a, b);
      if (shared > 0) twins.push({ a, b, shared });
    }
  }
  twins.sort((x, y) => y.shared - x.shared || natural(name(x.a), name(y.a)) || natural(name(x.b), name(y.b)));
  for (const c of twins) if (!unitOf.has(c.a) && !unitOf.has(c.b)) make([c.a, c.b]);
  // Unlinked peers.
  const peers = new Map<string, string[]>();
  for (const id of ids) {
    if (unitOf.has(id) || ringOf.has(id)) continue;
    const ns = adj.get(id)!;
    if (ns.length < 2 || !ns.some((o) => key(o) > key(id))) continue;
    const k = `${key(id)}|${ns.join('\u0001')}`;
    const list = peers.get(k);
    if (list) list.push(id);
    else peers.set(k, [id]);
  }
  for (const members of peers.values()) if (members.length >= 2 && members.length <= 8) make(members);
  // Then peers by what they feed: two devices of one kind and height, not
  // linked, with the same things below them, whatever each has above (two
  // edge routers, each on a provider of its own).
  const feeders = new Map<string, string[]>();
  for (const id of ids) {
    if (unitOf.has(id) || ringOf.has(id)) continue;
    const below = adj.get(id)!.filter((o) => key(o) > key(id));
    if (below.length === 0 || below.some((o) => deg(o) < 2)) continue;
    const fedUnits = [...new Set(below.map((o) => unitOf.get(o)?.id ?? o))].sort();
    // Of what the network leaves by, one is as good as another: an internet
    // circuit and an MPLS one over a pair of routers are a pair as well.
    const type = byId.get(id)!.deviceType;
    const k = `${key(id)}|${WAY_OUT.has(type) ? 'way out' : type}|${fedUnits.join('\u0001')}`;
    const list = feeders.get(k);
    if (list) list.push(id);
    else feeders.set(k, [id]);
  }
  for (const members of feeders.values()) if (members.length === 2) make(members);
  if (options.twins) {
    const ends = new Map<string, string[]>();
    for (const id of ids) {
      if (unitOf.has(id) || ringOf.has(id)) continue;
      const ns = adj.get(id)!;
      if (ns.length < 2 || ns.some((o) => key(o) > key(id))) continue;
      const k = `${key(id)}|${ns.join('\u0001')}`;
      const list = ends.get(k);
      if (list) list.push(id);
      else ends.set(k, [id]);
    }
    // Not where another device on the same links comes between the two by
    // name: those stand in the order of their names, that one between them.
    const parted = (a: string, b: string) => adj.get(adj.get(a)![0]!)!.some((o) => {
      if (o === a || o === b || key(o) !== key(a) || !adj.get(a)!.every((n) => adj.get(o)!.includes(n))) return false;
      return natural(name(a), name(o)) !== natural(name(b), name(o));
    });
    const stem = (id: string) => name(id).toLowerCase().replace(/\d+$/, '');
    const stems = new Map<string, number>();
    for (const id of ids) stems.set(`${key(id)}|${stem(id)}`, (stems.get(`${key(id)}|${stem(id)}`) ?? 0) + 1);
    const only = (a: string, b: string) => options.twins !== 'named' || (stem(a) === stem(b) && stems.get(`${key(a)}|${stem(a)}`) === 2);
    for (const members of ends.values()) if (members.length === 2 && !parted(members[0]!, members[1]!) && only(members[0]!, members[1]!)) make(members);
  }
  for (const id of ids) if (!unitOf.has(id)) make([id]);

  // 5. Ranks, and the parent each unit hangs off.
  const parents = new Map<Unit, Map<Unit, number>>(units.map((u) => [u, new Map()]));
  for (const a of ids) {
    const ua = unitOf.get(a)!;
    for (const b of over.get(a)!) {
      const ub = unitOf.get(b)!;
      if (ua === ub || ua.key >= ub.key) continue;
      const of = parents.get(ub)!;
      of.set(ua, (of.get(ua) ?? 0) + 1);
    }
  }
  const unitName = (u: Unit) => name(u.members[0]!);
  const byKey = [...units].sort((x, y) => x.key - y.key || natural(unitName(x), unitName(y)));
  // Everything linked together, however: a unit with nothing above it
  // starts below every higher tier of what it is linked into.
  const partOf = new Map<string, number>();
  let parts = 0;
  for (const start of ids) {
    if (partOf.has(start)) continue;
    const queue = [start];
    partOf.set(start, parts);
    for (let i = 0; i < queue.length; i += 1) {
      for (const o of adj.get(queue[i]!)!) {
        if (!partOf.has(o)) {
          partOf.set(o, parts);
          queue.push(o);
        }
      }
    }
    parts += 1;
  }
  const levels = Array.from({ length: parts }, () => ({ tier: -Infinity, above: -1, here: -1 }));
  const unitTier = (u: Unit) => Math.floor(u.key / 1000 + 1e-9);
  for (const u of byKey) {
    const level = levels[partOf.get(u.members[0]!)!]!;
    const t = unitTier(u);
    if (t > level.tier) {
      level.above = Math.max(level.above, level.here);
      level.here = -1;
      level.tier = t;
    }
    let rank = -1;
    for (const p of parents.get(u)!.keys()) if (p.rank + 1 > rank) rank = p.rank + 1;
    if (rank < 0) rank = level.above + 1;
    u.rank = rank;
    if (rank > level.here) level.here = rank;
  }
  // A device linked to nothing is not the top of anything: a server nothing
  // says the switch of stands in the row of the lowest of what is linked of
  // its tier or above, and a row below all of it where its tier is lower
  // still, never in the first row beside the way out.
  const linked = units.filter((u) => u.members.some((m) => deg(m) > 0));
  if (linked.length > 0) {
    for (const u of units) {
      if (u.members.some((m) => deg(m) > 0)) continue;
      const t = unitTier(u);
      const over = linked.filter((o) => unitTier(o) <= t);
      if (over.length === 0) continue;
      const deepest = Math.max(...over.map((o) => o.rank));
      u.rank = over.length === linked.length && linked.every((o) => unitTier(o) < t) ? deepest + 1 : deepest;
    }
  }
  const roots: Unit[] = [];
  for (const u of units) {
    let best: Unit | null = null;
    let most = 0;
    for (const [p, count] of parents.get(u)!) {
      if (p.rank !== u.rank - 1) continue;
      if (best === null || count > most || (count === most && natural(unitName(p), unitName(best)) < 0)) {
        best = p;
        most = count;
      }
    }
    u.parent = best;
    if (best) best.children.push(u);
    else roots.push(u);
  }
  // A unit with nothing above it and nothing that hangs off it alone
  // stands beside the unit it shares what it feeds with, where everything
  // it feeds is still below it there.
  const feeds = new Map<Unit, Map<Unit, number>>();
  for (const [child, ps] of parents) {
    for (const [p, count] of ps) {
      if (!feeds.has(p)) feeds.set(p, new Map());
      feeds.get(p)!.set(child, count);
    }
  }
  for (const u of [...roots]) {
    if (u.children.length > 0) continue;
    const fed = feeds.get(u);
    if (!fed || fed.size === 0) continue;
    let to: Unit | null = null;
    let most = 0;
    for (const [child, count] of fed) {
      const host = child.parent;
      if (!host || host === u || host.besideOf) continue;
      if (to === null || count > most || (count === most && natural(unitName(host), unitName(to)) < 0)) {
        to = host;
        most = count;
      }
    }
    if (!to) continue;
    let fits = true;
    for (const child of fed.keys()) if (child.rank <= to.rank) fits = false;
    if (!fits) continue;
    u.besideOf = to;
    u.rank = to.rank;
    to.beside.push(u);
    roots.splice(roots.indexOf(u), 1);
  }
  // The same for a unit at the foot of a chain from above that nothing
  // else hangs off (two edge routers under their provider, feeding the
  // border leaves the spines are the head of): it stands beside that head
  // with its chain over it. The chain stays its own; a layout that cannot
  // draw it so draws the chain as the tree it is.
  for (const u of byKey) {
    if (u.besideOf || u.children.length > 0 || !u.parent || u.beside.length) continue;
    const fed = feeds.get(u);
    if (!fed || fed.size === 0) continue;
    let chain = true;
    for (let p: Unit | null = u.parent; p; p = p.parent) if (p.children.length !== 1 || p.beside.length || p.besideOf) chain = false;
    if (!chain) continue;
    let to: Unit | null = null;
    let most = 0;
    for (const [child, count] of fed) {
      const host = child.parent;
      if (!host || host === u || host.besideOf || host.parent) continue;
      if (to === null || count > most || (count === most && natural(unitName(host), unitName(to)) < 0)) {
        to = host;
        most = count;
      }
    }
    if (!to) continue;
    let fits = true;
    for (const child of fed.keys()) if (child.rank <= to.rank) fits = false;
    if (!fits) continue;
    u.besideOf = to;
    to.beside.push(u);
  }
  // The siblings two devices further down are cabled across, one under each:
  // the two ways round a ring that starts and ends at what is over them.
  const across = new Map<Unit, Set<Unit>>();
  for (const a of ids) {
    for (const b of adj.get(a)!) {
      if (a >= b) continue;
      let x = unitOf.get(a)!;
      let y = unitOf.get(b)!;
      if (x === y || x.parent === y || y.parent === x || x.parent === y.parent) continue;
      for (let step = 0; step < CLIMB_MOST && x !== y && x.parent && y.parent && x.parent !== y.parent; step += 1) {
        if (x.rank >= y.rank) x = x.parent;
        if (y.rank > x.rank && y.parent && y.parent !== x.parent) y = y.parent;
      }
      if (x === y || !x.parent || x.parent !== y.parent) continue;
      across.set(x, (across.get(x) ?? new Set()).add(y));
      across.set(y, (across.get(y) ?? new Set()).add(x));
    }
  }
  // Siblings in the order of their names; those cabled to each other in a
  // chain stand next to each other along it, so that no link of the chain
  // runs through a sibling; and where none are, the branches that are cabled
  // to each other do, so that a ring reads from left to right.
  const between = (list: Unit[]): Unit[] => {
    if (list.length < 3) return list;
    const index = new Map(list.map((u, i) => [u, i]));
    const next = new Map<Unit, Set<Unit>>();
    for (const u of list) {
      for (const m of u.members) {
        for (const o of adj.get(m)!) {
          const other = unitOf.get(o)!;
          if (other === u || !index.has(other)) continue;
          if (!next.has(u)) next.set(u, new Set());
          next.get(u)!.add(other);
        }
      }
    }
    if (next.size === 0) {
      for (const u of list) {
        const to = [...(across.get(u) ?? [])].filter((o) => index.has(o));
        if (to.length) next.set(u, new Set(to));
      }
    }
    if (next.size === 0) return list;
    const out: Unit[] = [];
    const done = new Set<Unit>();
    for (const u of list) {
      if (done.has(u)) continue;
      if (!next.has(u)) {
        done.add(u);
        out.push(u);
        continue;
      }
      const group: Unit[] = [u];
      const seen = new Set<Unit>([u]);
      for (let i = 0; i < group.length; i += 1) {
        for (const o of next.get(group[i]!)!) {
          if (!seen.has(o)) {
            seen.add(o);
            group.push(o);
          }
        }
      }
      group.sort((x, y) => index.get(x)! - index.get(y)!);
      const ends = group.filter((g) => next.get(g)!.size === 1);
      const chain = ends.length === 2 && group.every((g) => next.get(g)!.size <= 2);
      if (chain) {
        let at: Unit | undefined = ends[0]!;
        let from: Unit | undefined;
        while (at) {
          out.push(at);
          done.add(at);
          const on: Unit | undefined = [...next.get(at)!].find((o) => o !== from && !done.has(o));
          from = at;
          at = on;
        }
      } else {
        for (const g of group) {
          done.add(g);
          out.push(g);
        }
      }
    }
    return out;
  };
  for (const u of units) {
    u.children.sort((x, y) => natural(unitName(x), unitName(y)));
    u.children = between(u.children);
    u.beside.sort((x, y) => natural(unitName(x), unitName(y)));
  }
  roots.sort((x, y) => x.key - y.key || natural(unitName(x), unitName(y)));
  let minTier = Infinity;
  for (const id of ids) if (tier.get(id)! < minTier) minTier = tier.get(id)!;
  return { ids, adj, cables: (a, b) => many.get(both(a, b)) ?? 0, tier, units, unitOf, roots, rings, ringOf, minTier: Number.isFinite(minTier) ? minTier : 0, name, unitName };
}

/**
 * The key devices declared a pair share, from what the page holds about
 * them: a chassis pair split in two carries what the pair is known by, and
 * a cluster or MLAG pair names its other members.
 */
export function declaredPairs(
  devices: readonly { id: string; label: string; hostname?: string; stackPair?: string; haPeers?: readonly string[] }[],
): Map<string, string> {
  const out = new Map<string, string>();
  const byName = new Map<string, string>();
  for (const d of devices) {
    for (const n of [d.label, d.hostname]) {
      const k = n?.trim().toLowerCase();
      if (k && !byName.has(k)) byName.set(k, d.id);
    }
  }
  // Joined as sets, so that A naming B and B naming C are one cluster.
  const lead = new Map<string, string>();
  const find = (id: string): string => {
    let at = id;
    while (lead.get(at) !== undefined && lead.get(at) !== at) at = lead.get(at)!;
    return at;
  };
  const join = (a: string, b: string) => {
    const ra = find(a);
    const rb = find(b);
    if (ra === rb) return;
    if (ra < rb) lead.set(rb, ra);
    else lead.set(ra, rb);
  };
  const stacks = new Map<string, string>();
  for (const d of devices) {
    const stack = d.stackPair?.trim().toLowerCase();
    if (stack) {
      const first = stacks.get(stack);
      if (first === undefined) stacks.set(stack, d.id);
      else join(first, d.id);
    }
    for (const peer of d.haPeers ?? []) {
      const other = byName.get(peer.trim().toLowerCase());
      if (other !== undefined && other !== d.id) join(d.id, other);
    }
  }
  if (lead.size === 0) return out;
  const sizes = new Map<string, number>();
  for (const d of devices) {
    const r = find(d.id);
    sizes.set(r, (sizes.get(r) ?? 0) + 1);
  }
  for (const d of devices) {
    const r = find(d.id);
    if ((sizes.get(r) ?? 0) >= 2) out.set(d.id, `pair:${r}`);
  }
  return out;
}
