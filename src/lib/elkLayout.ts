/**
 * The layered layout from the Eclipse Layout Kernel (ELK), offered beside
 * Arrange by layer rather than instead of it.
 *
 * Arrange by layer (`hierarchyLayout`) places each tier as a tree under what
 * feeds it. That reads well for a tree and badly for a meshed estate: dual-
 * homed access switches, core pairs and distribution pairs cross their links
 * over each other. ELK's layered algorithm is built to keep crossings down
 * across a whole graph, so this module hands it the diagram with the parts
 * only Corelens knows written in as constraints, and reads the positions
 * back. Nothing here runs ELK: `elkRunner` does, in a worker.
 *
 * What maps to what:
 *
 * - **Devices** are ELK nodes at their real sizes.
 * - **Tiers** are the ones Arrange by layer uses (`tiersFor`: the role
 *   ranking, then what a device is plugged into, then proven directions),
 *   given to ELK as each node's starting row with ELK's interactive
 *   layering, which keeps a node in the row it starts in. Every link is
 *   handed over pointing down, from the higher tier to the lower, so the
 *   result reads top-down like an engineer's drawing.
 * - **Links between two devices of the same tier** (a core pair, a
 *   distribution pair) are left out of ELK's graph: ELK would have to put
 *   one of the pair under the other. They are still drawn, as every link
 *   is; only positions change here.
 * - **Parallel links** between the same two devices, folded into an
 *   "N links" line or not, are one edge.
 * - **Ports**: a link end with a port name becomes an ELK port on that side
 *   of the device, uplinks on top and downlinks underneath, so ELK orders
 *   the ports of a device as well as the devices.
 * - **Sections** drawn on the page are compound nodes holding the devices
 *   standing in them (by where their middle is, as everywhere else), with
 *   the room they had round their devices kept as padding; nested sections
 *   nest. Devices that carry a site name and stand in no section are kept
 *   together in a box per site when there are two sites or more; that box
 *   is not drawn.
 * - **Locked devices**, and devices moved by hand since the last
 *   arrangement, are not moved. ELK cannot hold a node at a fixed place in
 *   a layered drawing, so they take part in the layout like any device and
 *   the result is then shifted so that the best-connected of them lands
 *   exactly where it is; anything the result would put over a device that
 *   stays is moved along its row. A section that is locked is not a box
 *   for ELK, and what stands in it stays with it.
 *
 * The graph is built in a fixed order (sorted ids) with a fixed random
 * seed, so the same diagram laid out twice lands the same way twice.
 */
import type { DeviceType } from '../types/domain';
import { RANK_GAP, SIBLING_GAP, tiersFor, type HierarchyEdge } from './hierarchyLayout';

/** Larger than this, ELK is not started: past it the wait stops being a
 *  pause and becomes a stall (measured: 1,000 devices in about a second
 *  and a half, 5,000 in about seven, 8,000 in sixteen). */
export const ELK_LIMIT = 5000;
/** How long a layout may run before it is stopped. */
export const ELK_TIMEOUT_MS = 60_000;

/** The space between the bottom of one tier and the top of the next, and
 *  between neighbours in a tier: the same as Arrange by layer leaves, which
 *  has room for the labels under each device. */
export const ELK_LAYER_GAP = RANK_GAP;
export const ELK_NODE_GAP = SIBLING_GAP;
/** The room a site box with no drawn section keeps round its devices. */
const SITE_PADDING = 24;
/** The gap kept from a device that stays where it is. */
const KEEP_CLEAR = 24;
/** Far enough apart that no two tiers' starting rows overlap. */
const ROW_PITCH = 10_000;

export interface ElkDevice {
  id: string;
  deviceType: DeviceType;
  width: number;
  height: number;
  x: number;
  y: number;
  locked?: boolean;
  /** Moved by hand since the last arrangement: kept, like a locked device. */
  pinned?: boolean;
  /** The site the device says it is at, if any. */
  site?: string;
}

export interface ElkLink {
  id: string;
  source: string;
  target: string;
  sourcePort?: string;
  targetPort?: string;
  direction?: HierarchyEdge['direction'];
}

