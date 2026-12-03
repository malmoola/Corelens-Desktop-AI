/**
 * A diagnosed path, placed on the diagram.
 *
 * A path report names its hops the way the network does: a device, the
 * port the packet enters it by and the port it leaves by. The diagram
 * knows nodes and links. This is the one place the first is turned into
 * the second, so the map overlay, Path-Trace's highlight and anything else
 * that marks a path on the drawing agree on which device and which cable
 * a hop is.
 *
 * - A hop is found by the device's names (its hostname or label, its DNS
 *   name), then by an address it holds, then by the name without its
 *   domain. Case is ignored.
 * - Between two hops the link is the one whose port labels are the ports
 *   the packet left and entered by, so of two parallel cables the right one
 *   is marked. Failing that, any link between the two devices; failing
 *   that, a gap: the network uses a link the drawing does not have.
 * - A hop drawn on no device of the page is listed, never guessed at, and
 *   the devices either side of it are joined across it.
 *
 * Pure: nothing here reads the store or changes the document.
 */
import { branchFolder } from './collapseBranch';
import { COLLAPSED_PREFIX, collapseView, foldKeyOf } from './collapse';
import { identity, shortInterface } from './topology';
import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

/** One hop as a path report gives it: the device, and the ports the packet
 *  enters and leaves it by. Either port may be empty, as at the two ends. */
export interface DiagnosisHopRef {
  device: string;
  inPort: string;
  outPort: string;
}

/** One way through the network: its hops in the order the packet meets
 *  them. Every equal-cost path is a leg of its own. */
export interface DiagnosisLeg {
  hops: readonly DiagnosisHopRef[];
}

// ---------------------------------------------------------------------------
// Devices by name

/** How a node answered to a name: 0 its main name (the hostname, or the
 *  label where it has none), 1 its other one, 2 its DNS name or the
 *  hostname a crawl read. */
interface Ranked {
  id: string;
  rank: number;
  order: number;
}

const lower = (text: string | null | undefined) => (text ?? '').trim().toLowerCase();

/** The name without its domain, as `identity` keys it; empty for an
 *  address, a MAC or nothing at all, which are never shortened. */
const shortKey = (name: string) => {
  const key = identity(name, '');
  return key.startsWith('n:') && key.length > 2 ? key : '';
};

/** An address as it is compared: no prefix length, any case. */
const bareAddress = (address: string | null | undefined) => lower(address).split('/')[0] ?? '';

/** A key's entries, made where there were none. */
function entry<K, V>(map: Map<K, V[]>, key: K): V[] {
  let list = map.get(key);
  if (!list) map.set(key, (list = []));
  return list;
}

/**
 * The devices of a page by what a path report or a trace calls them.
 *
 * The function returned gives, for a name, the ids of the devices it
 * names, best first, from the first of these that finds any: the exact
 * name (hostname, label, DNS name), an address the device holds, the name
 * without its domain. A name is never passed over for an address, nor an
 * address for a shortened name. Among exact names a device's main one
 * (its hostname, or its label where it has none) comes first, and drawing
 * order breaks the rest. Notes are never devices.
 */
export function nodeIdsByName(nodes: readonly TopoNode[]): (name: string) => string[] {
  const names = new Map<string, Ranked[]>();
  const addresses = new Map<string, Ranked[]>();
  const short = new Map<string, Ranked[]>();
  const put = (map: Map<string, Ranked[]>, key: string, id: string, rank: number, order: number) => {
    if (!key) return;
    const list = entry(map, key);
    const was = list.find((r) => r.id === id);
    if (!was) list.push({ id, rank, order });
    else if (rank < was.rank) was.rank = rank;
  };
  nodes.forEach((n, order) => {
    if (n.type === 'note') return;
    const d = n.data as Partial<DeviceNodeData>;
    const hostname = d.hostname?.trim() ?? '';
    const label = d.label?.trim() ?? '';
    const main = hostname || label;
    const other = hostname ? label : '';
    const more = [d.dnsName?.trim() ?? '', d.evidence?.hostname?.detail?.trim() ?? ''];
    put(names, lower(main), n.id, 0, order);
    put(names, lower(other), n.id, 1, order);
    for (const m of more) put(names, lower(m), n.id, 2, order);
    for (const a of d.addresses ?? []) put(addresses, bareAddress(a.address), n.id, 0, order);
    for (const name of [main, other, ...more]) if (name) put(short, shortKey(name), n.id, 0, order);
  });
  const ids = (found: Ranked[] | undefined) => [...(found ?? [])].sort((a, b) => a.rank - b.rank || a.order - b.order).map((r) => r.id);
  return (name: string) => {
    const want = lower(name);
    if (!want) return [];
    const byName = names.get(want);
    if (byName?.length) return ids(byName);
    const byAddress = addresses.get(bareAddress(want));
    if (byAddress?.length) return ids(byAddress);
    const key = shortKey(name);
    return key ? ids(short.get(key)) : [];
  };
}

