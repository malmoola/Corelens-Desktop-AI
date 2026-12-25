/**
 * A device's CDP and LLDP neighbours, listed against the project and drawn
 * onto the page.
 *
 * The reading comes from the backend in one shape, whether the newest
 * collection run held it or the device was asked now. Here each neighbour
 * becomes a row that says where the project already has that device (on
 * this page, on another page, nowhere), and the ticked rows become changes
 * to the page: the devices placed round the one they were read from, each
 * cable a link with the port at each end.
 *
 * Nothing here draws a device its own way. The rows go through
 * `buildTopology` and `reconcile`, the functions a crawl's review uses, so
 * a neighbour is recognised, named, classed and linked by the rules every
 * other discovered device is; what this adds is which rows, and where the
 * new devices go. A neighbour the project holds on another page is drawn
 * here as that device, with what the project knows of it, never as a
 * second device made from the report alone.
 *
 * Pure: a document in, rows or changes out. Applying them is the store's
 * `applyCrawlChanges`, one undo step.
 */
import type { CrawledDevice, DeviceNeighbours, Neighbor } from './ipc';
import { drawnSize } from './layoutFootprint';
import { reconcile, type Change } from './reconcile';
import { chooseHandles } from './routeLinks';
import { shortInterface } from './shortInterface';
import { sshAddress } from './sshLaunch';
import { buildTopology, findDrawnNode, identitiesOfNode, macKey } from './topology';
import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';
import { standsForDevice } from './deviceKind';

/** Where the project already has a neighbour. */
export type NeighbourPlace = 'thisPage' | 'otherPage' | 'nowhere';

export interface NeighbourRow {
  /** Stable for one reading: the row's own ports and name. */
  key: string;
  neighbor: Neighbor;
  localPort: string;
  name: string;
  remotePort: string;
  address: string;
  platform: string;
  protocol: 'cdp' | 'lldp';
  place: NeighbourPlace;
  /** The device it already is, where the project holds it: its node, the
   *  name it is drawn under, and the page it is on. */
  nodeId?: string;
  drawnAs?: string;
  pageName?: string;
  /** This cable is already a link on this page. Nothing is left to add. */
  linked: boolean;
}

const bare = (address: string) => address.trim().split('/')[0]!.trim();

/** The address a device is asked for and looked up by: its primary one, without a prefix length. */
export function addressOf(d: DeviceNodeData): string {
  return bare(sshAddress(d));
}

/** The first address a neighbour gave, its management address where it marked one. */
function neighbourAddress(n: Neighbor): string {
  const list = n.addresses ?? [];
  return (list.find((a) => a.isManagement) ?? list[0])?.ip?.trim() ?? '';
}

function rowKey(n: Neighbor): string {
  return [shortInterface(n.localInterface ?? ''), n.shortName.trim().toLowerCase(), shortInterface(n.remoteInterface ?? '')].join('|');
}

const deviceNodes = (page: ProjectPage): TopoNode[] => (page.nodes as TopoNode[]).filter(standsForDevice);
const labelOf = (n: TopoNode | undefined): string => String((n?.data as DeviceNodeData | undefined)?.label ?? '');

/** The drawn node a neighbour is, among `nodes`, by the rule a crawl uses. */
function drawnFor(nodes: TopoNode[], n: Neighbor): string | undefined {
  return findDrawnNode(nodes, {
    // A chassis id is a MAC only when it reads as one.
    mac: macKey(n.chassisId) ? n.chassisId : null,
    address: neighbourAddress(n),
    name: n.shortName,
  });
}

/** Whether a link on the page already joins the two on these ports, or on the bundle the local port is in. */
function alreadyLinked(page: ProjectPage, from: string, to: string, n: Neighbor, bundles: Map<string, string>): boolean {
  const local = shortInterface(n.localInterface ?? '');
  const remote = shortInterface(n.remoteInterface ?? '');
  const bundle = bundles.get(local);
  return (page.edges as TopoEdge[]).some((e) => {
    const d = (e.data ?? {}) as Partial<LinkData>;
    if (d.layer3 || d.overlay || d.relation) return false;
    const [mine, theirs] =
      e.source === from && e.target === to
        ? [d.sourcePortLabel, d.targetPortLabel]
        : e.source === to && e.target === from
          ? [d.targetPortLabel, d.sourcePortLabel]
          : [undefined, undefined];
    if (mine === undefined) return false;
    const near = shortInterface(mine ?? '');
    if (bundle && near === shortInterface(bundle)) return true;
    return near !== '' && near === local && shortInterface(theirs ?? '') === remote;
  });
}

