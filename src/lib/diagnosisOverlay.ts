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
 *   name), then by an address it holds, then, where one of the two names
 *   has no domain, by the name without it. Case is ignored.
 * - Between two hops the link is the one whose port labels are the ports
 *   the packet left and entered by, so of two parallel cables the right one
 *   is marked. Failing that, any link between the two devices; failing
 *   that, a gap: the network uses a link the drawing does not have.
 * - A hop drawn on no device of the page is listed, never guessed at, and
 *   the devices either side of it are joined across it.
 *
 * Pure: nothing here reads the store or changes the document.
 * `overlaySvg` draws a report as static SVG for an exported drawing.
 */
import { branchFolder } from './collapseBranch';
import { isShape, standsForDevice } from './deviceKind';
import { COLLAPSED_PREFIX, collapseView, foldKeyOf } from './collapse';
import { topCause } from './diagnose';
import { identity } from './topology';
import { flattenPath, pointAtFraction } from './pathMeasure';
import { t } from '../i18n';
import { canvasPalette, sheetFor, statusColors, type Ground } from '../theme';
import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';
import type { DiagnoseFinding, DiagnoseHop, DiagnoseReport, DiagnoseSeverity } from './ipc';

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

/** A host name with its domain: words of letters, digits, hyphens and
 *  underscores joined by dots, with no space anywhere. */
const DOMAIN_NAME = /^[a-z0-9_-]+(\.[a-z0-9_-]+)+$/i;

/** A name cut to its host: a name with a domain gives the part before the
 *  domain and `domain` true, a name with no dot gives itself. An address, a
 *  MAC, or a label with a dot among its words (`Floor 1.2 IDF`) is never
 *  cut, and gives null. */
function hostPart(name: string): { host: string; domain: boolean } | null {
  const text = lower(name);
  if (!text) return null;
  if (!text.includes('.')) return { host: text, domain: false };
  if (!DOMAIN_NAME.test(text)) return null;
  // `identity` keys an address on the whole address and keeps a MAC whole.
  const key = identity(text, '');
  if (!key.startsWith('n:') || key.length <= 2 || key.includes('.')) return null;
  return { host: key.slice(2), domain: true };
}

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
 * address for a shortened name. A name is shortened only to meet one with
 * no domain: `sw1.example.test` finds a device drawn as `sw1` and `sw1`
 * one drawn as `sw1.example.test`, but `core-1.alpha.example` never finds
 * `core-1.bravo.example`, which is another device. Among exact names a
 * device's main one (its hostname, or its label where it has none) comes
 * first, and drawing order breaks the rest. Notes are never devices.
 *
 * A path may be drawn through a cloud or a box, and a report then names it
 * as a hop: a shape is found where no device answers to the name in any of
 * those ways. A section, a callout and a line of text never are.
 */
export function nodeIdsByName(nodes: readonly TopoNode[]): (name: string) => string[] {
  const devices = idsByName(nodes.filter(standsForDevice));
  const drawnThrough = idsByName(nodes.filter((n) => isShape(n) && !standsForDevice(n) && !NO_HOP.has((n.data as DeviceNodeData).deviceType)));
  return (name) => {
    const found = devices(name);
    return found.length > 0 ? found : drawnThrough(name);
  };
}

/** The shapes that are an area or words, which no packet goes through. */
const NO_HOP: ReadonlySet<string> = new Set(['zone', 'callout', 'text']);

function idsByName(nodes: readonly TopoNode[]): (name: string) => string[] {
  const names = new Map<string, Ranked[]>();
  const addresses = new Map<string, Ranked[]>();
  // Hosts by the names they were cut from: those with no domain, for a
  // name looked for with one, and those with one, for a name looked for
  // without.
  const bare = new Map<string, Ranked[]>();
  const withDomain = new Map<string, Ranked[]>();
  const put = (map: Map<string, Ranked[]>, key: string, id: string, rank: number, order: number) => {
    if (!key) return;
    const list = entry(map, key);
    const was = list.find((r) => r.id === id);
    if (!was) list.push({ id, rank, order });
    else if (rank < was.rank) was.rank = rank;
  };
  nodes.forEach((n, order) => {
    const d = n.data as Partial<DeviceNodeData>;
    const hostname = d.hostname?.trim() ?? '';
    const label = d.label?.trim() ?? '';
    const main = hostname || label;
    const other = hostname ? label : '';
    // The hostname a crawl read from the device itself. A neighbour's
    // advertisement puts the platform it reported there, which is no name.
    const read = d.evidence?.hostname;
    const more = [d.dnsName?.trim() ?? '', read && read.source !== 'neighbour-report' ? (read.detail?.trim() ?? '') : ''];
    const ranked: [string, number][] = [[main, 0], [other, 1], ...more.map((m): [string, number] => [m, 2])];
    for (const [name, rank] of ranked) {
      put(names, lower(name), n.id, rank, order);
      const cut = hostPart(name);
      if (cut) put(cut.domain ? withDomain : bare, cut.host, n.id, rank, order);
    }
    for (const a of d.addresses ?? []) put(addresses, bareAddress(a.address), n.id, 0, order);
  });
  const ids = (found: Ranked[] | undefined) => [...(found ?? [])].sort((a, b) => a.rank - b.rank || a.order - b.order).map((r) => r.id);
  return (name: string) => {
    const want = lower(name);
    if (!want) return [];
    const byName = names.get(want);
    if (byName?.length) return ids(byName);
    const byAddress = addresses.get(bareAddress(want));
    if (byAddress?.length) return ids(byAddress);
    const cut = hostPart(want);
    return cut ? ids((cut.domain ? bare : withDomain).get(cut.host)) : [];
  };
}

// ---------------------------------------------------------------------------
// Links between hops