/** A section drawn on the page. */
export interface ElkSection {
  id: string;
  x: number;
  y: number;
  width: number;
  height: number;
  locked?: boolean;
}

export interface ElkLayoutInput {
  devices: ElkDevice[];
  links: ElkLink[];
  sections?: ElkSection[];
  /** Where the top-left of the arrangement goes when nothing stays put. */
  origin: { x: number; y: number };
}

/** The part of ELK's graph format used here. */
export interface ElkGraphNode {
  id: string;
  x?: number;
  y?: number;
  width?: number;
  height?: number;
  layoutOptions?: Record<string, string>;
  children?: ElkGraphNode[];
  ports?: { id: string; width: number; height: number; layoutOptions: Record<string, string> }[];
  edges?: { id: string; sources: string[]; targets: string[] }[];
}

/** What was decided while building the graph, needed to read it back. */
export interface ElkPlan {
  tiers: Map<string, number>;
  tierCount: number;
  /** Devices that stay where they are: locked, pinned, or in a locked
   *  section. */
  kept: Set<string>;
  /** The container each graph node sits in (`root` at the top). */
  parentOf: Map<string, string>;
  /** Section ids given to ELK as boxes. */
  sections: string[];
  /** Site names given to ELK as boxes. */
  sites: string[];
  /** Edges handed to ELK, after parallel links were folded into one. */
  edges: number;
  /** Links left out because both ends are in the same tier. */
  sideways: number;
}

const ROOT = 'root';
const siteBox = (name: string) => `site:${name}`;

/** Whether a point lies inside a section's box. */
const inside = (s: ElkSection, x: number, y: number) =>
  x >= s.x && x <= s.x + s.width && y >= s.y && y <= s.y + s.height;

/** The smallest of the boxes holding a point, ties to the id. */
function smallestHolding(sections: ElkSection[], x: number, y: number, not?: string): ElkSection | undefined {
  return sections
    .filter((s) => s.id !== not && inside(s, x, y))
    .sort((a, b) => a.width * a.height - b.width * b.height || (a.id < b.id ? -1 : 1))[0];
}

/** ELK's layout options for the whole graph. */
export const ELK_OPTIONS: Record<string, string> = {
  'elk.algorithm': 'layered',
  'elk.direction': 'DOWN',
  // Each node stays in the row it starts in: the tier.
  'elk.layered.layering.strategy': 'INTERACTIVE',
  // One drawing, not one per connected part stacked side by side, so an
  // unlinked device still sits in its tier.
  'elk.separateConnectedComponents': 'false',
  // Sections are boxes and links cross into them: ELK lays out the whole
  // nesting at once so it can keep those crossings down too.
  'elk.hierarchyHandling': 'INCLUDE_CHILDREN',
  'elk.randomSeed': '1',
  'elk.spacing.nodeNode': String(ELK_NODE_GAP),
  'elk.layered.spacing.nodeNodeBetweenLayers': String(ELK_LAYER_GAP),
  'elk.spacing.componentComponent': String(ELK_NODE_GAP),
  'elk.padding': '[top=0,left=0,bottom=0,right=0]',
};

/**
 * ELK's graph for a diagram, and the plan to read its answer with.
 */
