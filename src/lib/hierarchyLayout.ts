/**
 * Which layer each device of a topology belongs to, the way a network
 * engineer draws one: the internet at the top, the edge under it, the core
 * under that, and the access layer at the bottom.
 *
 * Arrange by layer places the devices (`tierLayout.ts`); this says which
 * layer each is in, and folding a branch reads the same answer.
 *
 * How the tiers are decided, in order:
 *
 * 1. **What the device is.** A firewall sits above a core switch and below the
 *    internet, whatever the cabling says. This is the part a generic graph
 *    layout cannot know and is most of why those produce diagrams nobody
 *    recognises.
 * 2. **What it is plugged into.** A device whose type says nothing — a
 *    `generic`, an imported shape — takes a tier one below the highest thing
 *    it connects to. Applied repeatedly, so a chain of unknowns resolves.
 * 3. **How far it is from the middle.** A group of unknowns joined only to
 *    each other — a crawl that could only call everything a switch — still
 *    has a shape: the device fewest hops from everything else is its middle
 *    and goes at the top of the group, and each hop out is a tier down. The
 *    group sits below every typed tier. A lone unknown with no links goes to
 *    the bottom rather than somewhere arbitrary in the middle.
 * 4. **What the device itself said**. Where a crawl read a default
 *    route, the link carries a proven direction, and the end traffic leaves
 *    by belongs above the end it leaves from. This is applied last and beats
 *    the three above, because the first is a guess from a glyph and this is
 *    the device stating where it sends traffic it has no other route for.
 */
import type { DeviceType } from '../types/domain';

export interface HierarchyNode {
  id: string;
  deviceType: DeviceType;
}

export interface HierarchyEdge {
  source: string;
  target: string;
  /** Which way traffic proven to leave by this link goes.
   *
   *  Set only where a crawl read the device's own default route, so
   *  it is evidence rather than a guess: `forward` means the *target* is the
   *  way out and belongs above the source. A link nobody proved carries
   *  `none` or nothing and constrains nothing. */
  direction?: 'none' | 'forward' | 'reverse' | 'both';
}

/** The room between a device and what hangs under it, and between two
 *  symbols side by side in a layer: what Arrange by layer measures with. */
export const RANK_GAP = 160;
export const SIBLING_GAP = 96;

/**
 * The tier a device belongs to purely by what it is.
 *
 * Undefined means "the drawing has not said" — a plain shape, a `generic`, an
 * imported icon nobody typed a role onto — and those are placed by what they
 * connect to instead. Deliberately coarse: the point is a readable top-to-
 * bottom flow, not a taxonomy.
 */
export const TIER_OF_TYPE: Partial<Record<DeviceType, number>> = {
  internet: 0,
  cloud: 0,
  'private-cloud': 0,
  site: 0,
  'mpls-cloud': 0,
  vpn: 1,
  router: 1,
  firewall: 2,
  waf: 2,
  'core-switch': 3,
  'l3-switch': 3,
  'wireless-controller': 3,
  'load-balancer': 4,
  'distribution-switch': 4,
  'access-switch': 5,
  'l2-switch': 5,
  'access-point': 6,
  server: 6,
  'vm-host': 6,
  'blade-chassis': 6,
  vm: 6,
  storage: 6,
  application: 6,
  database: 6,
  printer: 7,
  camera: 7,
  'ip-phone': 7,
  endpoint: 7,
};

/** Each node's neighbours, once each, no self-links, sorted so nothing
 *  depends on the order the links were drawn. */
function adjacency(nodes: readonly HierarchyNode[], edges: readonly HierarchyEdge[]): Map<string, string[]> {
  const ids = new Set(nodes.map((n) => n.id));
  const sets = new Map<string, Set<string>>(nodes.map((n) => [n.id, new Set<string>()]));
  for (const e of edges) {
    if (!ids.has(e.source) || !ids.has(e.target) || e.source === e.target) continue;
    sets.get(e.source)!.add(e.target);
    sets.get(e.target)!.add(e.source);
  }
  return new Map([...sets].map(([id, s]) => [id, [...s].sort()]));
}