/**
 * The reading as rows, each placed against the project as it is now.
 *
 * One row per cable: two cables to one neighbour are two rows. Sorted by
 * the device's own port, the way its own table lists them.
 */
export function neighbourRows(doc: ProjectDocument, pageId: string, nodeId: string, reading: Pick<DeviceNeighbours, 'neighbors' | 'portChannels'>): NeighbourRow[] {
  const page = doc.pages.find((p) => p.id === pageId);
  if (!page) return [];
  const here = deviceNodes(page).filter((n) => n.id !== nodeId);
  const elsewhere = doc.pages.filter((p) => p.id !== pageId).map((p) => ({ page: p, nodes: deviceNodes(p) }));
  const bundles = new Map<string, string>();
  for (const pc of reading.portChannels ?? []) for (const m of pc.members) bundles.set(shortInterface(m), pc.name);
  const seen = new Set<string>();
  const rows: NeighbourRow[] = [];
  for (const n of reading.neighbors) {
    if (n.discoveredBy !== 'cdp' && n.discoveredBy !== 'lldp') continue;
    const key = rowKey(n);
    if (seen.has(key)) continue;
    seen.add(key);
    const row: NeighbourRow = {
      key,
      neighbor: n,
      localPort: n.localInterface ?? '',
      name: n.shortName,
      remotePort: n.remoteInterface ?? '',
      address: neighbourAddress(n),
      platform: n.platform ?? '',
      protocol: n.discoveredBy,
      place: 'nowhere',
      linked: false,
    };
    const onPage = drawnFor(here, n);
    if (onPage) {
      row.place = 'thisPage';
      row.nodeId = onPage;
      row.drawnAs = labelOf(here.find((x) => x.id === onPage));
      row.linked = alreadyLinked(page, nodeId, onPage, n, bundles);
    } else {
      for (const other of elsewhere) {
        const hit = drawnFor(other.nodes, n);
        if (!hit) continue;
        row.place = 'otherPage';
        row.nodeId = hit;
        row.drawnAs = labelOf(other.nodes.find((x) => x.id === hit));
        row.pageName = other.page.name;
        break;
      }
    }
    rows.push(row);
  }
  // By the port in its short form: a table that writes one port long and the next short is still in port order.
  const port = (r: NeighbourRow) => shortInterface(r.localPort);
  return rows.sort((a, b) => port(a).localeCompare(port(b), undefined, { numeric: true }) || a.name.localeCompare(b.name));
}

/**
 * A reading taken from the device now, with the bundles the newest run
 * knew for the same ports.
 *
 * The device is sent its neighbour commands and nothing else, so a live
 * reading names no bundle. Without them two cables of one bundle would be
 * listed as not yet drawn beside the bundle's link a crawl drew, and added
 * again as two links. Only a bundle whose members the device still hears a
 * neighbour on is carried over.
 */
export function withKnownBundles<R extends Pick<DeviceNeighbours, 'neighbors' | 'portChannels'>>(live: R, earlier: Pick<DeviceNeighbours, 'portChannels'> | null): R {
  if ((live.portChannels ?? []).length > 0 || !earlier) return live;
  const heard = new Set(live.neighbors.map((n) => shortInterface(n.localInterface ?? '')));
  const portChannels = (earlier.portChannels ?? []).filter((pc) => pc.members.some((m) => heard.has(shortInterface(m))));
  return portChannels.length > 0 ? { ...live, portChannels } : live;
}

export interface NeighbourPlan {
  /** What `applyCrawlChanges` takes: additions only. */
  changes: Change[];
  /** Devices that would be put on the page. */
  devices: number;
  /** Links that would be drawn. */
  links: number;
}