export function buildElkGraph(input: ElkLayoutInput): { graph: ElkGraphNode; plan: ElkPlan } {
  const devices = [...input.devices].sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  const ids = new Set(devices.map((d) => d.id));
  const links = [...input.links]
    .filter((l) => ids.has(l.source) && ids.has(l.target) && l.source !== l.target)
    .sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));

  const tiers = tiersFor(
    devices.map((d) => ({ id: d.id, deviceType: d.deviceType, width: d.width, height: d.height })),
    links.map((l) => ({ source: l.source, target: l.target, direction: l.direction })),
  );
  const tierCount = tiers.size ? Math.max(...tiers.values()) + 1 : 0;

  // --- sections and sites ---------------------------------------------------
  const allSections = [...(input.sections ?? [])].sort((a, b) => (a.id < b.id ? -1 : 1));
  const lockedSections = allSections.filter((s) => s.locked);
  const openSections = allSections.filter((s) => !s.locked);
  const centre = (d: ElkDevice) => ({ x: d.x + d.width / 2, y: d.y + d.height / 2 });

  const kept = new Set<string>();
  for (const d of devices) {
    const c = centre(d);
    if (d.locked || d.pinned || lockedSections.some((s) => inside(s, c.x, c.y))) kept.add(d.id);
  }

  const parentOf = new Map<string, string>();
  for (const d of devices) {
    const c = centre(d);
    const holder = smallestHolding(openSections, c.x, c.y);
    if (holder) parentOf.set(d.id, holder.id);
  }
  // Only sections holding something are boxes; a section's own parent is the
  // smallest larger section its middle is in.
  const holding = new Set<string>();
  const markUp = (id: string) => {
    for (let at: string | undefined = id; at && !holding.has(at); at = parentOf.get(at)) holding.add(at);
  };
  for (const s of openSections) {
    const holder = smallestHolding(
      openSections.filter((o) => o.width * o.height > s.width * s.height),
      s.x + s.width / 2,
      s.y + s.height / 2,
      s.id,
    );
    if (holder) parentOf.set(s.id, holder.id);
  }
  for (const d of devices) {
    const p = parentOf.get(d.id);
    if (p) markUp(p);
  }
  const sections = openSections.filter((s) => holding.has(s.id));
  for (const s of openSections) if (!holding.has(s.id)) parentOf.delete(s.id);

  // Sites: only for devices standing in no section, and only when there are
  // two or more, since one box round everything says nothing.
  const siteNames = [...new Set(devices.filter((d) => !parentOf.has(d.id) && d.site?.trim()).map((d) => d.site!.trim()))].sort();
  const sites = siteNames.length >= 2 ? siteNames : [];
  if (sites.length) {
    for (const d of devices) if (!parentOf.has(d.id) && d.site?.trim()) parentOf.set(d.id, siteBox(d.site.trim()));
  }

  // --- the padding a section keeps: the room it had round its devices ------
  const padding = new Map<string, string>();
  for (const s of sections) {
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const d of devices) {
      const c = centre(d);
      if (!inside(s, c.x, c.y)) continue;
      left = Math.min(left, d.x);
      top = Math.min(top, d.y);
      right = Math.max(right, d.x + d.width);
      bottom = Math.max(bottom, d.y + d.height);
    }
    const room = (v: number) => Math.max(12, Math.round(v));
    padding.set(s.id, `[top=${room(top - s.y)},left=${room(left - s.x)},bottom=${room(s.y + s.height - bottom)},right=${room(s.x + s.width - right)}]`);
  }

  // --- the containers and the tier each starts at ---------------------------
  const containers = new Map<string, ElkGraphNode>([[ROOT, { id: ROOT, layoutOptions: { ...ELK_OPTIONS }, children: [], edges: [] }]]);
  for (const s of sections) {
    containers.set(s.id, { id: s.id, layoutOptions: { 'elk.padding': padding.get(s.id)! }, children: [] });
  }
  for (const name of sites) {
    containers.set(siteBox(name), { id: siteBox(name), layoutOptions: { 'elk.padding': `[top=${SITE_PADDING},left=${SITE_PADDING},bottom=${SITE_PADDING},right=${SITE_PADDING}]` }, children: [] });
  }
  // The highest tier inside each container, which is the row a box starts
  // in within its own parent, and the row its children count from.
  const topTier = new Map<string, number>();
  for (const d of devices) {
    const t = tiers.get(d.id) ?? 0;
    for (let at = parentOf.get(d.id); at; at = parentOf.get(at)) topTier.set(at, Math.min(topTier.get(at) ?? Infinity, t));
  }
  const rowIn = (id: string, ownTier: number) => {
    const p = parentOf.get(id);
    return ownTier - (p ? topTier.get(p) ?? 0 : 0);
  };

  // --- edges: one per pair, pointing down, with ports where they are named --
  const ports = new Map<string, Map<string, 'NORTH' | 'SOUTH'>>();
  const portOf = (device: string, name: string | undefined, side: 'NORTH' | 'SOUTH'): string | undefined => {
    const label = name?.trim();
    if (!label) return undefined;
    const mine = ports.get(device) ?? new Map<string, 'NORTH' | 'SOUTH'>();
    ports.set(device, mine);
    // A port named on both sides keeps the side it was first given; the
    // edge that wanted the other side still reaches it.
    if (!mine.has(label)) mine.set(label, side);
    return `${device}::${label}`;
  };
  const pairs = new Map<string, ElkLink>();
  for (const l of links) {
    const key = l.source < l.target ? `${l.source}|${l.target}` : `${l.target}|${l.source}`;
    if (!pairs.has(key)) pairs.set(key, l);
  }
  let sideways = 0;
  const edges: { id: string; sources: string[]; targets: string[] }[] = [];
  for (const [key, l] of [...pairs].sort((a, b) => (a[0] < b[0] ? -1 : 1))) {
    const ts = tiers.get(l.source) ?? 0;
    const tt = tiers.get(l.target) ?? 0;
    if (ts === tt) {
      sideways += 1;
      continue;
    }
    const down = ts < tt;
    const upper = down ? l.source : l.target;
    const lower = down ? l.target : l.source;
    const upperPort = portOf(upper, down ? l.sourcePort : l.targetPort, 'SOUTH');
    const lowerPort = portOf(lower, down ? l.targetPort : l.sourcePort, 'NORTH');
    edges.push({ id: `e:${key}`, sources: [upperPort ?? upper], targets: [lowerPort ?? lower] });
  }

  // --- the nodes ------------------------------------------------------------
  for (const d of devices) {
    const t = tiers.get(d.id) ?? 0;
    const mine = ports.get(d.id);
    const node: ElkGraphNode = {
      id: d.id,
      width: d.width,
      height: d.height,
      x: 0,
      y: rowIn(d.id, t) * ROW_PITCH,
    };
    if (mine && mine.size) {
      node.layoutOptions = { 'elk.portConstraints': 'FIXED_SIDE' };
      node.ports = [...mine]
        .sort((a, b) => (a[0] < b[0] ? -1 : 1))
        .map(([label, side]) => ({ id: `${d.id}::${label}`, width: 1, height: 1, layoutOptions: { 'elk.port.side': side } }));
    }
    containers.get(parentOf.get(d.id) ?? ROOT)!.children!.push(node);
  }
  // Boxes into their parents, innermost last so each is complete when read.
  const boxIds = [...sections.map((s) => s.id), ...sites.map(siteBox)].sort();
  for (const id of boxIds) {
    const box = containers.get(id)!;
    box.x = 0;
    box.y = rowIn(id, topTier.get(id) ?? 0) * ROW_PITCH;
    containers.get(parentOf.get(id) ?? ROOT)!.children!.push(box);
  }
  const root = containers.get(ROOT)!;
  root.edges = edges;

  return {
    graph: root,
    plan: { tiers, tierCount, kept, parentOf, sections: sections.map((s) => s.id), sites, edges: edges.length, sideways },
  };
}