/** How a link between two hops was told: both its port labels are the
 *  ports the packet used (`ports`), one is (`port`), no port said which and
 *  it is a link between the two all the same (`pair`), or its labels name
 *  other ports than the packet used and it is the only link drawn between
 *  two devices the network joins directly (`clash`): the drawing's labels
 *  and the network disagree. */
export type LinkMatch = 'ports' | 'port' | 'pair' | 'clash';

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
 *  a loopback, a tunnel, however the platform writes it (`Vlan20`,
 *  `irb.20`, `Vlanif20`, `tunnel.1`, `st0.1`, `lo0.0`), or the overlay a
 *  bridged hop leaves by towards a far VTEP (`nve → 192.0.2.9`, `Vx1`). A
 *  routed hop names these, and a cable's label seldom does, so where no
 *  label names one it says nothing about which cable it is. */
const LOGICAL_PORT =
  /^(?:(?:vlanif|vlan|vl|vbdif|bvi|bdi|irb|loopback|lo|tunnel|tu|vti|st|gr|lt|ip|null|dialer)[\s.-]?\d|(?:nve|vxlan|vtep|vx)(?![a-z]))/i;

/** A bundle of cables: a port-channel, an aggregated or bundled Ethernet,
 *  a bond, a LAG, a trunk. A line drawn for the bundle may be labelled with
 *  it, but each member cable drawn on its own is labelled with its member
 *  port, so where no label names the bundle it says nothing either. */
const BUNDLE_PORT = /^(port-?channel|po|bundle-ether|be|ae|bond|lag|trk|eth-trunk)[\s.-]?\d/i;

/** Every spelling of an interface type, to one: the long names and the
 *  short ones the platforms and their tables write (`Et1` and `Eth1` and
 *  `Ethernet1`, `Tw1/0/2` and `TwoGigabitEthernet1/0/2`, `BE1` and
 *  `Bundle-Ether1`, `Gig 1/0/2` as a neighbour table abbreviates). Longest
 *  first, so `TenGigabitEthernet` is not read as `Te` and the rest. A
 *  prefix counts only where a number follows, so `ge-0/0/1` and `port1`
 *  stay as they are. */
const PORT_TYPES: [string, string][] = [
  ['fourhundredgige', 'fourhundredgige'],
  ['hundredgigabitethernet', 'hundredgige'],
  ['hundredgige', 'hundredgige'],
  ['fortygigabitethernet', 'fortygige'],
  ['fortygige', 'fortygige'],
  ['twentyfivegigabitethernet', 'twentyfivegige'],
  ['twentyfivegige', 'twentyfivegige'],
  ['tengigabitethernet', 'tengige'],
  ['tengige', 'tengige'],
  ['twogigabitethernet', 'twogige'],
  ['fivegigabitethernet', 'fivegige'],
  ['gigabitethernet', 'gige'],
  ['fastethernet', 'fastethernet'],
  ['ethernet', 'ethernet'],
  ['port-channel', 'port-channel'],
  ['portchannel', 'port-channel'],
  ['bundle-ether', 'bundle-ether'],
  ['management', 'management'],
  ['loopback', 'loopback'],
  ['tunnel', 'tunnel'],
  ['vlan', 'vlan'],
  ['mgmt', 'mgmt'],
  ['gig', 'gige'],
  ['ten', 'tengige'],
  ['fas', 'fastethernet'],
  ['twe', 'twentyfivegige'],
  ['eth', 'ethernet'],
  ['hu', 'hundredgige'],
  ['fo', 'fortygige'],
  ['tw', 'twogige'],
  ['te', 'tengige'],
  ['fi', 'fivegige'],
  ['gi', 'gige'],
  ['ge', 'gige'],
  ['fa', 'fastethernet'],
  ['et', 'ethernet'],
  ['po', 'port-channel'],
  ['be', 'bundle-ether'],
  ['lo', 'loopback'],
  ['tu', 'tunnel'],
  ['vl', 'vlan'],
  ['ma', 'management'],
];

/** One key for every spelling of a port. */
function portKey(port: string): string {
  const text = port.trim().toLowerCase();
  for (const [prefix, type] of PORT_TYPES) {
    if (!text.startsWith(prefix)) continue;
    const rest = text.slice(prefix.length);
    if (/^\s*\d/.test(rest)) return `${type}${rest.replace(/\s+/g, '')}`;
  }
  return text.replace(/\s+/g, '');
}

/** The same port without a subinterface or unit: `gi0/0.10` is on
 *  `gi0/0`, Junos's `ge-0/0/1.0` on `ge-0/0/1`. */
const baseKey = (key: string) => key.replace(/\.\d+$/, '');

/** Whether a link's port label names the hop's port: `hit` where it does,
 *  `clash` where both name a port and they differ, `none` where either
 *  says nothing. A label may list several ports, as a bundle drawn as one
 *  line does, and a note after a port in brackets is not part of it. */
