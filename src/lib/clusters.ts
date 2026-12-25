/**
 * Clusters: what a big estate folds into so that it can be walked.
 *
 * A device holding six or more devices below it can collapse to a chip —
 * "12 access · 2 down" — and when the diagram is zoomed out so far that a
 * fan's labels would be dust, every such fan folds on its own. The chip says
 * what is inside and the worst of it, so nothing is lost from view that the
 * view could have shown.
 *
 * Nothing here changes the document: which devices are folded is window
 * state, and the branch itself is `collapseBranch.ts`'s.
 */
import { branchFolder, nodesInWords } from './collapseBranch';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, DeviceType, HealthStatus } from '../types/domain';
import { countedByHealth, isDevice } from './deviceKind';

/** A device with this many below it is a fan worth folding. */
export const FOLD_MIN = 6;

/** The zoom under which the fans fold on their own: the same line below
 *  which the canvas stops drawing labels, since a thirteen-pixel label is
 *  five pixels there and a fan of them is dust. */
export const AUTO_FOLD_ZOOM = 0.4;
/** A page of this many objects or fewer is one a window shows whole, and is
 *  looked at whole: Fit on a laptop puts it past the line above, and folded
 *  half of it away where nobody had zoomed out. Its fans fold only once the
 *  view is further out than what shows all of it, and this far out; and at
 *  the lower of the two whatever shows it, where a device is a dozen pixels
 *  and a fan of them dust on any page. */
export const SMALL_PAGE = 60;
const SMALL_FOLD_ZOOM = 0.3;
const DUST_ZOOM = 0.26;

/** The zoom under which this page's fans fold on their own: `fitted` is the
 *  zoom that shows the whole page, or null where that is not known. */
export function autoFoldZoom(objects: number, fitted: number | null): number {
  if (objects > SMALL_PAGE) return AUTO_FOLD_ZOOM;
  return Math.max(DUST_ZOOM, Math.min(SMALL_FOLD_ZOOM, fitted === null ? SMALL_FOLD_ZOOM : fitted * 0.95));
}

/** The devices with at least `min` devices hanging below them, each with
 *  the set it would fold away. Only devices count, never notes or shapes. */
export function holdersBelow(nodes: TopoNode[], edges: TopoEdge[], min = FOLD_MIN): Map<string, Set<string>> {
  const out = new Map<string, Set<string>>();
  const device = new Set(nodes.filter(isDevice).map((n) => n.id));
  const fold = branchFolder(nodes, edges);
  for (const n of nodes) {
    if (!device.has(n.id)) continue;
    const below = fold(n.id);
    for (const id of below) if (!device.has(id)) below.delete(id);
    if (below.size >= min) out.set(n.id, below);
  }
  return out;
}

/** The holders nearest the leaves: those whose fold holds no other holder.
 *  Folding these leaves the backbone drawn and the fans as chips; folding
 *  a core would swallow the whole estate into one chip. */
export function lowestHolders(holders: Map<string, Set<string>>): string[] {
  return [...holders]
    .filter(([, below]) => ![...below].some((id) => holders.has(id)))
    .map(([id]) => id)
    .sort();
}

let fans: { key: string; ids: string[] } | null = null;
/**
 * The fans that fold on their own far out: the lowest holders of the page.
 *
 * Kept for as long as the page has the same shape. What the fans are
 * follows the links and what kind each device is, not where anything
 * stands or what is selected, so the answer is worked out once however
 * often the zoom goes in and out over it, and once for the view a page
 * opens at and the zoom that then agrees with it.
 */
export function fanHolders(nodes: TopoNode[], edges: TopoEdge[]): string[] {
  let key = '';
  for (const n of nodes) key += `${n.id}\u0001${n.type}:${(n.data as { deviceType?: string }).deviceType ?? ''}\u0000`;
  key += '|';
  for (const e of edges) key += `${e.source}>${e.target}\u0000`;
  if (fans?.key !== key) fans = { key, ids: lowestHolders(holdersBelow(nodes, edges)) };
  return fans.ids;
}

const SEVERITY: Record<HealthStatus, number> = {
  down: 5,
  warning: 4,
  healthy: 3,
  maintenance: 2,
  disabled: 1,
  unknown: 0,
};