/** Where ELK put everything, in the page's own coordinates (before the
 *  arrangement is moved into place), and each box's tier. */
function absolute(result: ElkGraphNode): Map<string, { x: number; y: number; width: number; height: number }> {
  const out = new Map<string, { x: number; y: number; width: number; height: number }>();
  const walk = (n: ElkGraphNode, ox: number, oy: number) => {
    for (const c of n.children ?? []) {
      const x = ox + (c.x ?? 0);
      const y = oy + (c.y ?? 0);
      out.set(c.id, { x, y, width: c.width ?? 0, height: c.height ?? 0 });
      walk(c, x, y);
    }
  };
  walk(result, 0, 0);
  return out;
}

/**
 * Each tier's row lined up along its top.
 *
 * ELK centres the nodes of a row on each other, so a tall section box in a
 * row pushes the devices beside it down to its middle and the tier stops
 * reading as a line. Moving each node up to the top of its row cannot make
 * anything overlap: a row's nodes never share a column, and nothing from
 * the next row starts above this row's bottom.
 */
function lineUpRows(result: ElkGraphNode, plan: ElkPlan): void {
  const rowOf = (n: ElkGraphNode): number => {
    if (n.children?.length) {
      let best = Infinity;
      for (const c of n.children) best = Math.min(best, rowOf(c));
      return best;
    }
    return plan.tiers.get(n.id) ?? 0;
  };
  const walk = (n: ElkGraphNode) => {
    const rows = new Map<number, ElkGraphNode[]>();
    for (const c of n.children ?? []) {
      const r = rowOf(c);
      rows.set(r, [...(rows.get(r) ?? []), c]);
      walk(c);
    }
    for (const members of rows.values()) {
      const top = Math.min(...members.map((m) => m.y ?? 0));
      for (const m of members) m.y = top;
    }
  };
  walk(result);
}