/** How far apart the spots round a device are: for a symbol with its name
 *  under it, and for a card, which is as much wider. */
const RING = 210;
const CARD_RING = 280;
const GAP = 40;

type Box = { x: number; y: number; w: number; h: number };
const boxOf = (n: TopoNode): Box => ({ x: n.position.x, y: n.position.y, w: n.width ?? 176, h: n.height ?? 96 });
const overlaps = (a: Box, b: Box) => a.x < b.x + b.w + GAP && b.x < a.x + a.w + GAP && a.y < b.y + b.h + GAP && b.y < a.y + a.h + GAP;

/**
 * Spots round a device, nearest ring first, that nothing on the page is in.
 *
 * Each ring starts below the device and goes round both ways from there:
 * what hangs off a switch is drawn under it, and a first neighbour lands
 * where a person would have put it.
 */
export function spotsAround(centre: TopoNode, taken: Box[], count: number, size: { w: number; h: number }): { x: number; y: number }[] {
  const c = boxOf(centre);
  const [cx, cy] = [c.x + c.w / 2, c.y + c.h / 2];
  const used = [...taken];
  const out: { x: number; y: number }[] = [];
  const apart = size.w > size.h * 1.5 ? CARD_RING : RING;
  for (let ring = 1; out.length < count && ring <= 40; ring++) {
    const slots = 8 * ring;
    for (let i = 0; i < slots && out.length < count; i++) {
      // 0, +1, -1, +2, -2, … steps round from straight down.
      const step = i % 2 === 1 ? (i + 1) / 2 : -i / 2;
      const angle = Math.PI / 2 + (step * 2 * Math.PI) / slots;
      // Wider than tall, as the cards are.
      const x = Math.round(cx + Math.cos(angle) * apart * ring * 1.25 - size.w / 2);
      const y = Math.round(cy + Math.sin(angle) * apart * ring - size.h / 2);
      const box = { x, y, w: size.w, h: size.h };
      if (used.some((u) => overlaps(u, box))) continue;
      used.push(box);
      out.push({ x, y });
    }
  }
  return out;
}

/**
 * The ticked rows as changes to the page.
 *
 * Additions only: a device not on the page with the link that reaches it,
 * or a link to a device already there. Nothing already drawn is renamed,
 * moved, updated or removed, and no check is added.
 */