/** Hops from `start` to everything reachable. */
function hopsFrom(start: string, adj: Map<string, string[]>): Map<string, number> {
  const seen = new Map<string, number>([[start, 0]]);
  const queue = [start];
  for (let i = 0; i < queue.length; i += 1) {
    const at = queue[i]!;
    const d = seen.get(at)!;
    for (const next of adj.get(at) ?? []) {
      if (!seen.has(next)) {
        seen.set(next, d + 1);
        queue.push(next);
      }
    }
  }
  return seen;
}

/** The tier every node lands in, by the rules in the module comment. */
export function tiersFor(nodes: HierarchyNode[], edges: HierarchyEdge[]): Map<string, number> {
  const ids = new Set(nodes.map((n) => n.id));
  const neighbours = adjacency(nodes, edges);

  const tier = new Map<string, number>();
  for (const n of nodes) {
    const t = TIER_OF_TYPE[n.deviceType];
    if (t !== undefined) tier.set(n.id, t);
  }

  // Rule 2, from the highest known down, so that each unknown is settled by
  // the highest thing it connects to and by the shortest way to it. Read one
  // after another in the order of the page, a ring of unknowns under a
  // firewall went down one way round and back to the top by its last cable.
  const waiting: string[][] = [];
  const reach = (id: string, t: number) => (waiting[t] ??= []).push(id);
  for (const [id, t] of tier) reach(id, t);
  for (let t = 0; t < waiting.length; t += 1) {
    for (const id of waiting[t] ?? []) {
      for (const next of neighbours.get(id) ?? []) {
        if (tier.has(next)) continue;
        tier.set(next, t + 1);
        reach(next, t + 1);
      }
    }
  }

  // Rule 3. After rule 2 has settled, an unknown has no typed neighbour, so
  // the unknowns left form groups joined only to each other. Each group is
  // ranked from its middle — the node fewest hops from the rest of it, ties
  // to more links, then the id — and sits below every typed tier.
  const deepest = tier.size ? Math.max(...tier.values()) : -1;
  const unknown = nodes.filter((n) => !tier.has(n.id));
  const placed = new Set<string>();
  for (const n of unknown) {
    if (placed.has(n.id)) continue;
    const members = [...hopsFrom(n.id, neighbours).keys()];
    const ecc = new Map(members.map((id) => [id, Math.max(...hopsFrom(id, neighbours).values())]));
    const centre = [...members].sort(
      (a, b) =>
        ecc.get(a)! - ecc.get(b)! ||
        (neighbours.get(b)?.length ?? 0) - (neighbours.get(a)?.length ?? 0) ||
        (a < b ? -1 : 1),
    )[0]!;
    for (const [id, hops] of hopsFrom(centre, neighbours)) {
      tier.set(id, deepest + 1 + hops);
      placed.add(id);
    }
  }

  // Rule 4: a proven direction outranks all three above.
  //
  // The rules so far are the glyph, the cabling and a fallback. None of them
  // is the device's own forwarding decision, and a link carries
  // one wherever a crawl read a default route: `forward` means the target is
  // the way out. A glyph is a guess about what a box looks like; a default
  // route is the box saying where it sends traffic. So where they disagree,
  // this wins — which is the whole.
  //
  // Applied as a constraint rather than an assignment, so everything the
  // earlier rules got right is kept: only the end that is on the wrong side
  // moves, and only far enough.
  for (let pass = 0; pass < nodes.length + 1; pass += 1) {
    let changed = false;
    for (const e of edges) {
      if (!ids.has(e.source) || !ids.has(e.target)) continue;
      // `both` and `none` say nothing about which end is upstream.
      const upstream =
        e.direction === 'forward' ? e.target : e.direction === 'reverse' ? e.source : null;
      if (upstream === null) continue;
      const downstream = upstream === e.target ? e.source : e.target;
      const up = tier.get(upstream);
      const down = tier.get(downstream);
      if (up === undefined || down === undefined) continue;
      if (down > up) continue;
      tier.set(downstream, up + 1);
      changed = true;
    }
    // Bounded as well as fixed-point: a cycle of directions cannot happen
    // from real default routes, and must not spin here if it ever does.
    if (!changed) break;
  }

  // Close the gaps, so a topology with no firewalls does not leave an empty
  // band where the firewalls would have been.
  const used = [...new Set(tier.values())].sort((a, b) => a - b);
  const rank = new Map(used.map((t, i) => [t, i]));
  for (const [id, t] of tier) tier.set(id, rank.get(t) ?? 0);
  return tier;
}