export interface ElkPlacement {
  /** New top-left positions, for the devices that move. */
  moved: Map<string, { x: number; y: number }>;
  tiers: number;
  locked: number;
  pinned: number;
  /** The device the arrangement was anchored on, when something stayed. */
  anchor?: string;
}

/**
 * The positions ELK's answer gives each device, moved into place on the page.
 */
export function placeFromElk(result: ElkGraphNode, plan: ElkPlan, input: ElkLayoutInput): ElkPlacement {
  const devices = new Map(input.devices.map((d) => [d.id, d]));
  const locked = input.devices.filter((d) => d.locked).length;
  const pinned = input.devices.filter((d) => d.pinned && !d.locked).length;
  lineUpRows(result, plan);
  const at = absolute(result);

  // Moved into place: on the device that stays and has the most links when
  // anything stays, otherwise with the arrangement's top-left at the origin.
  let dx: number;
  let dy: number;
  let anchor: string | undefined;
  if (plan.kept.size) {
    const degree = new Map<string, number>();
    for (const l of input.links) {
      degree.set(l.source, (degree.get(l.source) ?? 0) + 1);
      degree.set(l.target, (degree.get(l.target) ?? 0) + 1);
    }
    anchor = [...plan.kept].sort((a, b) => (degree.get(b) ?? 0) - (degree.get(a) ?? 0) || (a < b ? -1 : 1))[0]!;
    const d = devices.get(anchor)!;
    const p = at.get(anchor)!;
    dx = d.x - p.x;
    dy = d.y - p.y;
  } else {
    let left = Infinity, top = Infinity;
    for (const c of result.children ?? []) {
      left = Math.min(left, c.x ?? 0);
      top = Math.min(top, c.y ?? 0);
    }
    dx = input.origin.x - (Number.isFinite(left) ? left : 0);
    dy = input.origin.y - (Number.isFinite(top) ? top : 0);
  }

  const moved = new Map<string, { x: number; y: number }>();
  const order = [...devices.values()]
    .filter((d) => !plan.kept.has(d.id) && at.has(d.id))
    .map((d) => ({ d, x: Math.round(at.get(d.id)!.x + dx), y: Math.round(at.get(d.id)!.y + dy) }))
    .sort((a, b) => a.y - b.y || a.x - b.x || (a.d.id < b.d.id ? -1 : 1));

  // Clear of what stays: a device the arrangement would put over a kept
  // device moves along its row, and pushes the rest of its row with it.
  const taken: { x: number; y: number; w: number; h: number }[] = [...plan.kept]
    .map((id) => devices.get(id)!)
    .map((d) => ({ x: d.x, y: d.y, w: d.width, h: d.height }));
  const clash = (x: number, y: number, w: number, h: number) =>
    taken.find((b) => x < b.x + b.w + KEEP_CLEAR && x + w + KEEP_CLEAR > b.x && y < b.y + b.h + KEEP_CLEAR && y + h + KEEP_CLEAR > b.y);
  for (const o of order) {
    let x = o.x;
    if (plan.kept.size) {
      for (let guard = 0; guard <= taken.length; guard += 1) {
        const hit = clash(x, o.y, o.d.width, o.d.height);
        if (!hit) break;
        x = hit.x + hit.w + KEEP_CLEAR;
      }
    }
    taken.push({ x, y: o.y, w: o.d.width, h: o.d.height });
    moved.set(o.d.id, { x, y: o.y });
  }
  return { moved, tiers: plan.tierCount, locked, pinned, anchor };
}