/** The status that matters most among several: down before warning before
 *  healthy, and a device nobody has checked last. */
export function worstOf(statuses: Iterable<HealthStatus>): HealthStatus {
  let worst: HealthStatus = 'unknown';
  for (const s of statuses) if (SEVERITY[s] > SEVERITY[worst]) worst = s;
  return worst;
}

/** The role word a tree and a chip sort devices under. A crawl's own role
 *  wins; the glyph decides the rest. */
export type RoleKey =
  | 'wan' | 'edge' | 'firewall' | 'core' | 'distribution' | 'access' | 'wireless'
  | 'compute' | 'services' | 'storage' | 'endpoints' | 'other';

export const ROLE_ORDER: RoleKey[] = [
  'wan', 'edge', 'firewall', 'core', 'distribution', 'access', 'wireless', 'compute', 'services', 'storage', 'endpoints', 'other',
];

export const ROLE_WORD: Record<RoleKey, { one: string; many: string; title: string }> = {
  wan: { one: 'WAN', many: 'WAN', title: 'WAN' },
  edge: { one: 'router', many: 'routers', title: 'Edge' },
  firewall: { one: 'firewall', many: 'firewalls', title: 'Firewalls' },
  core: { one: 'core switch', many: 'core switches', title: 'Core' },
  distribution: { one: 'distribution switch', many: 'distribution switches', title: 'Distribution' },
  access: { one: 'access switch', many: 'access', title: 'Access' },
  wireless: { one: 'AP', many: 'APs', title: 'Wireless' },
  compute: { one: 'server', many: 'servers', title: 'Compute' },
  services: { one: 'service', many: 'services', title: 'Services' },
  storage: { one: 'storage', many: 'storage', title: 'Storage' },
  endpoints: { one: 'endpoint', many: 'endpoints', title: 'Endpoints' },
  other: { one: 'device', many: 'devices', title: 'Other' },
};

const ROLE_OF_LABEL: Record<string, RoleKey> = {
  core: 'core',
  distribution: 'distribution',
  access: 'access',
  edge: 'edge',
  firewall: 'firewall',
  'load balancer': 'services',
  wireless: 'wireless',
};

const ROLE_OF_TYPE: Partial<Record<DeviceType, RoleKey>> = {
  internet: 'wan', cloud: 'wan', 'private-cloud': 'wan', 'mpls-cloud': 'wan', site: 'wan',
  vpn: 'edge', router: 'edge',
  firewall: 'firewall', waf: 'firewall',
  'core-switch': 'core', 'l3-switch': 'core',
  'distribution-switch': 'distribution',
  'access-switch': 'access', 'l2-switch': 'access',
  'wireless-controller': 'wireless', 'access-point': 'wireless',
  server: 'compute', 'vm-host': 'compute', 'blade-chassis': 'compute', vm: 'compute',
  'load-balancer': 'services', application: 'services', database: 'services',
  storage: 'storage',
  printer: 'endpoints', camera: 'endpoints', 'ip-phone': 'endpoints', endpoint: 'endpoints',
};

export function roleOf(data: Pick<DeviceNodeData, 'deviceType' | 'role'>): RoleKey {
  const byLabel = data.role ? ROLE_OF_LABEL[data.role.trim().toLowerCase()] : undefined;
  return byLabel ?? ROLE_OF_TYPE[data.deviceType] ?? 'other';
}

export interface ChipSummary {
  count: number;
  /** The role word for what is inside — "access" when it is all access
   *  switches, "devices" when it is mixed. */
  word: string;
  worst: HealthStatus;
  down: number;
  warning: number;
  text: string;
}

/**
 * What a chip says for what it holds: "12 access · 2 down".
 *
 * It counts devices. Its health is that of everything counted by health, as
 * in the top bar: a cloud with a check on it that fails is down here too,
 * since the chip is all the page shows of it. A fold that holds no device
 * says what it does hold.
 */
