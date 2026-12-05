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
 *   exactly where it is.
 * - **A locked section** is one node for ELK, as large as the section and
 *   linked wherever what stands in it is linked, so the arrangement leaves
 *   room for it; it and everything in it stay exactly where they are.
 * - **What the result is placed round**: a device or locked section that
 *   stays, a section that is not a box (one that holds nothing being laid
 *   out), and whatever the caller names (the devices left out of a
 *   selection). The arrangement is moved into place in whole pieces, each
 *   device or section box at the top of ELK's drawing with all it holds, so
 *   a section is never pulled apart and two never come to overlap: a piece
 *   that would land on any of those moves along its row, and pushes the
 *   rest of its row with it.
 *
 * The graph is built in a fixed order (sorted ids) with a fixed random
 * seed, so the same diagram laid out twice lands the same way twice.
 */
import type { DeviceType } from '../types/domain';
import { hierarchicalLayout, RANK_GAP, SIBLING_GAP, tiersFor, type HierarchyEdge } from './hierarchyLayout';
import { countCrossings } from './linkCrossings';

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
  /** Also holds devices that are not being laid out (a selection took only
   *  some of what stands in it): not a box, not in the way, and left as it
   *  is, so the devices of it that are laid out move without it. */
  partial?: boolean;
}

/** A rectangle on the page. */
export interface ElkRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface ElkLayoutInput {
  devices: ElkDevice[];
  links: ElkLink[];
  sections?: ElkSection[];
  /** Things on the page that are not being laid out and that nothing may
   *  be put on: the devices a selection left out. */
  obstacles?: ElkRect[];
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
  /** The tier of each node in ELK's graph that is not a box: a device's
   *  own, a locked section's the highest of what it holds. */
  nodeTiers: Map<string, number>;
  tierCount: number;
  /** Devices that stay where they are: locked, pinned, or in a locked
   *  section. */
  kept: Set<string>;
  /** The graph nodes that stay where they are, and where that is: each kept
   *  device outside a locked section, and each locked section that holds
   *  something, as one node. */
  fixed: Map<string, ElkRect>;
  /** The node standing for a device in ELK's graph, where it is not the
   *  device itself (one in a locked section). */
  nodeOf: Map<string, string>;
  /** Sections that are not boxes and not fixed nodes, which the
   *  arrangement is placed round. */
  obstacles: ElkRect[];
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
const lockNode = (id: string) => `lock:${id}`;
const area = (s: ElkRect) => s.width * s.height;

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
  const openSections = allSections.filter((s) => !s.locked && !s.partial);
  const centre = (d: ElkDevice) => ({ x: d.x + d.width / 2, y: d.y + d.height / 2 });

  // A device in a locked section is held by the outermost one, which stands
  // for it in ELK's graph.
  const nodeOf = new Map<string, string>();
  const locks = new Map<string, ElkSection>();
  const kept = new Set<string>();
  for (const d of devices) {
    const c = centre(d);
    const lock = lockedSections
      .filter((s) => inside(s, c.x, c.y))
      .sort((a, b) => area(b) - area(a) || (a.id < b.id ? -1 : 1))[0];
    if (lock) {
      nodeOf.set(d.id, lockNode(lock.id));
      locks.set(lockNode(lock.id), lock);
    }
    if (d.locked || d.pinned || lock) kept.add(d.id);
  }
  const free = devices.filter((d) => !nodeOf.has(d.id));
  const lockIds = [...locks.keys()].sort();
  /** What ELK's graph holds: the devices outside locked sections, and one
   *  node for each locked section that holds any. */
  const members: { id: string; x: number; y: number }[] = [
    ...free.map((d) => ({ id: d.id, ...centre(d) })),
    ...lockIds.map((id) => {
      const s = locks.get(id)!;
      return { id, x: s.x + s.width / 2, y: s.y + s.height / 2 };
    }),
  ];