// ---------------------------------------------------------------------------
// Links between hops

/** How a link between two hops was told: both its port labels are the
 *  ports the packet used, one is, or no port said which and it is a link
 *  between the two all the same. */
export type LinkMatch = 'ports' | 'port' | 'pair';

/** One end of a step: the hop, the device drawn for it, and the port the
 *  packet leaves it by (at the start of a step) or enters by (at the end). */
export interface PathEnd {
  hop: number;
  nodeId: string;
  port: string;
}

/** The packet going from one drawn device to the next. */
export type PathStep =
  | {
      kind: 'link';
      from: PathEnd;
      to: PathEnd;
      edgeId: string;
      /** True where the packet travels from the link's source to its
       *  target, false where it travels against the way it was drawn. */
      forward: boolean;
      match: LinkMatch;
      /** Hops between the two that are drawn on no device of the page. */
      via: number[];
    }
  | {
      /** The network goes from one device to the other and the page has no
       *  link between them. */
      kind: 'gap';
      from: PathEnd;
      to: PathEnd;
      via: number[];
    };

/** One leg as it falls on a page. */
export interface LegOnPage {
  /** Per hop, the device drawn for it, or null where the page has none. */
  hopNodes: (string | null)[];
  /** The devices the leg passes, in the order it passes them; a device
   *  met on two hops in a row is listed once. */
  nodeIds: string[];
  steps: PathStep[];
  /** The hops drawn on no device of the page, by index. */
  offPage: number[];
}

export interface PathOnPage {
  legs: LegOnPage[];
  /** Every device any leg passes, each once, in the order first met. */
  nodeIds: string[];
  /** Every link any leg takes, each once, in the order first met. */
  edgeIds: string[];
}

/** An interface that is not a socket a cable goes into: a VLAN interface,
 *  a loopback, a tunnel. A routed hop names these, and a cable's label
 *  never does, so they say nothing about which cable it is. */
const LOGICAL_PORT = /^(vl|vlan|bvi|bdi|irb|lo|loopback|tu|tunnel|nve|vti|null|dialer)[\s-]?\d/i;

const portKey = (port: string) => shortInterface(port).toLowerCase().replace(/\s+/g, '');
/** The same port without a subinterface: `gi0/0.10` is on `gi0/0`. */
const baseKey = (key: string) => key.replace(/\.\d+$/, '');

/** Whether a link's port label names the hop's port: `hit` where it does,
 *  `clash` where both name a port and they differ, `none` where either
 *  says nothing. A label may list several ports, as a bundle drawn as one
 *  line does. */
function portSays(label: string | undefined, port: string): 'hit' | 'clash' | 'none' {
  const want = port.trim();
  if (!want || LOGICAL_PORT.test(want)) return 'none';
  const parts = (label ?? '')
    .split(/[,;+]/)
    .map((p) => p.trim())
    .filter(Boolean);
  if (parts.length === 0) return 'none';
  const key = portKey(want);
  for (const p of parts) {
    const has = portKey(p);
    if (has === key || baseKey(has) === baseKey(key)) return 'hit';
  }
  return 'clash';
}

/** Cables before routed and logical links, those before tunnels, and a
 *  management link last: a packet on its way through the network does not
 *  go over the port a device is managed by. */