export function planNeighbours(input: {
  doc: ProjectDocument;
  pageId: string;
  nodeId: string;
  reading: Pick<DeviceNeighbours, 'neighbors' | 'portChannels'>;
  ticked: ReadonlySet<string>;
  projectId: string;
}): NeighbourPlan {
  const { doc, pageId, nodeId, reading, ticked, projectId } = input;
  const nothing: NeighbourPlan = { changes: [], devices: 0, links: 0 };
  const page = doc.pages.find((p) => p.id === pageId);
  const device = (page?.nodes as TopoNode[] | undefined)?.find((n) => n.id === nodeId && n.type === 'device');
  if (!page || !device) return nothing;
  const rows = neighbourRows(doc, pageId, nodeId, reading).filter((r) => ticked.has(r.key) && !r.linked);
  if (rows.length === 0) return nothing;

  const data = device.data as DeviceNodeData;
  const address = addressOf(data);
  // The device the rows were read from, as a crawl hands over a device it
  // logged in to. Named as it is drawn, so it is found as itself.
  const self: CrawledDevice = {
    hostname: data.label ?? '',
    address,
    addresses: [],
    probeTarget: address,
    class: 'unknown',
    platform: null,
    serial: null,
    version: null,
    neighbors: rows.map((r) => r.neighbor),
    hops: 0,
    reachedBy: 'ssh',
    attached: [],
    // Its bundles, so two cables of one are the one link a crawl draws.
    portChannels: reading.portChannels ?? [],
  };
  // Another device on the page that shares one of its names or addresses
  // is left out of the matching, so the links land on the device asked.
  // Not one a ticked row is already placed against: a redundant pair lists
  // the address it shares, and the other of the pair is the neighbour.
  const own = new Set(identitiesOfNode(device));
  const wanted = new Set(rows.filter((r) => r.place === 'thisPage' && r.nodeId).map((r) => r.nodeId!));
  const nodes = (page.nodes as TopoNode[]).filter((n) => n.id === nodeId || wanted.has(n.id) || !identitiesOfNode(n).some((k) => own.has(k)));
  const edges = page.edges as TopoEdge[];
  const topo = buildTopology({ devices: [self], notVisited: [] }, projectId, { nodeStyle: page.canvas?.nodeStyle, linkPath: page.canvas?.linkStyle?.pathType, existingNodes: nodes, existingEdges: edges });
  const changes = reconcile({ page: { nodes, edges }, topo, devices: [self], inScope: null })
    .filter((c) => c.kind === 'added' && c.accept)
    // A link that does not reach the device asked is none of its neighbours'.
    .map((c) => ({ ...c, addEdges: (c.addEdges ?? []).filter((e) => e.source === nodeId || e.target === nodeId) }))
    .filter((c) => (c.addNodes?.length ?? 0) > 0 || (c.addEdges?.length ?? 0) > 0);

  // A device the project holds on another page is drawn as that device:
  // what the project knows of it, not what one neighbour said of it.
  const others = doc.pages.filter((p) => p.id !== pageId);
  const elsewhere = others.flatMap((p) => deviceNodes(p));
  // Its size with it, but for one from a page that draws its devices the
  // other way: a symbol's size is not a card's.
  const style = page.canvas?.nodeStyle ?? 'glyph';
  const alike = new Set(others.filter((p) => (p.canvas?.nodeStyle ?? 'glyph') === style).flatMap((p) => deviceNodes(p).map((n) => n.id)));
  const held = (n: TopoNode): TopoNode => {
    const d = n.data as DeviceNodeData;
    const hit = findDrawnNode(elsewhere, { mac: d.mac ?? d.chassisMac ?? null, address: addressOf(d), name: d.hostname ?? d.label });
    const source = hit ? elsewhere.find((x) => x.id === hit) : undefined;
    if (!source) return n;
    const copy = { ...(source.data as Record<string, unknown>) };
    // Its own box on this page: in no group and no rack unit of the other,
    // and not locked where a person has not yet put it.
    delete copy.groupId;
    delete copy.rackU;
    delete copy.locked;
    const size = alike.has(source.id) ? { width: source.width ?? n.width, height: source.height ?? n.height } : {};
    return { ...n, type: source.type, ...size, data: copy } as TopoNode;
  };

  // Round the device, clear of what is drawn.
  const added = changes.flatMap((c) => c.addNodes ?? []).map(held);
  const drawn = drawnSize(page.canvas?.nodeStyle);
  const size = { w: Math.max(drawn.width, ...added.map((n) => n.width ?? 0)), h: Math.max(drawn.height, ...added.map((n) => n.height ?? 0)) };
  const spots = spotsAround(device, (page.nodes as TopoNode[]).filter((n) => n.id !== nodeId).map(boxOf), added.length, size);
  const placed = new Map<string, TopoNode>();
  added.forEach((n, i) => placed.set(n.id, { ...n, position: spots[i] ?? n.position }));
  const at = (id: string): TopoNode | undefined => placed.get(id) ?? (page.nodes as TopoNode[]).find((n) => n.id === id);
  const out = changes.map((c) => ({
    ...c,
    addNodes: (c.addNodes ?? []).map((n) => placed.get(n.id) ?? n),
    // Each link leaves the side that faces where its far end now is.
    addEdges: (c.addEdges ?? []).map((e) => {
      const [a, b] = [at(e.source), at(e.target)];
      return a && b ? ({ ...e, ...chooseHandles(a, b) } as TopoEdge) : e;
    }),
  }));
  return {
    changes: out,
    devices: out.reduce((n, c) => n + (c.addNodes?.length ?? 0), 0),
    links: out.reduce((n, c) => n + (c.addEdges?.length ?? 0), 0),
  };
}