function portSays(label: string | undefined, port: string): 'hit' | 'clash' | 'none' {
  const want = port.trim();
  if (!want) return 'none';
  const parts = (label ?? '')
    .split(/[,;+]/)
    .map((p) => p.replace(/\s*[([].*$/, '').trim())
    .filter(Boolean);
  if (parts.length === 0) return 'none';
  const logical = LOGICAL_PORT.test(want);
  const key = portKey(want);
  for (const p of parts) {
    const has = portKey(p);
    // `vlan.20` and `vlan.30` are two interfaces, not two units of one port.
    if (has === key || (!logical && baseKey(has) === baseKey(key))) return 'hit';
  }
  return logical || BUNDLE_PORT.test(want) ? 'none' : 'clash';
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

/** How a candidate link is ranked, lowest first. Where a label names a
 *  port the packet used, the ports decide: more of them named, then fewer
 *  named wrongly, then the kind of link. Where none does, the kind decides
 *  first, so a management link never wins over a cable for a label being
 *  stale, and fewer ports named wrongly only after it. */
const linkRank = (c: { hits: number; clashes: number; kind: number; order: number }): number[] =>
  c.hits > 0 ? [-c.hits, c.clashes, c.kind, c.order] : [0, c.kind, c.clashes, c.order];

const ranksBefore = (a: number[], b: number[]) => {
  for (let i = 0; i < a.length; i += 1) if (a[i] !== b[i]) return (a[i] ?? 0) < (b[i] ?? 0);
  return false;
};

/** The link the packet takes from `from` to `to`, or null where the page
 *  has no link between them. `across` is true where the packet passes
 *  devices the page does not draw on the way: the ports compared then face
 *  those devices, so a link whose labels name other ports is another cable
 *  between the two, not the way the packet went, and is not taken. */
function linkBetween(
  links: Map<string, { edge: TopoEdge; order: number }[]>,
  from: PathEnd,
  to: PathEnd,
  across: boolean,
): { edgeId: string; forward: boolean; match: LinkMatch } | null {
  const candidates = links.get(pairKey(from.nodeId, to.nodeId));
  if (!candidates) return null;
  let best: { edgeId: string; forward: boolean; hits: number; clashes: number; rank: number[] } | null = null;
  for (const { edge, order } of candidates) {
    const d = (edge.data ?? {}) as Partial<LinkData>;
    const forward = edge.source === from.nodeId;
    const says = [
      portSays(forward ? d.sourcePortLabel : d.targetPortLabel, from.port),
      portSays(forward ? d.targetPortLabel : d.sourcePortLabel, to.port),
    ];
    const hits = says.filter((s) => s === 'hit').length;
    const clashes = says.filter((s) => s === 'clash').length;
    if (across && clashes > 0) continue;
    const rank = linkRank({ hits, clashes, kind: kindRank(d), order });
    if (!best || ranksBefore(rank, best.rank)) best = { edgeId: edge.id, forward, hits, clashes, rank };
  }
  if (!best) return null;
  const match: LinkMatch = best.hits === 2 ? 'ports' : best.hits === 1 ? 'port' : best.clashes > 0 ? 'clash' : 'pair';
  return { edgeId: best.edgeId, forward: best.forward, match };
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
  const names = leg.hops.map((h) => lower(h.device));
  const named = leg.hops.map((h) => idsOf(h.device));
  const hopNodes: (string | null)[] = [];
  let before: string | null = null;
  for (let i = 0; i < leg.hops.length; i += 1) {
    // Two hops in a row with one name are two hops on one box, whichever
    // of several devices of that name it is.
    if (i > 0 && names[i] && names[i] === names[i - 1]) {
      hopNodes.push(hopNodes[i - 1] ?? null);
      continue;
    }
    // The device after it is the next one of another name that is drawn.
    let after: string[] = [];
    for (let j = i + 1; j < leg.hops.length; j += 1) {
      if (names[j] === names[i] || (named[j]?.length ?? 0) === 0) continue;
      after = named[j]!;
      break;
    }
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
      const link = linkBetween(links, from, to, via.length > 0);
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
   *  it: the nearest device holding a folded fan over it, or a folded
   *  group's or site's box. What was folded by hand is left folded, and so
   *  is a fan the zoom folded under it, which would show only that fold. */
  onChip: Map<string, string>;
}

/**
 * Where each of a path's devices is drawn when parts of the page are
 * folded: itself, behind a fan the zoom folded (to be opened), or on the
 * chip of a fold that stays folded because a fold made by hand is over it.
 *
 * This follows the canvas's own rule: every folded holder's branch is left
 * undrawn except the folded holders themselves, which are always drawn,
 * each with its chip. So a folded holder is drawn as itself, wherever it
 * is, and a hop folded away under several holders is on the chip of the
 * innermost of them, the one whose branch holds none of the others.
 *
 * `nodes` and `edges` are the page as drawn before any folding, the same
 * the canvas folds from.
 */
export function foldsFor(hopIds: Iterable<string>, nodes: TopoNode[], edges: TopoEdge[], fold: FoldState): HopFolds {
  const manual = new Set(fold.manual);
  const folded = new Set(fold.folded);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  // Fans are worked out on the page with its groups and sites folded, as
  // the canvas does, so a folded site's box can itself be behind a fan.
  const view = folded.size > 0 ? collapseView(nodes, edges, folded) : { nodes, edges };
  const holders = new Set([...manual, ...fold.auto]);
  const folder = holders.size > 0 ? branchFolder(view.nodes, view.edges) : null;
  const hides = new Map<string, Set<string>>();
  const hidden = (holder: string) => {
    let set = hides.get(holder);
    if (!set) hides.set(holder, (set = folder ? folder(holder) : new Set()));
    return set;
  };
  /** The folded holders that leave `drawnAs` undrawn; none for a holder,
   *  which is drawn whatever folds it. */
  const hidersOf = (drawnAs: string) => (holders.has(drawnAs) ? [] : [...holders].filter((h) => hidden(h).has(drawnAs)));

  // Each hop as the page draws it before fans: itself, or the box of the
  // group or site folded over it.
  const targets: [string, string][] = [];
  for (const id of new Set(hopIds)) {
    const node = byId.get(id);
    if (!node) continue;
    const key = foldKeyOf(node, folded);
    targets.push([id, key ? `${COLLAPSED_PREFIX}${key}` : id]);
  }

  // Open the zoom's folds over a hop that nothing folded by hand hides,
  // until there is nothing more to open. One that would bring back nothing
  // but a fold made by hand is left alone: the hop is then on the nearer
  // chip.
  const open = new Set<string>();
  for (let changed = true; changed; ) {
    changed = false;
    for (const [, drawnAs] of targets) {
      const hiders = hidersOf(drawnAs);
      if (hiders.length === 0 || hiders.some((h) => manual.has(h))) continue;
      for (const h of hiders) {
        holders.delete(h);
        open.add(h);
      }
      changed = true;
    }
  }

  const onChip = new Map<string, string>();
  for (const [id, drawnAs] of targets) {
    const hiders = hidersOf(drawnAs);
    const innermost = hiders.find((h) => !hiders.some((o) => o !== h && hidden(h).has(o))) ?? hiders[0];
    const chip = innermost ?? drawnAs;
    if (chip !== id) onChip.set(id, chip);
  }
  return { open: [...open], onChip };
}

// ---------------------------------------------------------------------------
// A path report on the map

/** How a hop came out: passed cleanly, passed but not cleanly (port
 *  errors, a warning on a check, a fault in a forwarding layer), the hop
 *  the path breaks at, or past the break and so never reached. */
export type HopState = 'ok' | 'degraded' | 'break' | 'unreached';

/** One leg of a report, with the hop it breaks at. */
export interface ReportLeg {
  hops: DiagnoseHop[];
  firstBreak: number | null;
}

/** Every leg a path report gives: its `legs` where it has them, else its
 *  one path, as a report stored by an older build gives it. */
export function legsOf(report: Pick<DiagnoseReport, 'path'>): ReportLeg[] {
  const path = report.path;
  if (!path) return [];
  if (path.legs && path.legs.length > 0) return path.legs.map((l) => ({ hops: l.hops, firstBreak: l.firstBreak ?? null }));
  return [{ hops: path.hops, firstBreak: path.firstBreak ?? null }];
}

/** The hop's state on its leg. A hop is degraded where any check passed
 *  with a warning or a forwarding-layer fault was found on it; only the
 *  engine's own break is a break, so its verdicts are drawn unchanged. */
export function hopState(hop: DiagnoseHop, index: number, firstBreak: number | null): HopState {
  if (firstBreak !== null && index === firstBreak) return 'break';
  if (firstBreak !== null && index > firstBreak) return 'unreached';
  if (hop.checks.some((c) => c.ok && c.warn) || (hop.faults?.length ?? 0) > 0) return 'degraded';
  return 'ok';
}

/** A hop as the map marks it. */
export interface OverlayHop {
  leg: number;
  hop: number;
  nodeId: string;
  state: HopState;
}

/** A step between two drawn hops as the map draws it. */
export type OverlayStep = PathStep & {
  leg: number;
  /** The packet got this far: no break before the hop it arrives at. */
  reached: boolean;
};

export interface PathOverlay {
  legs: LegOnPage[];
  /** One mark per drawn device: the first leg and hop that meets it, and
   *  the worst state any hop on it came out in. */
  hops: OverlayHop[];
  steps: OverlayStep[];
  /** The device the first leg breaks at, where it is drawn. */
  breakNode: string | null;
  nodeIds: string[];
  edgeIds: string[];
}

const STATE_RANK: Record<HopState, number> = { ok: 0, unreached: 1, degraded: 2, break: 3 };

/** A path report on a page: the marks for each drawn hop, and each step
 *  between them with whether the packet got that far. */
export function pathOverlay(page: Pick<ProjectPage, 'nodes' | 'edges'>, report: Pick<DiagnoseReport, 'path'>): PathOverlay {
  const legs = legsOf(report);
  const placed = pathOnPage(page, legs);
  const byNode = new Map<string, OverlayHop>();
  const steps: OverlayStep[] = [];
  let breakNode: string | null = null;
  placed.legs.forEach((onPage, l) => {
    const leg = legs[l]!;
    onPage.hopNodes.forEach((nodeId, i) => {
      if (nodeId === null) return;
      const state = hopState(leg.hops[i]!, i, leg.firstBreak);
      if (state === 'break' && l === 0) breakNode = nodeId;
      const was = byNode.get(nodeId);
      if (!was) byNode.set(nodeId, { leg: l, hop: i, nodeId, state });
      else if (STATE_RANK[state] > STATE_RANK[was.state]) byNode.set(nodeId, { ...was, state, leg: l, hop: i });
    });
    for (const s of onPage.steps) steps.push({ ...s, leg: l, reached: leg.firstBreak === null || s.to.hop <= leg.firstBreak });
  });
  return { legs: placed.legs, hops: [...byNode.values()], steps, breakNode, nodeIds: placed.nodeIds, edgeIds: placed.edgeIds };
}

/** The device a hop of a path report is drawn as on a page: the one the map
 *  marks for it, chosen among several of one name by the hops either side,
 *  or null where the page does not draw it. */
export function hopNodeOnPage(page: Pick<ProjectPage, 'nodes' | 'edges'>, report: Pick<DiagnoseReport, 'path'>, leg: number, hop: number): string | null {
  return pathOnPage(page, legsOf(report)).legs[leg]?.hopNodes[hop] ?? null;
}

/** A drawn hop as its badge stands: `at` is the box it is drawn on. */
export type BadgeHop = OverlayHop & { at: string };

/**
 * One badge per box drawn. Hops folded behind one chip are drawn on that
 * chip, and badges for each would be stacked on one point with the last
 * on top; they are one badge instead, for the worst state among them and
 * the first hop in that state, so a break folded away still shows as the
 * break.
 */
export function badgeHops(hops: readonly OverlayHop[], drawnAs: (nodeId: string) => string): BadgeHop[] {
  const byBox = new Map<string, BadgeHop>();
  for (const h of hops) {
    const at = drawnAs(h.nodeId);
    const was = byBox.get(at);
    if (!was || STATE_RANK[h.state] > STATE_RANK[was.state]) byBox.set(at, { ...h, at });
  }
  return [...byBox.values()];
}

// ---------------------------------------------------------------------------
// A hop's evidence

export type CheckVerdict = 'ok' | 'warn' | 'fail';

export interface HopCheckEvidence {
  verdict: CheckVerdict;
  what: string;
  detail: string;
  /** The command as sent; null where the report does not record it. */
  command: string | null;
  /** When it was answered; null where the report does not record it. */
  askedMs: number | null;
  /** Answered in the collection run the path was modeled over, not in this
   *  diagnosis. */
  collected: boolean;
  /** The finding the check is, where it is one. */
  finding: DiagnoseFinding | null;
}

/** One parsed row a hop's checks read. */
export interface HopRow {
  table: string;
  row: Record<string, string>;
}

export interface HopEvidence {
  device: string;
  inPort: string;
  outPort: string;
  state: HopState;
  checks: HopCheckEvidence[];
  /** The redacted lines of the findings the checks are. */
  evidence: string[];
  /** The rows the checks read: the in and out ports' interface, counters
   *  and switchport rows, and the route entry. */
  rows: HopRow[];
  /** The device's other findings, its forwarding-layer faults first. */
  others: DiagnoseFinding[];
}

/** The tables a hop's port checks read. */
const PORT_TABLES = ['interfaces', 'counters', 'switchport'];
/** A table holding a route entry: the route to the destination, the
 *  default route, a routing table. */
const ROUTE_TABLE = /route/i;

/** A device's tables, by its name whatever the case. */
function tablesOf(report: Pick<DiagnoseReport, 'tables'>, device: string): Record<string, Record<string, string>[]> {
  const all = report.tables ?? {};
  if (all[device]) return all[device]!;
  const want = lower(device);
  for (const [name, t] of Object.entries(all)) if (lower(name) === want) return t;
  return {};
}

/** The rows of `table` about `port`, by the `port` or `interface` field. */
function rowsAbout(rows: readonly Record<string, string>[], port: string): Record<string, string>[] {
  const want = portKey(port);
  return rows.filter((r) => {
    const p = r.port ?? r.interface ?? '';
    return p !== '' && portKey(p) === want;
  });
}

const FORWARDING = new Set(['l1', 'l2', 'l3', 'firewall']);

/**
 * What a hop of a path report rests on: each check with its verdict, what
 * it checked and the command and time it was read from; the evidence lines
 * of the findings among them; the parsed rows they read; and the device's
 * other findings. Null where the report has no such hop.
 */
export function hopEvidence(report: Pick<DiagnoseReport, 'path' | 'findings' | 'tables'>, leg: number, hop: number): HopEvidence | null {
  const l = legsOf(report)[leg];
  const h = l?.hops[hop];
  if (!l || !h) return null;
  const byId = new Map(report.findings.map((f) => [f.id, f]));
  const checks = h.checks.map((c): HopCheckEvidence => {
    const finding = c.finding ? (byId.get(c.finding) ?? null) : null;
    return {
      verdict: !c.ok ? 'fail' : c.warn ? 'warn' : 'ok',
      what: c.what,
      detail: c.detail,
      command: c.command ? c.command : finding?.command ? finding.command : null,
      askedMs: c.askedMs && c.askedMs > 0 ? c.askedMs : finding?.askedMs && finding.askedMs > 0 ? finding.askedMs : null,
      collected: !!c.collected,
      finding,
    };
  });
  const evidence = checks.flatMap((c) => c.finding?.evidence ?? []);
  const tables = tablesOf(report, h.device);
  const rows: HopRow[] = [];
  for (const table of PORT_TABLES) {
    const list = tables[table] ?? [];
    for (const port of [h.inPort, h.outPort]) {
      if (!port) continue;
      for (const row of rowsAbout(list, port)) if (!rows.some((r) => r.row === row)) rows.push({ table, row });
    }
  }
  for (const [table, list] of Object.entries(tables)) if (ROUTE_TABLE.test(table)) for (const row of list) rows.push({ table, row });
  const cited = new Set(checks.map((c) => c.finding?.id).filter(Boolean));
  const device = lower(h.device);
  const faults = new Set(h.faults ?? []);
  const others = report.findings
    .filter((f) => lower(f.device) === device && !cited.has(f.id))
    .sort((a, b) => Number(faults.has(b.id) || FORWARDING.has(b.layer)) - Number(faults.has(a.id) || FORWARDING.has(a.layer)));
  return { device: h.device, inPort: h.inPort, outPort: h.outPort, state: hopState(h, hop, l.firstBreak), checks, evidence, rows, others };
}

// ---------------------------------------------------------------------------
// Every other report on the map

const SEVERITY_RANK: Record<DiagnoseSeverity, number> = { info: 0, warning: 1, critical: 2 };

/** The fields a finding names its port by, most specific first. */
const PORT_FIELDS = ['interface', 'port', 'local_port', 'local_interface', 'member'];

/** The port a finding is about, where its fields name one. */
export function findingPort(f: Pick<DiagnoseFinding, 'fields'>): string {
  for (const k of PORT_FIELDS) {
    const v = f.fields?.[k]?.trim();
    if (v) return v;
  }
  return '';
}

/** The link drawn at `nodeId`'s `port`: one whose label at that end names
 *  the port. Null where none does, or where the port is a logical one no
 *  cable is labelled with. */
export function linkAtPort(edges: readonly TopoEdge[], nodeId: string, port: string): string | null {
  if (!port.trim()) return null;
  for (const e of edges) {
    if (e.source === e.target) continue;
    const d = (e.data ?? {}) as Partial<LinkData>;
    if (d.kind === 'leader') continue;
    if (e.source === nodeId && portSays(d.sourcePortLabel, port) === 'hit') return e.id;
    if (e.target === nodeId && portSays(d.targetPortLabel, port) === 'hit') return e.id;
  }
  return null;
}

export interface DeviceMark {
  nodeId: string;
  severity: DiagnoseSeverity;
  /** Its findings, worst first. */
  findings: string[];
}

export interface LinkMark {
  edgeId: string;
  severity: DiagnoseSeverity;
  findings: string[];
}

export interface FindingMarks {
  devices: DeviceMark[];
  links: LinkMark[];
  /** Devices the run did not reach or could not check at all. */
  notChecked: string[];
  /** Where the most likely cause is drawn: its first finding's link or
   *  device. */
  cause: { nodeId: string | null; edgeId: string | null; findingId: string } | null;
  /** Every device marked in any way. */
  nodeIds: string[];
}

/**
 * The links a fold of parallel links must not hide: those selected, and
 * those a shown diagnosis draws on (its path's links, or the links its
 * findings are about). The canvas and every picture export open the folds
 * these are in, so both draw the same thing.
 */
export function foldOpening(
  page: Pick<ProjectPage, 'nodes' | 'edges'>,
  report: Pick<DiagnoseReport, 'path' | 'findings' | 'causes' | 'devices' | 'notChecked'> | null | undefined,
): Set<string> {
  const out = new Set<string>();
  for (const e of page.edges) if (e.selected) out.add(e.id);
  if (report) {
    const ids = report.path ? pathOverlay(page, report).edgeIds : findingMarks(report, page).links.map((l) => l.edgeId);
    for (const id of ids) out.add(id);
  }
  return out;
}

/**
 * A report's findings on a page: each finding about a port on the link
 * drawn there, else on its device, which is ringed for its worst finding;
 * the devices not reached or not checked; and where the top cause is.
 */
export function findingMarks(report: Pick<DiagnoseReport, 'findings' | 'causes' | 'devices' | 'notChecked'>, page: Pick<ProjectPage, 'nodes' | 'edges'>): FindingMarks {
  const idsOf = nodeIdsByName(page.nodes);
  const devices = new Map<string, DeviceMark>();
  const links = new Map<string, LinkMark>();
  const placedAt = new Map<string, { nodeId: string | null; edgeId: string | null }>();
  const worst = [...report.findings].sort((a, b) => SEVERITY_RANK[b.severity] - SEVERITY_RANK[a.severity]);
  for (const f of worst) {
    const nodeId = idsOf(f.device)[0];
    if (!nodeId) continue;
    const edgeId = linkAtPort(page.edges, nodeId, findingPort(f));
    if (edgeId) {
      const m = links.get(edgeId);
      if (m) m.findings.push(f.id);
      else links.set(edgeId, { edgeId, severity: f.severity, findings: [f.id] });
      placedAt.set(f.id, { nodeId: null, edgeId });
    } else {
      const m = devices.get(nodeId);
      if (m) m.findings.push(f.id);
      else devices.set(nodeId, { nodeId, severity: f.severity, findings: [f.id] });
      placedAt.set(f.id, { nodeId, edgeId: null });
    }
  }
  const unchecked = new Set<string>();
  const notChecked = (name: string) => {
    const id = idsOf(name)[0];
    if (id) unchecked.add(id);
  };
  for (const d of report.devices) if (!d.reached) notChecked(d.name);
  for (const n of report.notChecked) if (n.check === '*') notChecked(n.device);
  const top = topCause(report);
  const anchor = top?.findings.find((id) => placedAt.has(id));
  const cause = top && anchor ? { ...placedAt.get(anchor)!, findingId: anchor } : null;
  const nodeIds = new Set<string>([...devices.keys(), ...unchecked]);
  for (const id of links.keys()) {
    const e = page.edges.find((x) => x.id === id);
    if (e) {
      nodeIds.add(e.source);
      nodeIds.add(e.target);
    }
  }
  return { devices: [...devices.values()], links: [...links.values()], notChecked: [...unchecked], cause, nodeIds: [...nodeIds] };
}

/** The devices a report is about, as legs `pagesFor` can place: a path's
 *  legs, or the devices of its findings, the top cause's first. */
export function reportLegs(report: Pick<DiagnoseReport, 'path' | 'findings' | 'causes' | 'devices'>): { legs: DiagnosisLeg[]; firstBreak: number | null } {
  if (report.path) {
    const legs = legsOf(report);
    return { legs, firstBreak: legs[0]?.firstBreak ?? null };
  }
  const anchor = report.causes[0]?.findings[0];
  const first = report.findings.find((f) => f.id === anchor)?.device;
  const names = [...new Set([...(first ? [first] : []), ...report.findings.map((f) => f.device), ...report.devices.map((d) => d.name)])];
  return { legs: [{ hops: names.map((device) => ({ device, inPort: '', outPort: '' })) }], firstBreak: first ? 0 : null };
}

// ---------------------------------------------------------------------------
// The overlay in an exported drawing

/** A device's box in the drawing's coordinates. */
export interface OverlayBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Where the export draws things: each device's box and each link's path,
 *  from the same layout the drawing's own links are written with. */
export interface OverlayGeometry {
  box: (nodeId: string) => OverlayBox | undefined;
  link: (edgeId: string) => string | null;
}

/** The colours the overlay is drawn in on one ground. */
export interface OverlayColours {
  path: string;
  degraded: string;
  break: string;
  warning: string;
  info: string;
  unreached: string;
  /** The sheet, for the knock-out behind marks and text. */
  paper: string;
  ink: string;
}

/** What an exported overlay is: its markup, and the devices and links it is
 *  about, which the drawing keeps at full strength while it fades the rest. */
export interface OverlayMarkup {
  svg: string;
  nodeIds: string[];
  edgeIds: string[];
}

/** Text from a report as SVG character data: every character that could
 *  start markup or end an attribute is written as an entity, so a device's
 *  name is shown as written and never read. */
function quoted(text: string): string {
  return String(text).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c] ?? c);
}

const n2 = (n: number) => String(Math.round(n * 100) / 100);

/** A point and direction half-way along a path, as the arrow on the map. */
function arrowOn(d: string, forward: boolean): string {
  const pts = flattenPath(d);
  if (pts.length < 4) return '';
  const a = pointAtFraction(d, 0.48);
  const b = pointAtFraction(d, 0.52);
  if (!a || !b || (a.x === b.x && a.y === b.y)) return '';
  const deg = (Math.atan2(b.y - a.y, b.x - a.x) * 180) / Math.PI + (forward ? 0 : 180);
  return `translate(${n2((a.x + b.x) / 2)},${n2((a.y + b.y) / 2)}) rotate(${n2(deg)})`;
}

const straight = (a: OverlayBox, b: OverlayBox) => `M${n2(a.x + a.w / 2)},${n2(a.y + a.h / 2)}L${n2(b.x + b.w / 2)},${n2(b.y + b.h / 2)}`;

/** A round badge with a short mark in it, centred on (x, y). */
function badge(x: number, y: number, mark: string, fill: string, text: string, ring: string, shape: 'circle' | 'diamond' | 'square' = 'circle', attrs = ''): string {
  const body =
    shape === 'circle'
      ? `<circle cx="${n2(x)}" cy="${n2(y)}" r="12" fill="${fill}" stroke="${ring}" stroke-width="2"/>`
      : shape === 'diamond'
        ? `<rect x="${n2(x - 9)}" y="${n2(y - 9)}" width="18" height="18" rx="2" fill="${fill}" stroke="${ring}" stroke-width="2" transform="rotate(45 ${n2(x)} ${n2(y)})"/>`
        : `<rect x="${n2(x - 12)}" y="${n2(y - 12)}" width="24" height="24" rx="2" fill="${fill}" stroke="${ring}" stroke-width="2"/>`;
  return `<g class="cv-diag-badge"${attrs}>${body}<text x="${n2(x)}" y="${n2(y + 4.5)}" text-anchor="middle" font-size="13" font-weight="700" fill="${text}">${quoted(mark)}</text></g>`;
}

/**
 * A report drawn on a page as static SVG, for an exported picture or a PDF:
 * the same marks the map draws, at the drawing's own scale, with nothing to
 * press and nothing moving. A path report draws each leg over the links it
 * takes with an arrow the way the packet travels, the links past the break
 * in the unreached pattern, gaps as labelled ghosts, the break ringed and
 * badged and degraded hops by their diamond; any other report rings each
 * device for its worst finding, bands the link a finding is on, circles
 * what was not checked and badges the top cause. Nothing from the report is
 * written except as quoted text.
 */
export function overlaySvg(
  report: Pick<DiagnoseReport, 'id' | 'path' | 'findings' | 'causes' | 'devices' | 'notChecked'>,
  page: Pick<ProjectPage, 'nodes' | 'edges'>,
  geometry: OverlayGeometry,
  colours: OverlayColours,
): OverlayMarkup {
  const lines: string[] = [];
  const marks: string[] = [];
  const pad = 8;
  const linkOrStraight = (edgeId: string | null, from: string, to: string) => {
    const d = edgeId ? geometry.link(edgeId) : null;
    if (d) return d;
    const a = geometry.box(from);
    const b = geometry.box(to);
    return a && b ? straight(a, b) : null;
  };
  let nodeIds: string[];
  let edgeIds: string[];
  if (report.path) {
    const drawn = pathOverlay(page, report);
    nodeIds = drawn.nodeIds;
    edgeIds = drawn.edgeIds;
    for (const s of drawn.steps) {
      const d = linkOrStraight(s.kind === 'link' ? s.edgeId : null, s.from.nodeId, s.to.nodeId);
      if (!d) continue;
      if (s.kind === 'link') {
        const colour = s.reached ? colours.path : colours.unreached;
        const arrow = arrowOn(d, s.forward);
        lines.push(
          `<g class="cv-diag-step" data-edge="${quoted(s.edgeId)}" data-leg="${s.leg}" data-reached="${s.reached}">` +
            `<path d="${d}" fill="none" stroke="${colour}" stroke-width="${s.reached ? 7 : 4}" stroke-linecap="round" stroke-linejoin="round" stroke-opacity="${s.reached ? 0.6 : 0.9}"${s.reached ? '' : ` stroke-dasharray="3 3 3 9"`}/>` +
            (arrow ? `<path d="M-7,-6 L7,0 L-7,6 Z" fill="${colour}" stroke="${colours.paper}" stroke-width="1" transform="${arrow}"/>` : '') +
            `</g>`,
        );
      } else {
        const mid = pointAtFraction(d, 0.5);
        lines.push(
          `<g class="cv-diag-gap" data-leg="${s.leg}">` +
            `<path d="${d}" fill="none" stroke="${colours.path}" stroke-width="3" stroke-opacity="0.85" stroke-dasharray="14 4 2 4 2 4"/>` +
            (mid
              ? `<text x="${n2(mid.x)}" y="${n2(mid.y - 8)}" text-anchor="middle" font-size="11" font-weight="600" fill="${colours.path}" stroke="${colours.paper}" stroke-width="3" paint-order="stroke">${quoted(t('diagnose.map.notOnDiagram'))}</text>`
              : '') +
            `</g>`,
        );
      }
    }
    for (const h of drawn.hops) {
      const b = geometry.box(h.nodeId);
      if (!b) continue;
      if (h.state === 'break' || h.state === 'degraded') {
        const w = b.w + pad * 2;
        const hgt = b.h + pad * 2;
        lines.push(
          h.state === 'break'
            ? `<rect class="cv-diag-ring" data-node="${quoted(h.nodeId)}" x="${n2(b.x - pad)}" y="${n2(b.y - pad)}" width="${n2(w)}" height="${n2(hgt)}" rx="${n2(Math.min(w, hgt) / 2)}" fill="none" stroke="${colours.break}" stroke-width="4"/>`
            : `<rect class="cv-diag-ring" data-node="${quoted(h.nodeId)}" x="${n2(b.x - pad)}" y="${n2(b.y - pad)}" width="${n2(w)}" height="${n2(hgt)}" rx="4" fill="none" stroke="${colours.degraded}" stroke-width="3" stroke-dasharray="8 4"/>`,
        );
      }
      const x = b.x + b.w;
      const y = b.y;
      const attrs = ` data-node="${quoted(h.nodeId)}" data-state="${h.state}"`;
      if (h.state === 'break') marks.push(badge(x, y, '!', colours.break, '#ffffff', colours.paper, 'square', attrs));
      else if (h.state === 'degraded') marks.push(badge(x, y, String(h.hop + 1), colours.degraded, '#0b0e12', colours.paper, 'diamond', attrs));
      else if (h.state === 'unreached') marks.push(badge(x, y, String(h.hop + 1), colours.paper, colours.ink, colours.unreached, 'circle', attrs));
      else marks.push(badge(x, y, String(h.hop + 1), colours.path, '#0b0e12', colours.paper, 'circle', attrs));
    }
  } else {
    const fm = findingMarks(report, page);
    nodeIds = fm.nodeIds;
    edgeIds = fm.links.map((l) => l.edgeId);
    const tone = (s: DiagnoseSeverity) => (s === 'critical' ? colours.break : s === 'warning' ? colours.warning : colours.info);
    const dash = (s: DiagnoseSeverity, warn: string, info: string) => (s === 'critical' ? '' : ` stroke-dasharray="${s === 'warning' ? warn : info}"`);
    const glyph = (s: DiagnoseSeverity) => (s === 'critical' ? '!!' : s === 'warning' ? '!' : 'i');
    const edgesById = new Map(page.edges.map((e) => [e.id, e]));
    const mids = new Map<string, { x: number; y: number }>();
    for (const m of fm.links) {
      const e = edgesById.get(m.edgeId);
      if (!e) continue;
      const d = linkOrStraight(m.edgeId, e.source, e.target);
      if (!d) continue;
      lines.push(`<path class="cv-diag-linkmark" data-edge="${quoted(m.edgeId)}" data-severity="${m.severity}" d="${d}" fill="none" stroke="${tone(m.severity)}" stroke-width="9" stroke-linecap="round" stroke-opacity="0.55"${dash(m.severity, '10 5', '2 6')}/>`);
      const mid = pointAtFraction(d, 0.5);
      if (mid) {
        mids.set(m.edgeId, mid);
        marks.push(badge(mid.x, mid.y, glyph(m.severity), tone(m.severity), m.severity === 'critical' ? '#ffffff' : '#0b0e12', colours.paper, m.severity === 'critical' ? 'square' : 'circle', ` data-edge="${quoted(m.edgeId)}" data-severity="${m.severity}"`));
      }
    }
    for (const m of fm.devices) {
      const b = geometry.box(m.nodeId);
      if (!b) continue;
      const ring = (p: number, rx: number) => `<rect x="${n2(b.x - p)}" y="${n2(b.y - p)}" width="${n2(b.w + p * 2)}" height="${n2(b.h + p * 2)}" rx="${rx}" fill="none" stroke="${tone(m.severity)}" stroke-width="2.5"${dash(m.severity, '8 4', '2 4')}/>`;
      lines.push(`<g class="cv-diag-device" data-node="${quoted(m.nodeId)}" data-severity="${m.severity}">${ring(pad, 6)}${m.severity === 'critical' ? ring(pad * 1.6, 8) : ''}</g>`);
      marks.push(badge(b.x + b.w, b.y, glyph(m.severity), tone(m.severity), m.severity === 'critical' ? '#ffffff' : '#0b0e12', colours.paper, m.severity === 'critical' ? 'square' : 'circle', ` data-node="${quoted(m.nodeId)}" data-severity="${m.severity}"`));
    }
    for (const id of fm.notChecked) {
      const b = geometry.box(id);
      if (!b) continue;
      const r = Math.max(b.w, b.h) / 2 + 10;
      lines.push(`<circle class="cv-diag-unchecked" data-node="${quoted(id)}" cx="${n2(b.x + b.w / 2)}" cy="${n2(b.y + b.h / 2)}" r="${n2(r)}" fill="none" stroke="${colours.info}" stroke-width="2" stroke-dasharray="1 5" stroke-linecap="round"/>`);
      const label = t('diagnose.map.notChecked');
      marks.push(`<text class="cv-diag-unchecked-label" data-node="${quoted(id)}" x="${n2(b.x + b.w / 2)}" y="${n2(b.y + b.h + 16)}" text-anchor="middle" font-size="11" fill="${colours.ink}" stroke="${colours.paper}" stroke-width="3" paint-order="stroke">${quoted(label)}</text>`);
    }
    if (fm.cause) {
      const c = fm.cause;
      let at: { x: number; y: number } | null = null;
      if (c.nodeId) {
        const b = geometry.box(c.nodeId);
        if (b) at = { x: b.x, y: b.y };
      } else if (c.edgeId) {
        const m = mids.get(c.edgeId);
        if (m) at = { x: m.x - 24, y: m.y };
      }
      if (at) marks.push(badge(at.x, at.y, '1', colours.ink, colours.paper, colours.paper, 'square', ` data-region="diagnosis-cause"`));
    }
  }
  if (lines.length === 0 && marks.length === 0) return { svg: '', nodeIds, edgeIds };
  return {
    svg: `<g class="cv-diag" data-run="${quoted(report.id)}" data-kind="${report.path ? 'path' : 'findings'}" font-family="ui-sans-serif, Segoe UI, sans-serif">${lines.join('')}${marks.join('')}</g>`,
    nodeIds,
    edgeIds,
  };
}

/** The overlay's colours on a ground: the map's own. */
export function overlayColours(ground: Ground): OverlayColours {
  const palette = canvasPalette(ground);
  const status = statusColors(ground);
  const sheet = sheetFor(ground);
  return {
    path: palette.pathTrace,
    degraded: palette.pathDegraded,
    break: status.down,
    warning: status.warning,
    info: status.unknown,
    unreached: palette.linkNeutral,
    paper: sheet.paper,
    ink: sheet.ink,
  };
}