function kindRank(d: Partial<LinkData>): number {
  const kind = d.linkKind && d.linkKind !== 'auto' ? d.linkKind : d.overlay ? 'tunnel' : d.layer3 ? 'logical' : 'cable';
  switch (kind) {
    case 'logical':
      return 1;
    case 'tunnel':
      return 2;
    case 'management':
      return 3;
    default:
      return 0;
  }
}

const pairKey = (a: string, b: string) => (a < b ? `${a}\u0000${b}` : `${b}\u0000${a}`);

/** The page's links between devices, by the pair they join. A note's
 *  leader is not one, nor a line from a device to itself. */
function linksByPair(edges: readonly TopoEdge[]): Map<string, { edge: TopoEdge; order: number }[]> {
  const out = new Map<string, { edge: TopoEdge; order: number }[]>();
  edges.forEach((edge, order) => {
    if (edge.source === edge.target) return;
    if ((edge.data as Partial<LinkData> | undefined)?.kind === 'leader') return;
    entry(out, pairKey(edge.source, edge.target)).push({ edge, order });
  });
  return out;
}

/** The link the packet takes from `from` to `to`, or null where the page
 *  has no link between them. */
function linkBetween(
  links: Map<string, { edge: TopoEdge; order: number }[]>,
  from: PathEnd,
  to: PathEnd,
): { edgeId: string; forward: boolean; match: LinkMatch } | null {
  const candidates = links.get(pairKey(from.nodeId, to.nodeId));
  if (!candidates) return null;
  let best: { edgeId: string; forward: boolean; hits: number; clashes: number; kind: number; order: number } | null = null;
  for (const { edge, order } of candidates) {
    const d = (edge.data ?? {}) as Partial<LinkData>;
    const forward = edge.source === from.nodeId;
    const says = [
      portSays(forward ? d.sourcePortLabel : d.targetPortLabel, from.port),
      portSays(forward ? d.targetPortLabel : d.sourcePortLabel, to.port),
    ];
    const hits = says.filter((s) => s === 'hit').length;
    const clashes = says.filter((s) => s === 'clash').length;
    const kind = kindRank(d);
    const better =
      !best ||
      hits > best.hits ||
      (hits === best.hits && (clashes < best.clashes || (clashes === best.clashes && (kind < best.kind || (kind === best.kind && order < best.order)))));
    if (better) best = { edgeId: edge.id, forward, hits, clashes, kind, order };
  }
  if (!best) return null;
  return { edgeId: best.edgeId, forward: best.forward, match: best.hits === 2 ? 'ports' : best.hits === 1 ? 'port' : 'pair' };
}

/** Which of several devices of one name a hop is: the one linked to the
 *  hops either side of it, where that tells them apart; else the first. */
function choose(candidates: string[], near: Map<string, Set<string>>, before: string | null, after: string[]): string | null {
  if (candidates.length <= 1) return candidates[0] ?? null;
  let best: string | null = null;
  let score = -1;
  for (const id of candidates) {
    const links = near.get(id);
    const s = (before && links?.has(before) ? 1 : 0) + (after.some((a) => links?.has(a)) ? 1 : 0);
    if (s > score) {
      best = id;
      score = s;
    }
  }
  return best;
}

/** One leg on a page: the device each hop is drawn as, and the link or gap
 *  between each drawn device and the next. */