export function chipSummary(held: TopoNode[], statusOf: (id: string) => HealthStatus, checked: ReadonlySet<string> = new Set()): ChipSummary {
  const devices = held.filter(isDevice);
  const roles = new Set(devices.map((n) => roleOf(n.data as DeviceNodeData)));
  const role = roles.size === 1 ? [...roles][0]! : 'other';
  const count = devices.length;
  const word = count === 1 ? ROLE_WORD[role].one : ROLE_WORD[role].many;
  const statuses = held.filter((n) => countedByHealth(n, checked)).map((n) => statusOf(n.id));
  const down = statuses.filter((s) => s === 'down').length;
  const warning = statuses.filter((s) => s === 'warning').length;
  const worst = worstOf(statuses);
  const parts = [count > 0 || held.length === 0 ? `${count} ${word}` : nodesInWords(held)];
  if (down) parts.push(`${down} down`);
  if (warning) parts.push(`${warning} warning`);
  return { count, word, worst, down, warning, text: parts.join(' · ') };
}

/** The holders to fold for "collapse below <role>": the lowest holders of
 *  that role. */
export function holdersOfRole(nodes: TopoNode[], holders: Map<string, Set<string>>, role: RoleKey): string[] {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  return lowestHolders(holders).filter((id) => {
    const n = byId.get(id);
    return n ? roleOf(n.data as DeviceNodeData) === role : false;
  });
}

/** The roles that have a holder worth folding, in tier order, with how many. */
export function foldableRoles(nodes: TopoNode[], holders: Map<string, Set<string>>): { role: RoleKey; holders: number; devices: number }[] {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const out = new Map<RoleKey, { holders: number; devices: number }>();
  for (const id of lowestHolders(holders)) {
    const n = byId.get(id);
    if (!n) continue;
    const role = roleOf(n.data as DeviceNodeData);
    const at = out.get(role) ?? { holders: 0, devices: 0 };
    at.holders += 1;
    at.devices += holders.get(id)!.size;
    out.set(role, at);
  }
  return ROLE_ORDER.filter((r) => out.has(r)).map((role) => ({ role, ...out.get(role)! }));
}

/** The fold keys for "collapse by site": one per site name the devices
 *  carry, and one per group for the grouped devices that carry no site. */
export function siteKeys(nodes: TopoNode[]): string[] {
  const keys = new Set<string>();
  for (const n of nodes) {
    if (n.type !== 'device') continue;
    const d = n.data as DeviceNodeData & { groupId?: string };
    const site = d.site?.trim();
    if (site) keys.add(`site:${site}`);
    else if (d.groupId) keys.add(d.groupId);
  }
  return [...keys].sort();
}

/** What a chip is drawn from: where it sits, what it holds, what it says. */
export interface ChipLike {
  id: string;
  kind: string;
  node: TopoNode;
  held: TopoNode[];
  label?: string;
}

/** The same place drawn: a node object made again with the same box. */
function sameBox(a: TopoNode, b: TopoNode): boolean {
  return (
    a === b ||
    (a.id === b.id &&
      a.position.x === b.position.x &&
      a.position.y === b.position.y &&
      a.width === b.width &&
      a.height === b.height &&
      a.measured?.width === b.measured?.width &&
      a.measured?.height === b.measured?.height)
  );
}

/**
 * The chip list to draw: the one already drawn when `next` says the same
 * thing, otherwise `next`.
 *
 * The chips are worked out from the devices as drawn, and every frame of a
 * drag draws them from a new array, so the list came out new on every frame
 * even when the device being dragged held no chip. A chip's place during a
 * drag is read from the drag itself, so the list only has to change when a
 * chip does: its id, kind, label, the box it sits under, or the devices it
 * holds (the document's own objects, compared by identity).
 */
export function keepChips<C extends ChipLike>(prev: C[] | null, next: C[]): C[] {
  if (!prev || prev.length !== next.length) return next;
  for (let i = 0; i < next.length; i += 1) {
    const a = prev[i]!;
    const b = next[i]!;
    if (a === b) continue;
    if (a.id !== b.id || a.kind !== b.kind || a.label !== b.label || !sameBox(a.node, b.node)) return next;
    if (a.held.length !== b.held.length || a.held.some((n, j) => n !== b.held[j])) return next;
  }
  return prev;
}