  const parentOf = new Map<string, string>();
  for (const m of members) {
    const holder = smallestHolding(openSections, m.x, m.y);
    if (holder) parentOf.set(m.id, holder.id);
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
  for (const m of members) {
    const p = parentOf.get(m.id);
    if (p) markUp(p);
  }
  const sections = openSections.filter((s) => holding.has(s.id));
  for (const s of openSections) if (!holding.has(s.id)) parentOf.delete(s.id);

  // Sites: only for devices standing in no section, and only when there are
  // two or more, since one box round everything says nothing.
  const siteNames = [...new Set(free.filter((d) => !parentOf.has(d.id) && d.site?.trim()).map((d) => d.site!.trim()))].sort();
  const sites = siteNames.length >= 2 ? siteNames : [];
  if (sites.length) {
    for (const d of free) if (!parentOf.has(d.id) && d.site?.trim()) parentOf.set(d.id, siteBox(d.site.trim()));
  }

  // A locked section stands at the highest tier of what it holds.
  const tierOf = new Map<string, number>();
  for (const d of devices) {
    const t = tiers.get(d.id) ?? 0;
    const n = nodeOf.get(d.id) ?? d.id;
    tierOf.set(n, Math.min(tierOf.get(n) ?? Infinity, t));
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
  for (const m of members) {
    const t = tierOf.get(m.id) ?? 0;
    for (let at = parentOf.get(m.id); at; at = parentOf.get(at)) topTier.set(at, Math.min(topTier.get(at) ?? Infinity, t));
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
  // A link to a device in a locked section is a link to the section's node,
  // without the port, and one inside a locked section is not ELK's concern.
  const pairs = new Map<string, ElkLink>();
  for (const l of links) {
    const source = nodeOf.get(l.source) ?? l.source;
    const target = nodeOf.get(l.target) ?? l.target;
    if (source === target) continue;
    const key = source < target ? `${source}|${target}` : `${target}|${source}`;
    if (!pairs.has(key)) {
      pairs.set(key, {
        ...l,
        source,
        target,
        sourcePort: source === l.source ? l.sourcePort : undefined,
        targetPort: target === l.target ? l.targetPort : undefined,
      });
    }
  }
  let sideways = 0;
  const edges: { id: string; sources: string[]; targets: string[] }[] = [];
  for (const [key, l] of [...pairs].sort((a, b) => (a[0] < b[0] ? -1 : 1))) {
    const ts = tierOf.get(l.source) ?? 0;
    const tt = tierOf.get(l.target) ?? 0;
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
  for (const s of lockIds) {
    const box = locks.get(s)!;
    containers.get(parentOf.get(s) ?? ROOT)!.children!.push({
      id: s,
      width: box.width,
      height: box.height,
      x: 0,
      y: rowIn(s, tierOf.get(s) ?? 0) * ROW_PITCH,
    });
  }
  for (const d of free) {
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

  const fixed = new Map<string, ElkRect>();
  for (const d of free) if (kept.has(d.id)) fixed.set(d.id, { x: d.x, y: d.y, width: d.width, height: d.height });
  for (const id of lockIds) {
    const s = locks.get(id)!;
    fixed.set(id, { x: s.x, y: s.y, width: s.width, height: s.height });
  }
  const boxes = new Set(sections.map((s) => s.id));
  const obstacles = allSections
    .filter((s) => !s.partial && !boxes.has(s.id) && !locks.has(lockNode(s.id)))
    .map((s) => ({ x: s.x, y: s.y, width: s.width, height: s.height }));

  return {
    graph: root,
    plan: { tiers, nodeTiers: tierOf, tierCount, kept, fixed, nodeOf, obstacles, parentOf, sections: sections.map((s) => s.id), sites, edges: edges.length, sideways },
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
    return plan.nodeTiers.get(n.id) ?? 0;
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
  /** What the arrangement was anchored on, when something stayed: a
   *  device's id, or `lock:` and a locked section's. */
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

  // How many links each graph node has, for choosing what to anchor on.
  const degree = new Map<string, number>();
  for (const l of input.links) {
    for (const end of [l.source, l.target]) {
      const n = plan.nodeOf.get(end) ?? end;
      degree.set(n, (degree.get(n) ?? 0) + 1);
    }
  }
  const best = (ids: Iterable<string>) =>
    [...ids].sort((a, b) => (degree.get(b) ?? 0) - (degree.get(a) ?? 0) || (a < b ? -1 : 1))[0];
  const shiftOnto = (id: string) => {
    const real = plan.fixed.get(id)!;
    const p = at.get(id)!;
    return { dx: real.x - p.x, dy: real.y - p.y };
  };

  // Moved into place: on what stays and has the most links when anything
  // stays, otherwise with the arrangement's top-left at the origin.
  const anchor = plan.fixed.size ? best(plan.fixed.keys()) : undefined;
  let shift: { dx: number; dy: number };
  if (anchor) {
    shift = shiftOnto(anchor);
  } else {
    let left = Infinity, top = Infinity;
    for (const c of result.children ?? []) {
      left = Math.min(left, c.x ?? 0);
      top = Math.min(top, c.y ?? 0);
    }
    shift = { dx: input.origin.x - (Number.isFinite(left) ? left : 0), dy: input.origin.y - (Number.isFinite(top) ? top : 0) };
  }

  // The pieces: each node at the top of ELK's drawing, with everything it
  // holds. A piece holding something that stays is placed on it (the
  // anchor's own offset, or its best-connected fixed node's); any other
  // piece is placed with the anchor and then kept clear.
  interface Piece { id: string; devices: string[]; fixed: string[] }
  const pieces: Piece[] = [];
  for (const top of result.children ?? []) {
    const piece: Piece = { id: top.id, devices: [], fixed: [] };
    const walk = (n: ElkGraphNode) => {
      if (plan.fixed.has(n.id)) piece.fixed.push(n.id);
      else if (devices.has(n.id)) piece.devices.push(n.id);
      for (const c of n.children ?? []) walk(c);
    };
    walk(top);
    pieces.push(piece);
  }

  const taken: ElkRect[] = [...plan.fixed.values(), ...plan.obstacles, ...(input.obstacles ?? [])];
  const clash = (r: ElkRect) =>
    taken.find((b) => r.x < b.x + b.width + KEEP_CLEAR && r.x + r.width + KEEP_CLEAR > b.x && r.y < b.y + b.height + KEEP_CLEAR && r.y + r.height + KEEP_CLEAR > b.y);
  const moved = new Map<string, { x: number; y: number }>();
  const put = (piece: Piece, dx: number, dy: number) => {
    for (const id of piece.devices) {
      const p = at.get(id)!;
      moved.set(id, { x: Math.round(p.x + dx), y: Math.round(p.y + dy) });
    }
  };
  const rectOf = (id: string, dx: number, dy: number): ElkRect => {
    const p = at.get(id)!;
    return { x: p.x + dx, y: p.y + dy, width: p.width, height: p.height };
  };

  // What holds something that stays goes first, exactly where that is.
  for (const piece of pieces.filter((p) => p.fixed.length && !plan.fixed.has(p.id))) {
    const own = piece.fixed.includes(anchor!) ? shift : shiftOnto(best(piece.fixed)!);
    put(piece, own.dx, own.dy);
    taken.push(rectOf(piece.id, own.dx, own.dy));
  }
  // Then the rest, row by row from the top left, each moved along its row
  // past whatever it would land on.
  const rest = pieces
    .filter((p) => !p.fixed.length)
    .map((p) => ({ p, r: rectOf(p.id, shift.dx, shift.dy) }))
    .sort((a, b) => a.r.y - b.r.y || a.r.x - b.r.x || (a.p.id < b.p.id ? -1 : 1));
  for (const { p, r } of rest) {
    let x = Math.round(r.x);
    for (let guard = 0; guard <= taken.length; guard += 1) {
      const hit = clash({ ...r, x });
      if (!hit) break;
      x = Math.round(hit.x + hit.width + KEEP_CLEAR);
    }
    const dx = shift.dx + (x - r.x);
    put(p, dx, shift.dy);
    taken.push({ ...r, x });
  }
  return { moved, tiers: plan.tierCount, locked, pinned, anchor };
}

/**
 * ELK's graph again, with each tier started in the order a given
 * arrangement has it and ELK told to keep that order: what is run when
 * ELK's own order crosses more links than Arrange by layer's. A box starts
 * where the first of what it holds does.
 */
export function seededGraph(graph: ElkGraphNode, plan: ElkPlan, xs: ReadonlyMap<string, number>): ElkGraphNode {
  const copy = JSON.parse(JSON.stringify(graph)) as ElkGraphNode;
  // Where each graph node starts: a device where the arrangement put it, a
  // locked section where the first of what it holds is.
  const start = new Map<string, number>();
  for (const [id, x] of xs) {
    const n = plan.nodeOf.get(id) ?? id;
    start.set(n, Math.min(start.get(n) ?? Infinity, x));
  }
  // A box starts at the least of what it holds; each node's x is then made
  // relative to its parent's, as ELK reads it.
  const least = (n: ElkGraphNode): number => {
    if (!n.children?.length) return start.get(n.id) ?? Infinity;
    let x = Infinity;
    for (const c of n.children) x = Math.min(x, least(c));
    return x;
  };
  const place = (n: ElkGraphNode, parentX: number) => {
    const own = least(n);
    const x = Number.isFinite(own) ? own : parentX;
    n.x = x - parentX;
    for (const c of n.children ?? []) place(c, x);
  };
  for (const c of copy.children ?? []) place(c, 0);
  const keepOrder = (n: ElkGraphNode) => {
    if (!n.children?.length) return;
    n.layoutOptions = { ...n.layoutOptions, 'elk.layered.crossingMinimization.strategy': 'INTERACTIVE' };
    for (const c of n.children) keepOrder(c);
  };
  keepOrder(copy);
  return copy;
}

/** A layered (ELK) arrangement, and how it compares with Arrange by layer. */
export interface ElkArrangement {
  plan: ElkPlan;
  placed: ElkPlacement;
  /** Links crossing, each as the straight line between its devices. */
  crossings: number;
  /** The same count for what Arrange by layer would make of the devices. */
  layerCrossings: number;
  /** ELK's own order crossed more links than Arrange by layer's, so ELK was
   *  run again keeping that order, and that came out better. */
  reordered: boolean;
}

/**
 * The whole layered layout: ELK's graph, ELK run on it by `run`, its answer
 * placed on the page. ELK's ordering is a heuristic, and on some meshed
 * estates it crosses more links than the tree Arrange by layer draws; so
 * the result is counted against what Arrange by layer would make of the
 * same devices, and where ELK did worse it is run once more starting from
 * Arrange by layer's order and told to keep it, and whichever of the two
 * crosses fewer links is the answer.
 */
export async function elkArrangement(
  input: ElkLayoutInput,
  run: (graph: ElkGraphNode) => Promise<ElkGraphNode>,
): Promise<ElkArrangement> {
  const { graph, plan } = buildElkGraph(input);
  const count = (moved: Map<string, { x: number; y: number }>) =>
    countCrossings(
      input.devices.map((d) => ({ id: d.id, width: d.width, height: d.height, ...(moved.get(d.id) ?? { x: d.x, y: d.y }) })),
      input.links,
    );
  const placed = placeFromElk(await run(graph), plan, input);
  const crossings = count(placed.moved);
  const layer = hierarchicalLayout(input.devices, input.links);
  const layerCrossings = count(layer.moved);
  if (crossings <= layerCrossings) return { plan, placed, crossings, layerCrossings, reordered: false };

  const xs = new Map(input.devices.map((d) => [d.id, (layer.moved.get(d.id) ?? d).x]));
  const again = placeFromElk(await run(seededGraph(graph, plan, xs)), plan, input);
  const againCrossings = count(again.moved);
  return againCrossings < crossings
    ? { plan, placed: again, crossings: againCrossings, layerCrossings, reordered: true }
    : { plan, placed, crossings, layerCrossings, reordered: false };
}