function legOnPage(
  leg: DiagnosisLeg,
  idsOf: (name: string) => string[],
  links: Map<string, { edge: TopoEdge; order: number }[]>,
  near: Map<string, Set<string>>,
): LegOnPage {
  const named = leg.hops.map((h) => idsOf(h.device));
  const hopNodes: (string | null)[] = [];
  let before: string | null = null;
  for (let i = 0; i < leg.hops.length; i += 1) {
    const after = named.slice(i + 1).find((c) => c.length > 0) ?? [];
    const chosen = choose(named[i] ?? [], near, before, after);
    hopNodes.push(chosen);
    if (chosen !== null) before = chosen;
  }

  const nodeIds: string[] = [];
  const steps: PathStep[] = [];
  const offPage: number[] = [];
  let last: { hop: number; nodeId: string } | null = null;
  let via: number[] = [];
  hopNodes.forEach((nodeId, hop) => {
    if (nodeId === null) {
      offPage.push(hop);
      if (last) via.push(hop);
      return;
    }
    if (last && last.nodeId === nodeId) {
      // The same device again: two hops on one box, or a way out and back
      // through devices the page does not draw. Nothing to join.
      last = { hop, nodeId };
      via = [];
      return;
    }
    if (last) {
      const from: PathEnd = { hop: last.hop, nodeId: last.nodeId, port: leg.hops[last.hop]?.outPort ?? '' };
      const to: PathEnd = { hop, nodeId, port: leg.hops[hop]?.inPort ?? '' };
      const link = linkBetween(links, from, to);
      steps.push(link ? { kind: 'link', from, to, ...link, via } : { kind: 'gap', from, to, via });
    }
    nodeIds.push(nodeId);
    last = { hop, nodeId };
    via = [];
  });
  return { hopNodes, nodeIds, steps, offPage };
}

/**
 * The legs of a diagnosed path as they fall on one page: for each leg, the
 * device each hop is drawn as, the devices in order of travel, and between
 * each drawn device and the next the exact link the packet takes (with the
 * way it travels along it) or a gap where the drawing has none.
 */
export function pathOnPage(page: Pick<ProjectPage, 'nodes' | 'edges'>, legs: readonly DiagnosisLeg[]): PathOnPage {
  const idsOf = nodeIdsByName(page.nodes);
  const links = linksByPair(page.edges);
  const near = new Map<string, Set<string>>();
  const join = (a: string, b: string) => {
    const set = near.get(a);
    if (set) set.add(b);
    else near.set(a, new Set([b]));
  };
  for (const list of links.values()) {
    for (const { edge } of list) {
      join(edge.source, edge.target);
      join(edge.target, edge.source);
    }
  }
  const out = legs.map((leg) => legOnPage(leg, idsOf, links, near));
  const nodeIds = new Set<string>();
  const edgeIds = new Set<string>();
  for (const leg of out) {
    for (const id of leg.nodeIds) nodeIds.add(id);
    for (const s of leg.steps) if (s.kind === 'link') edgeIds.add(s.edgeId);
  }
  return { legs: out, nodeIds: [...nodeIds], edgeIds: [...edgeIds] };
}

// ---------------------------------------------------------------------------
// Which page

/** A hop, by its leg and its place in that leg. */
export interface HopAt {
  leg: number;
  hop: number;
}

export interface PathPages {
  /** The page to show the path on: the one holding the hop where it
   *  breaks, and of those, or where nothing breaks, the one holding most
   *  of the path; the page in view where two hold as much. Null where no
   *  hop is drawn on any page. */
  pageId: string | null;
  /** The hops drawn on that page. */
  hops: HopAt[];
  /** The other pages holding hops that page does not, with those hops,
   *  most first. */
  others: { pageId: string; hops: HopAt[] }[];
  /** The hops drawn on no page at all. */
  nowhere: HopAt[];
}

/**
 * Which page a diagnosed path is shown on, and where the rest of it is.
 *
 * `firstBreak` is the hop the run says the path breaks at, as an index into
 * the first leg's hops, the way a report gives it.
 */
export function pagesFor(
  doc: Pick<ProjectDocument, 'pages' | 'activePageId'>,
  legs: readonly DiagnosisLeg[],
  firstBreak: number | null,
): PathPages {
  const all: (HopAt & { device: string })[] = legs.flatMap((leg, l) => leg.hops.map((h, i) => ({ leg: l, hop: i, device: lower(h.device) })));
  const breakName = firstBreak === null ? null : lower(legs[0]?.hops[firstBreak]?.device);
  const pages = doc.pages.map((page, order) => {
    const idsOf = nodeIdsByName(page.nodes);
    const on = new Set<string>();
    for (const h of all) if (h.device && !on.has(h.device) && idsOf(h.device).length > 0) on.add(h.device);
    return { id: page.id, order, on, holdsBreak: breakName !== null && on.has(breakName), active: page.id === doc.activePageId };
  });
  const ranked = pages
    .filter((p) => p.on.size > 0)
    .sort(
      (a, b) =>
        Number(b.holdsBreak) - Number(a.holdsBreak) ||
        b.on.size - a.on.size ||
        Number(b.active) - Number(a.active) ||
        a.order - b.order,
    );
  const chosen = ranked[0] ?? null;
  const strip = ({ leg, hop }: HopAt): HopAt => ({ leg, hop });
  const hops = chosen ? all.filter((h) => chosen.on.has(h.device)).map(strip) : [];
  const others = pages
    .filter((p) => p !== chosen)
    .map((p) => ({ page: p, hops: all.filter((h) => p.on.has(h.device) && !chosen?.on.has(h.device)).map(strip) }))
    .filter((p) => p.hops.length > 0)
    .sort((a, b) => b.hops.length - a.hops.length || a.page.order - b.page.order)
    .map((p) => ({ pageId: p.page.id, hops: p.hops }));
  const nowhere = all.filter((h) => !pages.some((p) => p.on.has(h.device))).map(strip);
  return { pageId: chosen?.id ?? null, hops, others, nowhere };
}

// ---------------------------------------------------------------------------
// Folds

/** What is folded on the page as it is drawn. */
export interface FoldState {
  /** Devices whose fan was folded by hand. */
  manual: readonly string[];
  /** Devices whose fan the zoom folded, and which have not been opened. */
  auto: readonly string[];
  /** Folded groups and sites, by fold key. */
  folded: ReadonlySet<string>;
}

export interface HopFolds {
  /** Fans the zoom folded that hide a hop. Opening them (adding them to
   *  the drill) brings the hop back; the zoom folded them, not a person. */
  open: string[];
  /** Hops that stay folded, each with the drawn node whose chip stands for
   *  it: the device holding a fan folded by hand, or a folded group's or
   *  site's box. What was folded by hand is left folded. */
  onChip: Map<string, string>;
}

/**
 * Where each of a path's devices is drawn when parts of the page are
 * folded: itself, behind a fan the zoom folded (to be opened), or on the
 * chip of a fold made by hand.
 *
 * `nodes` and `edges` are the page as drawn before any folding, the same
 * the canvas folds from.
 */
export function foldsFor(hopIds: Iterable<string>, nodes: TopoNode[], edges: TopoEdge[], fold: FoldState): HopFolds {
  const manual = new Set(fold.manual);
  const auto = fold.auto.filter((id) => !manual.has(id));
  const folded = new Set(fold.folded);
  const open = new Set<string>();
  const onChip = new Map<string, string>();
  const byId = new Map(nodes.map((n) => [n.id, n]));
  // Fans are worked out on the page with its groups and sites folded, as
  // the canvas does, so a folded site's box can itself be behind a fan.
  const view = folded.size > 0 ? collapseView(nodes, edges, folded) : { nodes, edges };
  const folder = manual.size + auto.length > 0 ? branchFolder(view.nodes, view.edges) : null;
  const hides = new Map<string, Set<string>>();
  const hidden = (holder: string) => {
    let set = hides.get(holder);
    if (!set) hides.set(holder, (set = folder ? folder(holder) : new Set()));
    return set;
  };

  for (const id of new Set(hopIds)) {
    const node = byId.get(id);
    if (!node) continue;
    const key = foldKeyOf(node, folded);
    let drawnAs = key ? `${COLLAPSED_PREFIX}${key}` : id;
    const byHand = [...manual].filter((h) => hidden(h).has(drawnAs));
    // Behind a fold made by hand it is drawn on the outermost one's chip,
    // the one no other such fold hides.
    if (byHand.length > 0) drawnAs = byHand.find((h) => !byHand.some((o) => o !== h && hidden(o).has(h))) ?? byHand[0]!;
    // Only the zoom's folds over what is then drawn are opened: one that
    // would bring back nothing but more folds is left alone.
    for (const h of auto) if (hidden(h).has(drawnAs)) open.add(h);
    if (drawnAs !== id) onChip.set(id, drawnAs);
  }
  return { open: [...open], onChip };
}
