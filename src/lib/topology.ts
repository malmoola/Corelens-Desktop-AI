/**
 * Turning a crawl into a drawn topology.
 *
 * Discovery already knows who is plugged into what: every reached device
 * reports its neighbours with the port at each end. The interface used to
 * throw that away and lay the devices out in a grid with no links, which is a
 * list of devices arranged in rows, not a diagram. This builds the diagram —
 * nodes joined by the adjacencies that were discovered, each link labelled
 * with the interface at both ends.
 *
 * Pure, so the identity, de-duplication and layout rules can be tested without
 * a network or a browser.
 */
import { sameAddresses, withInterfaceAddresses } from './deviceAddresses';
import type {
  CrawledDevice,
  DeviceClassName,
  Evidence,
  HaPair,
  Neighbor,
  StackInfo,
  Incomplete,
} from './ipc';
import { chooseHandles } from './routeLinks';
import { ownPort, USUAL_PORT, type LoginOver } from './devicePort';
import type { TopoEdge, TopoNode } from '../state/store';
import { INVENTORY_TABLES, type DeviceInventory, type DeviceNodeData, type DeviceType, type InventoryTable, type LinkData, type NodeAddress, type VirtualAddress } from '../types/domain';
import { holdsNoTables, inventoryOf } from './inventory';
import { drawnSize, footprintBox, type NodeStyle } from './layoutFootprint';
import { Ground, besideWhatStays } from './layoutPieces';
import { arrangePage, byDefaultRoute, footprintsOf } from './layoutScope';
import { declaredPairs, natural } from './layoutUnits';
import { BUILT_IN_LINK_STYLE } from './linkDefaults';
import { tierLayout } from './tierLayout';
import { isZone, laidOut } from './zones';
import { makerNamed } from './makerNamed';
import { inferRoles, ROLE_LABEL, ROLE_TYPE, type InferredRole, type Role } from './roles';
import { uid } from './id';
import { formatSerials, mergeSerials, parseSerials } from './serials';
import {
  behindInferred,
  deviceIdentifiers,
  makerOf,
  neighborIdentifiers,
  placeOf,
  sightingIdentifiers,
  virtualRouterOf,
  type AttachedOn,
  type InferredSwitch,
} from './attached';
import { readInPart } from './incomplete';
import { devicesWithACable } from './managedLine';
import { cabledNeighbours, defaultNextHops, hearsNeighbours, isWayOut, namedBy } from './neighbourKinds';
import { t } from '../i18n';
import { membersLearned, portsLearned, severalLinks, standingOf, type DrawnLink, type FoundLink } from './sameLink';
import { shortInterface } from './shortInterface';
import { standsForDevice } from './deviceKind';
import { virtualsAfter } from './virtualAddress';

export { shortInterface };

/**
 * Which glyph a device draws with, given what it is and the part it plays
 *
 * A role is for layout: `inferRoles` groups a network into core, distribution,
 * access, edge, firewall, load balancer and wireless so a diagram can be
 * arranged top to bottom. Several classes legitimately share one role — a
 * wireless controller and an access point are both `wireless` — so taking the
 * glyph from the role throws away what the class already knew.
 *
 * The class wins wherever it names something the role cannot: it is what the
 * device said about itself. The role still wins for the classes it genuinely
 * refines, which is the whole point of inferring one — a `switch` becomes a
 * core, distribution or access switch, and an unidentified box becomes
 * whatever its position argues for.
 */
export function glyphFor(klass: DeviceClassName, role: Role | undefined): DeviceType {
  const byClass = CLASS_GLYPH[klass] ?? 'generic';
  if (!role) return byClass;
  // Exactly the classes a role refines rather than replaces.
  const roleRefines = klass === 'switch' || klass === 'router' || klass === 'unknown';
  return roleRefines ? ROLE_TYPE[role] : byClass;
}

/** The maker a device is given: of the platform a run recognised, or the one
 *  a neighbour's own words name. The one its MAC is registered to is a
 *  network card's, and is said where the device is only a MAC. */
const maker = (e: Pick<Entry, 'read' | 'vendor' | 'maker'>): string | null => (e.read ? e.vendor : e.maker) || null;

/** The role of a device identified as wireless, read or only heard of. */
const WIRELESS: InferredRole = { role: 'wireless', reasons: ['identified as wireless'] };

/** How far under the lowest thing already drawn a run's new devices start. */
const NEW_BLOCK_DROP = 160;
/** A new thing the arrangement does not place stands in a row of this many,
 *  this far apart. */
const LOOSE_ROW = 10;
const LOOSE_STEP = 240;
/** Between one chassis of a pair drawn as two and the next. */
const BESIDE_PAIR = 84;

/** The glyph each discovered class is drawn with. */
export const CLASS_GLYPH: Record<DeviceClassName, DeviceType> = {
  router: 'router',
  switch: 'core-switch',
  firewall: 'firewall',
  'wireless-controller': 'wireless-controller',
  'access-point': 'access-point',
  // These two were 'endpoint-client' and 'camera-iot', which are not device
  // types. They passed a cast and fell back to the generic box, so every phone
  // and camera on a discovered diagram was drawn as an anonymous rectangle.
  phone: 'endpoint',
  camera: 'camera',
  printer: 'printer',
  server: 'server',
  endpoint: 'endpoint',
  unknown: 'generic',
};


export interface TopologySource {
  /** Devices that were logged into. These carry the adjacencies. */
  devices: CrawledDevice[];
  /** Seen as a neighbour but never visited — phones, printers, endpoints. */
  notVisited: Neighbor[];
}

export interface TopologyOptions {
  /** Classes to place. Empty or omitted means everything discovered. */
  include?: DeviceClassName[];
  /** Top-left of the block to lay out in. */
  origin?: { x: number; y: number };
  /** How the page draws its devices: each new one is stored, and spaced, at
   *  the size it is drawn. Symbols where the page does not say. */
  nodeStyle?: NodeStyle;
  /** How the page draws a new link: the devices are placed for the links as
   *  they will be drawn. As a new page draws them where nothing is said. */
  linkPath?: LinkData['pathType'];
  /** Only reached devices get a probe by default: a crawl of a large flat
   *  network can see hundreds of endpoints, and monitoring all of them is a
   *  decision rather than a side effect of drawing them. */
  probeReachedOnly?: boolean;
  /** What is already drawn. A device found again is the same device: it keeps
   *  its node, and with it the position someone put it in. Without this a
   *  second crawl draws the whole network again beside the first, which makes
   *  discovery a thing you do once. */
  existingNodes?: TopoNode[];
  /** Links already drawn, so a cable found again is not drawn twice. */
  existingEdges?: TopoEdge[];
  /** The project's checks. An address one of a device's own checks is
   *  aimed at is never taken off that device, whatever a run read. */
  checks?: readonly { objectKind: string; objectId: string; target: string }[];
  /** Silent devices to place, each linked to the port it was learned on.
   *  Nothing is drawn unless it was asked for: a flat /24 can hold two
   *  hundred of these and drawing them all buries the topology. */
  attached?: AttachedOn[];
  /** Ports with a crowd behind them and nothing that announced itself.
   *  Each becomes a node of its own, drawn as inferred, with the crowd hung
   *  off *it* rather than off the port — which is the honest shape, because
   *  twelve things are not plugged into one socket. */
  inferred?: InferredSwitch[];
  /** The page's Physical and Logical views, by id. Cabled links go on
   *  the first; layer-3 hops between crawled devices are drawn only when the
   *  second exists, and go on it. */
  views?: { physical?: string; logical?: string };
  /** When the crawl ran, stamped on each device's inventory.
   *  Defaults to now. */
  collectedAt?: number;
}

export interface BuiltTopology {
  /** Devices not already on the diagram. */
  nodes: TopoNode[];
  /** Links not already on the diagram. */
  edges: TopoEdge[];
  /** Every link this crawl found, new or already drawn, by the same
   *  signature `edgeSignature` gives a drawn link — so a reconcile can tell
   *  which drawn links the crawl no longer confirms. */
  seenLinks: Set<string>;
  /** Devices already drawn, with what the crawl now knows about them. Their
   *  positions are deliberately absent: the operator arranged those. */
  updated: { id: string; data: Partial<DeviceNodeData> }[];
  /** Adjacencies dropped because one end was filtered out. */
  danglingLinks: number;
  /** Where each device this crawl reached says it is, by node id, new or
   *  already drawn: free text as typed on the device. Not written to any
   *  node; the review offers it, unticked. */
  locations: { id: string; location: string }[];
  /** The port each device already drawn was logged in to on this time,
   *  on the address it is managed on, where that is not the port the device
   *  keeps. Not written to any node:
   *  a port may have been typed there, so the review offers it. */
  ports: { id: string; over: LoginOver; port: number; /** The run names the device as the drawn one, by its serial or its name; else only the address says so. */ same: boolean }[];
  /** The devices this run read in part, by node id, new or already drawn:
   *  what their tables lack may only not have been read. */
  readInPart: string[];
  /** The devices this run read to their end and that can say what they are
   *  cabled to, by node id: only what one of these does not report is
   *  evidence that it is gone. */
  readInFull: string[];
  /** Those of them that name their neighbours over CDP or LLDP, in this
   *  run or in one that drew them. Only what one of these no longer names
   *  is evidence that a device is gone: one that speaks neither names
   *  nobody, and one whose neighbour tables this run did not read (an
   *  engine that has no reader for them, a command that was refused) has
   *  not been asked. */
  namesNeighbours: string[];
  /** The devices this run read routes of: only one of these can be said to
   *  route by another no more. */
  routesRead: string[];
  /** The devices this run read the port-channels of, by node id. */
  bundlesRead: string[];
  /** The drawn links this run found again, by id, however it writes their
   *  ports: a member port of a port-channel drawn as one link is that link. */
  seenEdges: Set<string>;
  /** Drawn links this run knows more of: each as it would read, and the
   *  drawn links that are the same cables and would go into it. */
  linkUpdates: LinkUpdate[];
  /** Drawn devices this run reached on another of their addresses than the
   *  one they are managed on here, which stays unless a person says so. */
  mainAddresses: { id: string; was: string; now: string; addresses: NodeAddress[]; /** The port it answered on there, where the device is dialled on another: it goes with the address, or not at all. */ ports: LoginPorts }[];
  /** Drawn devices this run judges otherwise than they are drawn, though
   *  nothing said when they were drawn that they were to be judged again:
   *  an earlier version placed switches by other rules. `byHand`: a person
   *  may have written the role or chosen the symbol. */
  rejudged: { id: string; role: string; data: Partial<DeviceNodeData>; byHand: boolean }[];
  /** Drawn devices that hold a newer reading than this run's, as when an
   *  earlier run is opened again: when each was read, by node id. */
  older: Map<string, { read: number; held: number }>;
}

/** The ports a device keeps of its own: an undefined takes one off. */
export type LoginPorts = Partial<Pick<DeviceNodeData, 'sshPort' | 'telnetPort'>>;

/** What a run would change of a link already drawn. */
export interface LinkUpdate {
  /** The drawn link, under its own id, with what the run knows of it. */
  edge: TopoEdge;
  /** Its ports as they are drawn now. */
  was: { sourcePortLabel: string; targetPortLabel: string };
  /** Drawn links that are cables of this one port-channel. */
  folds: TopoEdge[];
  /** Whether a person has a hand in any of them: drew it, or put a check
   *  on one that would go. It is then offered and not ticked. */
  byHand: boolean;
  /** On a layer-3 hop the run found a default route to go by: the device
   *  whose route it is. */
  wayOut?: string;
}

/** Whether a reading has less than an earlier one: a table the earlier
 *  one filled that this one came back without. A table it found empty is
 *  not one of them: that is what the device says now. */
function hasLess(now: DeviceInventory | undefined, earlier: DeviceInventory): boolean {
  return INVENTORY_TABLES.some((k) => earlier[k].length > 0 && !(now?.[k].length) && !now?.none?.includes(k));
}

/**
 * A whole reading, with each table it came back without left as the
 * earlier reading holds it, under the time that table was read.
 *
 * A reading replaces the tables it brought and no others. A table it came
 * back without is no word that the device has none: what one engine reads
 * from a device another does not carry, and a reading of the routes took
 * the ports and VLANs an earlier run had read off the device with it.
 * One the device was asked for and holds nothing in (`none`) is empty.
 */
function withEarlierTables(now: DeviceInventory, earlier: DeviceInventory): DeviceInventory {
  const merged: DeviceInventory = { ...now };
  const at: Partial<Record<InventoryTable, number>> = {};
  for (const k of INVENTORY_TABLES) {
    if (now[k].length > 0 || earlier[k].length === 0 || now.none?.includes(k)) continue;
    Object.assign(merged, { [k]: earlier[k] });
    at[k] = earlier.tableAt?.[k] ?? earlier.collectedAt;
  }
  return Object.keys(at).length > 0 ? { ...merged, tableAt: at } : merged;
}

/** A device's tables with these virtual addresses, and no key for none. */
function withVirtuals(inventory: DeviceInventory, virtualAddresses: VirtualAddress[]): DeviceInventory {
  const next = { ...inventory };
  delete next.virtualAddresses;
  return virtualAddresses.length > 0 ? { ...next, virtualAddresses } : next;
}

/** The ways a device says it was read itself, as `discoveredVia` has them. */
const READ_ITSELF: ReadonlySet<string> = new Set(['logged in', 'ssh', 'ssh login', 'snmp']);

/** Whether a drawn device has been read itself, by any run: what it holds
 *  is then its own word, which a neighbour's never replaces. */
export function readBefore(had: DeviceNodeData | undefined): boolean {
  return Boolean(had?.inventory) || READ_ITSELF.has((had?.discoveredVia ?? '').trim().toLowerCase());
}

/** Whether a drawn device is known only by what others say of it: a run
 *  that did not get in to it drew it, from a neighbour's report. */
function heardOf(had: DeviceNodeData | undefined): boolean {
  if (readBefore(had)) return false;
  return (had?.tags ?? []).includes('seen-only') || [SEEN_BY_A_NEIGHBOUR, t('topology.via.refusedEnable'), t('topology.via.refusedLogin')].includes(had?.discoveredVia ?? '');
}
const SEEN_BY_A_NEIGHBOUR = 'Seen by a neighbour';

/** Where a device read from the Meraki Dashboard says each field came from. */
const DASHBOARD = 'meraki:dashboard';

/** How much stands behind what a device was judged to be, least first. */
const JUDGED = { part: 0, snmp: 1, alone: 2, whole: 3 } as const;

/** What a switch is drawn as. */
const SWITCH_SYMBOLS: ReadonlySet<DeviceType> = new Set(['core-switch', 'distribution-switch', 'access-switch', 'l2-switch', 'l3-switch']);
/** The symbols a role gives, for those a role has a word in. */
const ROLE_SYMBOLS: ReadonlySet<DeviceType> = new Set(Object.values(ROLE_TYPE));
const ROLE_OF_LABEL = new Map(Object.entries(ROLE_LABEL).map(([role, label]) => [label, role as Role]));

/**
 * What a drawn device would take from a role judged now, where that is not
 * what it is drawn as; null where it is, and where the role is a word no run
 * writes, which is somebody's own.
 *
 * It is taken for a run's work while the role still carries the run's
 * reasons (typing one takes them off) and the symbol is the one that role
 * is drawn with. A symbol that is not may have been chosen, and is changed
 * only where nothing but the class had been known when a run drew it.
 */
function judgedAgain(drawn: DeviceNodeData, klass: DeviceClassName, role: InferredRole): { data: Partial<DeviceNodeData>; byHand: boolean } | null {
  const glyph = glyphFor(klass, role.role);
  const symbol = { deviceType: glyph };
  if (!drawn.role) {
    // The role itself is filled in with the rest of what the run read.
    if (drawn.deviceType !== glyphFor(klass, undefined) || drawn.deviceType === glyph || !ROLE_SYMBOLS.has(glyph)) return null;
    return { data: symbol, byHand: !drawn.tags?.some((tag) => tag === 'discovered' || tag === 'seen-only') };
  }
  const was = ROLE_OF_LABEL.get(drawn.role);
  if (!was) return null;
  const drawnFor = glyphFor(klass, was);
  if (was !== role.role) {
    return {
      data: { role: ROLE_LABEL[role.role], roleEvidence: roleReasons(role, true), ...(drawn.deviceType === drawnFor && glyph !== drawnFor ? symbol : {}) },
      byHand: !drawn.roleEvidence || drawn.deviceType !== drawnFor,
    };
  }
  // The role is right and the symbol is another role's.
  if (drawn.deviceType === glyph || !ROLE_SYMBOLS.has(drawn.deviceType) || !ROLE_SYMBOLS.has(glyph)) return null;
  return { data: symbol, byHand: true };
}

/** Why a role was decided, and where the device was not read in full that
 *  it was decided on less than a full reading says. */
const roleReasons = (role: InferredRole, full: boolean): string =>
  [...role.reasons, ...(full ? [] : [t('topology.role.fromPart')])].join('; ');

/**
 * The node already drawn for a device, matched on anything it is known by.
 *
 * The same rule the crawl uses, exported so the *sweep* can
 * use it too — a bug was the sweep not asking this question at all and
 * laying a second block of boxes over the network already on the page.
 *
 * Strongest first: a MAC is assigned once at the factory, an address is lent
 * out by DHCP, a name is whatever somebody typed.
 */
export function findDrawnNode(
  existing: readonly TopoNode[],
  by: { mac?: string | null; address?: string | null; name?: string | null },
): string | undefined {
  const wanted: string[] = [];
  const mac = macKey(by.mac);
  if (mac) wanted.push(`m:${mac}`);
  const address = by.address?.trim();
  if (address) wanted.push(`a:${address}`);
  const name = by.name?.trim();
  if (name) {
    const own = identity(name, '');
    if (own !== 'a:') wanted.push(own);
  }
  if (wanted.length === 0) return undefined;

  const index = new Map<string, string>();
  for (const n of existing) {
    for (const key of identitiesOfNode(n)) {
      if (!index.has(key)) index.set(key, n.id);
    }
  }
  for (const key of wanted) {
    const hit = index.get(key);
    if (!hit) continue;
    // Found by its name alone, it is not the drawn device if both have a
    // MAC and they differ: two switches nobody has named are both
    // `Switch`, and the one drawn was being written over with the other.
    if (key.startsWith('n:') && mac) {
      const drawnMac = macKey((existing.find((n) => n.id === hit)?.data as DeviceNodeData | undefined)?.mac);
      if (drawnMac && drawnMac !== mac) continue;
    }
    return hit;
  }
  return undefined;
}

/** How an already-drawn node is recognised as a device found again: a line
 *  of text or a section that says its name is not that device. */
function identityOfNode(n: TopoNode): string | null {
  if (!standsForDevice(n)) return null;
  const d = n.data as DeviceNodeData;
  const address = d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '';
  return identity(d.label ?? '', address);
}

/** Two links are the same cable if they join the same pair on the same ports. */
export function edgeSignature(e: TopoEdge, idOf: (nodeId: string) => string): string {
  const d = (e.data ?? {}) as LinkData;
  return [
    `${idOf(e.source)}/${shortInterface(d.sourcePortLabel ?? '')}`,
    `${idOf(e.target)}/${shortInterface(d.targetPortLabel ?? '')}`,
  ]
    .sort()
    .join('::');
}

/**
 * Which chassis of a pair a port is on.
 *
 * Cisco numbers an interface by the member it lives on, so
 * `HundredGigE1/0/25` is chassis 1 and `TenGigabitEthernet2/0/1` is chassis 2.
 * That is the only non-guesswork way to say which half of a StackWise Virtual
 * or VSS pair a downstream link actually lands on, and the crawl already
 * records the interface at both ends of every link.
 *
 * `null` where the name carries no member number — a `Port 4` on a small
 * switch, or an Aruba `lag1`. Those are placed on the first chassis rather
 * than at random, and the caller says so.
 */
export function chassisOfPort(iface: string | null | undefined): string | null {
  if (!iface) return null;
  // The number immediately before the first slash: Gi1/0/5 -> 1.
  const m = /(\d+)\/\d+/.exec(iface);
  return m?.[1] ?? null;
}

/**
 * What a stack puts on a device.
 *
 * One line per member — number, role and **serial** — because a stack is one
 * device on a diagram and several boxes an RMA is raised against, so each
 * member has to keep its own number. A pair whose members report no serial
 * still lists them, because "two chassis and I could not read their serials"
 * is a different and more useful statement than nothing at all.
 */
export function stackFields(stack: StackInfo | null | undefined): Partial<DeviceNodeData> {
  if (!stack || stack.members.length === 0) return {};
  return {
    stackKind: STACK_KIND_LABEL[stack.kind] ?? stack.kind,
    stackMembers: stack.members
      .map((m) => [m.id, m.role, m.serial].filter(Boolean).join(' '))
      .join('\n'),
    stackUnverified: stack.unverified,
  };
}

/** The words to show for each technology, matching what the vendors call them. */
const STACK_KIND_LABEL: Record<string, string> = {
  'stack-wise': 'StackWise',
  // ArubaOS-Switch backplane stacking, which is what HPE calls it.
  'aruba-stack': 'Stacking',
  'stack-wise-virtual': 'StackWise Virtual',
  vss: 'VSS',
  vsf: 'VSF',
  vsx: 'VSX',
  'virtual-chassis': 'Virtual Chassis',
  'vendor-stack': 'Stack',
  'forti-link-stack': 'FortiLink stack',
};

/** A label that is really an address. Not a name, so it must not be cut at
 *  the first dot — see `identity`. */
function looksLikeAddress(name: string): boolean {
  const parts = name.split('.');
  return (
    parts.length === 4 &&
    parts.every((p) => p.length > 0 && p.length <= 3 && /^\d+$/.test(p) && Number(p) <= 255)
  );
}

/** A name that is really just a MAC, which is no name at all on a diagram. */
function looksLikeMac(name: string): boolean {
  const hex = name.replace(/[^0-9a-fA-F]/g, '');
  return hex.length === 12 && /[.:-]/.test(name);
}

/**
 * A MAC reduced to the twelve hex digits, so the spellings agree.
 *
 * Cisco writes `7456.3c00.0001`, the sweep reads `74:56:3c:00:00:01` out of
 * the ARP table, and Windows writes `74-56-3C-00-00-01`. They are one
 * address, and matching them as written is why a swept host and the port a
 * switch learned it on never recognised each other.
 */
export function macKey(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const hex = raw.replace(/[^0-9a-fA-F]/g, '').toLowerCase();
  return hex.length === 12 ? hex : null;
}

/**
 * Every key a drawn node can be recognised by, strongest first.
 *
 * One key was never enough. A sweep places a host it knows by name and
 * address; a crawl meets the same host as a MAC on a switch port and knows
 * neither. Keyed on a single canonical string the two never meet, so the
 * crawl drew a second box and left the first floating, looking
 * "disconnected".
 *
 * Order is precedence, and it matters: a MAC is assigned once at the factory,
 * an address is lent out by DHCP, and a name is whatever somebody typed.
 */
export function identitiesOfNode(n: TopoNode): string[] {
  if (!standsForDevice(n)) return [];
  const d = n.data as DeviceNodeData;
  const keys: string[] = [];
  const mac = macKey(d.mac);
  if (mac) keys.push(`m:${mac}`);
  for (const a of d.addresses ?? []) {
    const address = a.address?.trim();
    if (address) keys.push(`a:${address}`);
  }
  const own = identity(d.label ?? '', '');
  // `a:` with nothing after it is the "no name and no address" case, which
  // identifies nothing and would match every other such node.
  if (own !== 'a:') keys.push(own);
  return keys;
}

/**
 * The identity two sightings of the same device have to agree on.
 *
 * CDP reports a device as `SW1.example.com`, LLDP as `SW1`, and the device's
 * own prompt as `sw1`. Without folding those together the same switch appears
 * three times with a third of its links each.
 */
export function identity(name: string, address: string): string {
  const trimmed = name.trim();
  // An address has dots too, and cutting at the first one turned
  // every swept host on a subnet into `n:192` — one identity for the lot.
  // A sweep that found no name labels the node with the address, so this is
  // the common case, not a corner of one. It keys on the address instead.
  if (looksLikeAddress(trimmed)) return `a:${trimmed}`;
  // Cutting at the first dot removes a domain suffix — and mangles a MAC.
  // `7456.3c00.0001` becomes `7456`, which every device from that vendor
  // shares, so a network full of one maker's kit collapsed into one node.
  const short = (looksLikeMac(trimmed) ? trimmed : (trimmed.split('.')[0] ?? '')).toLowerCase();
  // A name that is really a serial or an empty string is no identity at all;
  // the address is the better key then.
  return short && short !== 'unknown' ? `n:${short}` : `a:${address.trim()}`;
}

/** The row the way out of a network is drawn on: above the seed, which is row 0. */
const WAY_OUT_DEPTH = -1;

interface Entry {
  key: string;
  name: string;
  vendor?: string | null;
  /** The maker its own description names, for one only a neighbour reported. */
  maker?: string | null;
  address: string;
  klass: DeviceClassName;
  platform: string | null;
  /** The chassis serial, where a device gave one away — CDP carries it in
   *  brackets after the device id. The number an RMA and a support contract
   *  are keyed on, so it is worth landing on the diagram. */
  serial?: string | null;
  /** What the device said it is running. */
  osVersion?: string | null;
  /** What holds several boxes together, where this is not one box. */
  stack?: StackInfo | null;
  /** The HA cluster or vPC/MLAG/VSX pair it is one of. */
  haPair?: HaPair | null;
  /** Its ports, VLANs, routes and spanning tree. */
  inventory?: DeviceInventory;
  /** Which tables of virtual addresses the run read of it. */
  virtualTablesRead?: string[];
  /** Its PTR name. */
  dnsName?: string | null;
  /** Where it says it is, as typed on it. */
  location?: string | null;
  /** The port of its own it was logged in to on, over SSH or telnet, and
   *  the address it was dialled at: a port is one of that address. */
  sshPort?: number | null;
  telnetPort?: number | null;
  dialled?: string;
  /** The part it plays, and why that was decided. */
  role?: InferredRole;
  /** How it was reached, in words an operator reads. */
  via?: string | null;
  /** Where each field came from. */
  evidence?: Record<string, Evidence>;
  /** The addresses on its own interfaces, where it was logged in to; for a
   *  neighbour whose address came from ARP, the MAC's other addresses. */
  interfaces?: { ip: string; interface: string | null }[];
  /** Its chassis MAC, for a device known apart from others of its name
   *  only by it. */
  mac?: string | null;
  /** Known only as the next hop of a default route: an address a routing
   *  table names, which nothing heard and nobody logged in to. False once
   *  anything else reports the same device. */
  wayOut?: boolean;
  /** Whether this run read the device itself: logged in to it or asked it
   *  over SNMP. Not so for one a neighbour or a controller merely describes. */
  read?: boolean;
  /** Why this run's reading of it was cut short and what was not read. */
  incomplete?: Incomplete | null;
  reached: boolean;
  depth: number;
}

/** One end of a discovered link. */
interface LinkEnd {
  key: string;
  iface: string;
}

/** The labels a discovery gives an address row where the interface it is
 *  on was not named (`withInterfaceAddresses`), folded to lower case. */
const DISCOVERY_LABELS: ReadonlySet<string> = new Set(['interface', 'discovered']);

/**
 * Whether two sightings name different chassis.
 *
 * A serial is assigned once at the factory. Two sightings that each carry
 * serials and have none in common are two devices, whatever else they share
 * — an anycast gateway, a VTEP address a pair answers on, a virtual address.
 * One side listing several (a stack) agrees with the other naming any one of
 * them. A side with no serial says nothing either way.
 */
export function serialsDisagree(a: string | null | undefined, b: string | null | undefined): boolean {
  const mine = parseSerials(a ?? '').map((x) => x.toUpperCase());
  const theirs = new Set(parseSerials(b ?? '').map((x) => x.toUpperCase()));
  return mine.length > 0 && theirs.size > 0 && !mine.some((x) => theirs.has(x));
}

/** What a run says of a device it logged in to, for telling it from a drawn one. */
interface MetDevice {
  name: string;
  serial?: string | null;
  sshPort?: number | null;
}

/**
 * Whether the drawn device is another box than one a run logged in to
 * although the two share an address: they answer on different ports of it (a
 * port forward has one box behind each; a drawn device that keeps no port is
 * the one on the usual port), and the host names or the serials say two. A
 * port alone does not: a device may have been given another one since.
 */
export function boxBehindAnotherPort(had: DeviceNodeData, met: MetDevice): boolean {
  if (!met.sshPort || (ownPort(had) ?? USUAL_PORT.ssh) === met.sshPort) return false;
  if (had.serial && met.serial) return serialsDisagree(had.serial, met.serial);
  const theirs = identity(met.name, '');
  const mine = identity(had.hostname ?? '', '');
  return theirs.startsWith('n:') && mine.startsWith('n:') && theirs !== mine;
}

/** Whether the run names the drawn device itself: its serial, or a name the
 *  drawing carries. An address the two share is no word for that. */
export function namesDrawn(had: DeviceNodeData, met: MetDevice): boolean {
  if (parseSerials(had.serial ?? '').length && parseSerials(met.serial ?? '').length) return !serialsDisagree(had.serial, met.serial);
  const theirs = identity(met.name, '');
  return theirs.startsWith('n:') && [had.label, had.hostname, had.dnsName].some((n) => identity(n ?? '', '') === theirs);
}

/** The route everything goes by that no other route is for. */
const isDefaultRoute = (prefix: string): boolean => prefix === '0.0.0.0/0' || prefix === '::/0';

function linkKey(a: LinkEnd, b: LinkEnd): string {
  // Sorted, so the same cable reported from both ends collapses to one link.
  // The interface is part of the key: two switches joined by two cables are
  // two links, and dropping the interface would silently merge them.
  const ends = [`${a.key}/${a.iface}`, `${b.key}/${b.iface}`].sort();
  return ends.join('::');
}

/** The words of a system's description, which no model has in it. */
const DESCRIBES = /[\r\n]|\b(?:version|software|kernel|copyright|release|firmware|compiled|gnu\/linux)\b/i;

/** Whether a drawn device's model is what a neighbour said of its system,
 *  and not a model: text that speaks of software, or the very words the
 *  neighbour's report is kept with, where they are a sentence or have no
 *  number in them. One somebody typed is neither. */
function isNoModel(d: Partial<DeviceNodeData>): boolean {
  const model = d.model?.trim() ?? '';
  if (DESCRIBES.test(model)) return true;
  const said = d.evidence?.platform;
  return said?.source === 'neighbour-report' && said.detail?.trim() === model && (model.includes(',') || !/\d/.test(model));
}

/**
 * Puts each new device that completes a pair already on the page beside the
 * one that stands there, on whichever side has room, and gives those it put.
 * Nothing drawn is moved for it.
 */
function besideTheirPartner(drawn: readonly TopoNode[], added: readonly TopoNode[], links: readonly TopoEdge[], nodeStyle: 'glyph' | 'card' | undefined): TopoNode[] {
  if (drawn.length === 0) return [];
  const standing = laidOut([...drawn]);
  const all = [...standing, ...laidOut([...added])];
  const said = (n: TopoNode) => n.data as DeviceNodeData;
  const pairs = declaredPairs(all.map((n) => ({ id: n.id, label: String(said(n).label ?? ''), hostname: said(n).hostname, stackPair: said(n).stackPair, haPeers: said(n).haPair?.peers })));
  if (pairs.size === 0) return [];
  const stays = new Set(standing.map((n) => n.id));
  const groups = new Map<string, TopoNode[]>();
  for (const n of all) {
    const pair = pairs.get(n.id);
    if (pair) groups.set(pair, [...(groups.get(pair) ?? []), n]);
  }
  const feet = footprintsOf(all, links, nodeStyle);
  const zones = drawn.filter(isZone).map((z) => ({ x: z.position.x, y: z.position.y, w: z.width ?? z.measured?.width ?? 320, h: z.height ?? z.measured?.height ?? 220 }));
  const out: TopoNode[] = [];
  for (const members of groups.values()) {
    const partners = members.filter((n) => stays.has(n.id));
    if (partners.length === 0 || partners.length === members.length) continue;
    const ground = new Ground();
    for (const n of [...standing, ...out]) ground.add(footprintBox(n.position, feet.get(n.id)!));
    // Not into a section the partner is not in.
    for (const z of zones) {
      if (!partners.some((n) => n.position.x + 38 >= z.x && n.position.x + 38 <= z.x + z.w && n.position.y + 38 >= z.y && n.position.y + 38 <= z.y + z.h)) ground.add(z);
    }
    const byId = new Map(members.map((n) => [n.id, n]));
    const ordered = [...members].sort((a, b) => natural(String(said(a).label ?? ''), String(said(b).label ?? '')));
    for (const [id, at] of besideWhatStays(ordered.map((n) => n.id), (id) => stays.has(id), (id) => byId.get(id)!.position, (id) => feet.get(id)!, ground)) {
      const n = byId.get(id)!;
      n.position = at;
      out.push(n);
    }
  }
  return out;
}

export function buildTopology(
  src: TopologySource,
  projectId: string,
  opts: TopologyOptions = {},
): BuiltTopology {
  const include = opts.include?.length ? new Set(opts.include) : null;
  const origin = opts.origin ?? { x: 80, y: 80 };
  const size = drawnSize(opts.nodeStyle);

  // How far each new node was from the seed, kept so the layout can
  // use the crawl's own evidence for the rows rather than a glyph's tier.
  const depthOf = new Map<string, number>();
  // The new switches no evidence gave a part to. Each is drawn with the
  // glyph of its class, which says what it is and not which layer it is in.
  const partUnknown = new Set<string>();
  /** The devices this run read itself, whose distance from the seed is
   *  known; and those that are somebody's way out. */
  const loggedInTo = new Set<string>();
  const waysOut = new Set<string>();
  const entries = new Map<string, Entry>();
  const note = (e: Entry) => {
    const seen = entries.get(e.key);
    // A reached device knows more about itself than a neighbour's report of
    // it, so it wins; otherwise keep the first sighting and fill in blanks.
    if (!seen) entries.set(e.key, e);
    else if (e.reached && !seen.reached) entries.set(e.key, { ...e, depth: Math.min(e.depth, seen.depth) });
    // What a protocol said of a device beats an address a route names.
    else if (seen.wayOut && !e.wayOut) entries.set(e.key, e);
    else if (e.wayOut && !seen.wayOut) return;
    else {
      if (!seen.address && e.address) {
        seen.address = e.address;
        if (e.interfaces?.length) seen.interfaces = e.interfaces;
        if (e.evidence?.addresses) seen.evidence = { ...seen.evidence, addresses: e.evidence.addresses };
      }
      if (!seen.mac && e.mac) seen.mac = e.mac;
      if (seen.klass === 'unknown' && e.klass !== 'unknown') seen.klass = e.klass;
      if (!seen.platform && e.platform) seen.platform = e.platform;
      if (!seen.vendor && e.vendor) seen.vendor = e.vendor;
      if (!seen.maker && e.maker) seen.maker = e.maker;
      // Union, not first-wins. The same stack can arrive twice from two
      // different neighbours, each advertising a different member's serial,
      // and both are true — keeping the first would name one switch in a
      // stack of four and look complete doing it.
      seen.serial = mergeSerials(seen.serial, e.serial) ?? null;
      seen.depth = Math.min(seen.depth, e.depth);
    }
  };

  // ---------------------------------------------------------------- 
  //
  // Two devices of one name. `identity` makes one key of `Switch` and
  // `Switch`, and of `cr1.lon1` and `cr1.ams1`: right for one device seen
  // under two spellings, wrong for two devices nobody has named apart.
  // Devices that were each logged in to, at different addresses, with
  // serials that name different chassis, are different devices whatever
  // they are called: each gets a key of its own, the name and its address.
  // Everything below keys a crawled device with `keyOf` and a neighbour's
  // report with `keyOfReport`, and for every other name both are exactly
  // what `identity` gives.
  const ownKey = new Map<CrawledDevice, string>();
  /** A name's devices, when there are several: each one's key and what tells it from the others. */
  const sharing = new Map<string, { key: string; addresses: Set<string>; serial: string | null | undefined }[]>();
  {
    const byName = new Map<string, CrawledDevice[]>();
    for (const d of src.devices) {
      if (d.reachedBy !== 'ssh' && d.reachedBy !== 'snmp') continue;
      const name = identity(d.hostname, d.address);
      if (!name.startsWith('n:')) continue;
      byName.set(name, [...(byName.get(name) ?? []), d]);
    }
    const apart = (a: CrawledDevice, b: CrawledDevice) => a.address.trim() !== b.address.trim() && serialsDisagree(a.serial, b.serial);
    for (const [name, group] of byName) {
      if (group.length < 2) continue;
      // Sightings nothing tells apart are one device, as they always were.
      const chassis: CrawledDevice[][] = [];
      for (const d of group) {
        const same = chassis.find((c) => c.some((other) => !apart(other, d)));
        if (same) same.push(d);
        else chassis.push([d]);
      }
      if (chassis.length < 2) continue;
      sharing.set(
        name,
        chassis.map((c) => {
          const key = `${name}@${c[0]!.address.trim()}`;
          for (const d of c) ownKey.set(d, key);
          const addresses = new Set(c.flatMap((d) => [d.address, d.probeTarget, ...(d.addresses ?? []).map((a) => a.ip)]).map((a) => a?.trim()).filter((a): a is string => Boolean(a)));
          return { key, addresses, serial: c.map((d) => d.serial).filter(Boolean).join(', ') || null };
        }),
      );
    }
  }
  const keyOf = (d: CrawledDevice): string => ownKey.get(d) ?? identity(d.hostname, d.address);
  /** Which device a report of a name means: for a name several devices
   *  share, the one at an address the report carries, or the one its
   *  serial names; `null` when nothing says which, and the report is of
   *  nobody. Each of them was logged in to and gives the link from its own
   *  side, so nothing is lost by not guessing. */
  const keyOfReport = (name: string, addresses: (string | null | undefined)[], serial?: string | null): string | null => {
    const plain = identity(name, addresses[0] ?? '');
    const several = sharing.get(plain);
    if (!several) return plain;
    const ips = addresses.map((a) => a?.trim()).filter((a): a is string => Boolean(a));
    const byAddress = several.find((c) => ips.some((ip) => c.addresses.has(ip)));
    if (byAddress) return byAddress.key;
    const bySerial = serial ? several.find((c) => c.serial && !serialsDisagree(c.serial, serial)) : undefined;
    return bySerial?.key ?? null;
  };
  // One name, several boxes nobody logged into: access points left with
  // their default name, each on its own switch port. Their reports share a
  // name and nothing else, and folded on the name they were one access
  // point with a cable to every port any of them is on. Reports of a name
  // no reached device has are told apart by their chassis MAC and serial;
  // a report with neither joins the box whose address it gives, or the one
  // heard on the same port (CDP and LLDP from one cable), and otherwise is
  // a box of its own. A name only one box is reported under folds as before.
  const splitKey = new Map<Neighbor, string | null>();
  {
    const reachedKeys = new Set(src.devices.map(keyOf));
    type Sighting = { n: Neighbor; mac: string | null; addresses: string[]; port: string | null };
    type Box = { macs: Set<string>; serial: string | null; addresses: Set<string>; ports: Set<string>; members: Sighting[] };
    const byName = new Map<string, Sighting[]>();
    const sight = (n: Neighbor, reporter: string | null) => {
      const addresses = n.addresses.map((a) => a.ip?.trim()).filter((a): a is string => Boolean(a));
      const plain = identity(n.shortName || n.deviceId, addresses[0] ?? '');
      if (!plain.startsWith('n:') || sharing.has(plain) || reachedKeys.has(plain)) return;
      const port = reporter && n.localInterface ? `${reporter}/${shortInterface(n.localInterface)}` : null;
      byName.set(plain, [...(byName.get(plain) ?? []), { n, mac: macKey(n.chassisId), addresses, port }]);
    };
    for (const d of src.devices) for (const n of namedBy(d)) sight(n, keyOf(d));
    for (const n of src.notVisited) sight(n, null);
    for (const [plain, sightings] of byName) {
      const boxes: Box[] = [];
      const join = (b: Box, s: Sighting) => {
        if (s.mac) b.macs.add(s.mac);
        b.serial = mergeSerials(b.serial, s.n.serial) ?? null;
        for (const a of s.addresses) b.addresses.add(a);
        if (s.port) b.ports.add(s.port);
        b.members.push(s);
      };
      const fresh = (s: Sighting) => {
        const b: Box = { macs: new Set(), serial: null, addresses: new Set(), ports: new Set(), members: [] };
        join(b, s);
        boxes.push(b);
      };
      // First what names a box: its chassis MAC, its serial.
      for (const s of sightings.filter((x) => x.mac || x.n.serial)) {
        const fits = boxes.find((b) => {
          const macClash = s.mac !== null && b.macs.size > 0 && !b.macs.has(s.mac);
          if (macClash || serialsDisagree(b.serial, s.n.serial)) return false;
          return (s.mac !== null && b.macs.has(s.mac)) || (Boolean(s.n.serial) && Boolean(b.serial));
        });
        if (fits) join(fits, s);
        else fresh(s);
      }
      if (boxes.length < 2) continue;
      // Then the rest, by address or by the port they were heard on.
      for (const s of sightings.filter((x) => !x.mac && !x.n.serial)) {
        const fits =
          boxes.find((b) => s.addresses.some((a) => b.addresses.has(a))) ??
          (s.port ? boxes.find((b) => b.ports.has(s.port!)) : undefined);
        if (fits) join(fits, s);
        else if (s.port) fresh(s);
        else splitKey.set(s.n, null);
      }
      boxes.forEach((b, i) => {
        const tag = [...b.macs][0] ?? b.serial ?? [...b.addresses][0] ?? [...b.ports][0] ?? String(i);
        for (const s of b.members) splitKey.set(s.n, `${plain}#${tag}`);
      });
    }
  }
  const reportedKey = (n: Neighbor): string | null =>
    splitKey.has(n) ? splitKey.get(n)! : keyOfReport(n.shortName || n.deviceId, n.addresses.map((a) => a.ip), n.serial);

  /** The addresses two or more of the run's devices have, of the devices
   *  whose tunnels it read: whether such a one is an anycast address is for
   *  the run to say. */
  let shared: Set<string> | undefined;
  const sharedInRun = (): Set<string> => {
    if (shared) return shared;
    const once = new Set<string>();
    shared = new Set();
    for (const d of src.devices) {
      if (!d.virtualTablesRead?.includes('tunnel')) continue;
      for (const ip of new Set((d.addresses ?? []).map((a) => bareAddress(a.ip)))) (once.has(ip) ? shared : once).add(ip);
    }
    return shared;
  };

  const roles = inferRoles(src.devices);
  for (const d of src.devices) {
    // The address a crawl would have a device managed on is one of its own,
    // and not always the one it was dialled at. A port that is not the usual
    // one was proven there and nowhere else: behind a port forward the
    // device's own addresses do not even answer from here.
    const ownPorts = (d.sshPort && d.sshPort !== USUAL_PORT.ssh) || (d.telnetPort && d.telnetPort !== USUAL_PORT.telnet);
    note({
      role: roles.get(d.hostname.trim().toLowerCase()),
      key: keyOf(d),
      name: d.hostname || d.address,
      address: (ownPorts && d.address) || d.probeTarget || d.address,
      dialled: d.address,
      interfaces: d.addresses ?? [],
      klass: d.class,
      platform: d.platform,
      // The maker of the platform the run recognised, where it read the
      // device itself.
      vendor: d.reachedBy !== 'reported' ? (d.vendor?.trim() || null) : null,
      serial: d.serial,
      // What it runs and how it answered, so both reach the device.
      osVersion: d.version,
      // The members and their serials, so a stack can be looked at.
      stack: d.stack,
      haPair: d.ha ?? null,
      inventory: inventoryOf(d, opts.collectedAt ?? Date.now()),
      virtualTablesRead: d.virtualTablesRead,
      dnsName: d.dnsName,
      location: d.location?.trim() || null,
      sshPort: d.sshPort ?? null,
      telnetPort: d.telnetPort ?? null,
      evidence: d.evidence,
      via:
        d.refused
          ? t(d.refused === 'enable' ? 'topology.via.refusedEnable' : d.refused === 'enable-missing' ? 'topology.via.enableMissing' : 'topology.via.refusedLogin')
          : d.reachedBy === 'ssh'
          ? 'Logged in'
          : d.reachedBy === 'snmp'
            ? 'SNMP'
            : SEEN_BY_A_NEIGHBOUR,
      read: d.reachedBy !== 'reported',
      incomplete: readInPart(d),
      // One that refused the login is known as a neighbour is: from
      // outside. Its distance from the seed is what its neighbours give it.
      reached: !d.refused,
      depth: d.refused ? 1 : d.hops,
    });
  }

  // Neighbours, from the devices that reported them and from the leftovers.
  // A device nobody logged into is known only by what a neighbour
  // advertised, and every field says so, naming the neighbour where there
  // is one.
  const fromNeighbor = (n: Neighbor, depth: number, seenBy?: string): Entry | null => {
    const key = reportedKey(n);
    if (key === null) return null;
    // The next hop of a default route is an address a routing table names.
    // Nothing advertised it, so nothing is said of its name or its model,
    // and it sits above everything the crawl walked, not a row below the
    // device that named it.
    if (isWayOut(n)) {
      const named: Evidence = { source: 'default-route', ...(seenBy ? { seenBy } : {}) };
      return {
        key,
        name: n.shortName || n.deviceId,
        vendor: n.vendor,
        address: n.addresses[0]?.ip ?? '',
        klass: n.class,
        platform: null,
        evidence: { class: named, addresses: named },
        via: t('topology.via.defaultRoute'),
        wayOut: true,
        reached: false,
        depth: WAY_OUT_DEPTH,
      };
    }
    const said: Evidence = { source: 'neighbour-report', ...(seenBy ? { seenBy } : {}), detail: n.platform ?? '' };
    // An address the neighbour did not advertise, read from another device's
    // table for its MAC, says which kind of table; the MAC's other addresses
    // are kept beside it.
    const fromTable = n.addressSource === 'arp' || n.addressSource === 'mac_table' ? n.addressSource : null;
    const addresses: Evidence = fromTable
      ? { source: fromTable, ...(seenBy ? { seenBy } : {}), detail: n.chassisId ?? n.peerMac ?? '' }
      : said;
    return {
      key,
      name: n.shortName || n.deviceId,
      vendor: n.vendor,
      maker: makerNamed(n.platform) ?? makerNamed(n.version),
      address: n.addresses[0]?.ip ?? '',
      ...(fromTable ? { interfaces: n.addresses.slice(1).map((a) => ({ ip: a.ip, interface: a.interface })) } : {}),
      ...(splitKey.get(n) && n.chassisId ? { mac: n.chassisId } : {}),
      klass: n.class,
      // What says it is an access point or a controller says its role.
      ...(n.class === 'access-point' || n.class === 'wireless-controller' ? { role: WIRELESS } : {}),
      platform: n.platform,
      serial: n.serial,
      evidence: { hostname: said, class: said, platform: said, addresses, ...(n.serial ? { serial: said } : {}) },
      reached: false,
      depth,
    };
  };
  const noteReport = (e: Entry | null) => {
    if (e) note(e);
  };
  for (const d of src.devices) for (const n of namedBy(d)) noteReport(fromNeighbor(n, d.hops + 1, d.hostname));
  for (const n of src.notVisited) noteReport(fromNeighbor(n, 1));

  // Who administers whom over the network, where neither end named a port:
  // a firewall its managed switch, a controller its access point. A relation
  // and not a cable, kept apart from the links.
  const relations = new Map<string, { by: string; of: string; how: Neighbor['discoveredBy'] }>();
  for (const d of src.devices) {
    const by = keyOf(d);
    for (const n of d.managed ?? []) {
      const of = reportedKey(n);
      if (of === null || of === by) continue;
      relations.set(`${by}>${of}`, { by, of, how: n.discoveredBy });
    }
  }
  /** The chassis MAC a neighbour reported for each device, as it wrote it. */
  const chassisOf = new Map<string, string>();
  {
    const heard = (n: Neighbor) => {
      const key = reportedKey(n);
      if (key !== null && macKey(n.chassisId) && !chassisOf.has(key)) chassisOf.set(key, n.chassisId!);
    };
    for (const d of src.devices) for (const n of namedBy(d)) heard(n);
    for (const n of src.notVisited) heard(n);
  }

  // Which bundle each member port belongs to, per device. Two
  // switches joined by two cables in a LAG are one logical link, and a
  // diagram that draws two says there are two failure domains where there is
  // one. Observation, not inference: this is the switch's own etherchannel
  // table, which is what is wanted instead of guessing from port
  // numbers.
  const bundleOf = new Map<string, Map<string, { name: string; members: string[] }>>();
  for (const d of src.devices) {
    const key = keyOf(d);
    const map = new Map<string, { name: string; members: string[] }>();
    for (const pc of d.portChannels ?? []) {
      for (const m of pc.members) map.set(shortInterface(m), { name: pc.name, members: pc.members });
    }
    if (map.size) bundleOf.set(key, map);
  }

  // Links, before filtering, so a dropped endpoint can be counted.
  // A link no protocol showed — read from an interface description, or
  // entered by hand — keeps saying so on the diagram.
  type Unseen = 'description' | 'manual';
  /** `wayOut`: the far end is the next hop of the near end's default route. */
  type Link = { a: LinkEnd; b: LinkEnd; /** The member ports at each end, where it is a port-channel. */ members?: { a: string[]; b: string[] }; unseen?: Unseen; wayOut?: boolean; /** Known only by the subnet its ends share. */ subnet?: boolean };
  const withPort = (ports: readonly string[], port: string | null | undefined): string[] => {
    const p = shortInterface(port ?? '');
    return !p || ports.some((x) => shortInterface(x) === p) ? [...ports] : [...ports, p];
  };
  const links = new Map<string, Link>();
  for (const d of src.devices) {
    const from = keyOf(d);
    for (const n of d.neighbors) {
      const to = reportedKey(n);
      if (to === null || to === from) continue;
      if (isWayOut(n)) {
        // Always written from the device towards its way out, which is the
        // direction it forwards in.
        const end: Link = { a: { key: from, iface: n.localInterface ?? '' }, b: { key: to, iface: '' }, wayOut: true };
        if (!links.has(linkKey(end.a, end.b))) links.set(linkKey(end.a, end.b), end);
        continue;
      }
      const unseen: Unseen | undefined = n.discoveredBy === 'description' || n.discoveredBy === 'manual' ? n.discoveredBy : undefined;
      // A cable folds into a bundle when either end's table says its port
      // is aggregated — either, because a crawl often reaches only one of
      // the two switches, and the reached one's table must also fold the
      // unreached side's raw reports or the diagram draws the LAG twice.
      // Where only one table answered, the other end's port-channel has no
      // name here: it is not the near one's, since each device numbers its
      // own. It is left unnamed, which also keeps the two directions
      // collapsing to one key, with the ports the reports name kept as the
      // members seen there.
      const nearBundle = bundleOf.get(from)?.get(shortInterface(n.localInterface ?? ''));
      const farBundle = bundleOf.get(to)?.get(shortInterface(n.remoteInterface ?? ''));
      if (nearBundle || farBundle) {
        const end: Link = {
          a: { key: from, iface: nearBundle?.name ?? '' },
          b: { key: to, iface: farBundle?.name ?? '' },
          ...(unseen ? { unseen } : {}),
        };
        const held = links.get(linkKey(end.a, end.b));
        // The members seen so far, whichever way round the report was.
        const before = held?.members && (held.a.key === from ? held.members : { a: held.members.b, b: held.members.a });
        end.members = {
          a: withPort(nearBundle?.members ?? before?.a ?? [], n.localInterface),
          b: withPort(farBundle?.members ?? before?.b ?? [], n.remoteInterface),
        };
        links.set(linkKey(end.a, end.b), end);
        continue;
      }
      const end: Link = {
        a: { key: from, iface: n.localInterface ?? '' },
        b: { key: to, iface: n.remoteInterface ?? '' },
        ...(unseen ? { unseen } : {}),
        ...(n.discoveredBy === 'subnet' ? { subnet: true } : {}),
      };
      links.set(linkKey(end.a, end.b), end);
    }
  }

  // One more fold, by address. A switch reached over SNMP reports its sysName,
  // which is not always the name it advertises over LLDP — "sw1" against
  // "SW1.corp.local" folds already, but "LAB-ACC-SW" against "USW-Lite-8-PoE"
  // does not, and the same device would be drawn twice. Two things holding one
  // address are one thing.
  const byAddress = new Map<string, string>();
  const merged = new Map<string, string>();
  // A device somebody reached first, then one a protocol named, and last
  // an address known only because a route names it.
  const standing = (e: Entry) => (e.reached ? 2 : e.wayOut ? 0 : 1);
  for (const e of [...entries.values()].sort((a, b) => standing(b) - standing(a))) {
    if (!e.address) continue;
    const seen = byAddress.get(e.address);
    if (seen === undefined) {
      byAddress.set(e.address, e.key);
      continue;
    }
    // Unless their serials say they are two chassis. An address can be
    // shared on purpose — an anycast gateway, the address a pair answers
    // on — and devices that share one were all drawn as the first of them,
    // with every one's links on it.
    if (serialsDisagree(entries.get(seen)?.serial, e.serial)) continue;
    // Keep the entry that was actually reached; it knows more about itself.
    merged.set(e.key, seen);
    const keep = entries.get(seen);
    const drop = entries.get(e.key);
    if (keep && drop) {
      if (keep.klass === 'unknown' && drop.klass !== 'unknown') keep.klass = drop.klass;
      if (!keep.platform && drop.platform) keep.platform = drop.platform;
      if (!keep.vendor && drop.vendor) keep.vendor = drop.vendor;
      keep.depth = Math.min(keep.depth, drop.depth);
    }
    entries.delete(e.key);
  }
  // Links pointed at a folded entry follow it, or they dangle against a node
  // that is no longer there.
  if (merged.size > 0) {
    const follow = (k: string) => merged.get(k) ?? k;
    const rebuilt = new Map<string, Link>();
    for (const { a, b, ...rest } of links.values()) {
      const end: Link = {
        ...rest,
        a: { key: follow(a.key), iface: a.iface },
        b: { key: follow(b.key), iface: b.iface },
      };
      if (end.a.key === end.b.key) continue;
      // A cable a protocol heard is not replaced by a route's word for it.
      const held = rebuilt.get(linkKey(end.a, end.b));
      if (held && end.wayOut && !held.wayOut) continue;
      rebuilt.set(linkKey(end.a, end.b), end);
    }
    links.clear();
    for (const [k, v] of rebuilt) links.set(k, v);
    for (const [k, r] of [...relations]) {
      relations.delete(k);
      const next = { ...r, by: follow(r.by), of: follow(r.of) };
      if (next.by !== next.of) relations.set(`${next.by}>${next.of}`, next);
    }
    for (const [k, mac] of [...chassisOf]) {
      if (merged.has(k) && !chassisOf.has(follow(k))) chassisOf.set(follow(k), mac);
    }
  }
  /** Who says it manages each device, by name. */
  const managedByOf = new Map<string, string>();
  for (const r of relations.values()) {
    const name = entries.get(r.by)?.name;
    if (!name) continue;
    const had = managedByOf.get(r.of);
    if (!had?.split(', ').includes(name)) managedByOf.set(r.of, had ? `${had}, ${name}` : name);
  }
  /** Whose way out each such address is, by name. */
  const wayOutOf = new Map<string, string[]>();
  for (const l of links.values()) {
    if (!l.wayOut) continue;
    const name = entries.get(l.a.key)?.name;
    if (name && !wayOutOf.get(l.b.key)?.includes(name)) wayOutOf.set(l.b.key, [...(wayOutOf.get(l.b.key) ?? []), name]);
  }

  // Which way is out, per device. Collected before layout because
  // the link loop below needs it, and keyed by address because that is what
  // a default route names — a next hop is an address, not a hostname.
  // Every next hop: two providers at equal cost are two ways out.
  const nextHopsOf = new Map<string, string[]>();
  for (const d of src.devices) {
    const hops = defaultNextHops(d);
    if (hops.length) nextHopsOf.set(keyOf(d), hops);
  }
  /** The entry that owns an address, so a next hop can name a device. */
  const ownerOfAddress = new Map<string, string>();
  for (const d of src.devices) {
    const key = keyOf(d);
    for (const a of [d.address, ...(d.addresses ?? []).map((x) => x.ip)]) {
      const ip = a?.trim();
      if (ip && !ownerOfAddress.has(ip)) ownerOfAddress.set(ip, key);
    }
  }
  /** And the device heard at an address nobody logged in to: a default
   *  route points at a router whether or not the crawl got into it. Only
   *  for which way a link points; a routed hop is still drawn between
   *  devices that were each read. */
  const heardAtAddress = new Map<string, string>();
  {
    const heard = (n: Neighbor) => {
      const key = reportedKey(n);
      if (key === null) return;
      for (const a of n.addresses) {
        const ip = a.ip?.trim();
        if (ip && !heardAtAddress.has(ip)) heardAtAddress.set(ip, merged.get(key) ?? key);
      }
    };
    for (const d of src.devices) for (const n of namedBy(d)) heard(n);
    for (const n of src.notVisited) heard(n);
  }
  /** Whether a default route of the device filed under `from` names an
   *  address of the device filed under `to`. */
  const forwardsTo = (from: string, to: string): boolean =>
    (nextHopsOf.get(from) ?? []).some((hop) => (ownerOfAddress.get(hop) ?? heardAtAddress.get(hop)) === to);

  // Everything each device of this crawl is known by. A firewall's own
  // tables list the switches and access points on its network beside the
  // printers, and a switch's MAC table holds its neighbours' addresses: a
  // sighting of one of these is that device, not another thing to draw.
  const followed = (k: string) => merged.get(k) ?? k;
  const knownAs = new Map<string, string>();
  const claim = (ids: string[], key: string | null) => {
    if (key === null) return;
    for (const id of ids) if (!knownAs.has(id)) knownAs.set(id, followed(key));
  };
  for (const d of src.devices) claim(deviceIdentifiers(d), keyOf(d));
  for (const d of src.devices) for (const n of namedBy(d)) claim(neighborIdentifiers(n), reportedKey(n));
  for (const n of src.notVisited) claim(neighborIdentifiers(n), reportedKey(n));
  /** The crawled device filed under each key, for what it says of its own ports. */
  const crawledByKey = new Map<string, CrawledDevice>();
  for (const d of src.devices) {
    const key = followed(keyOf(d));
    if (!crawledByKey.has(key)) crawledByKey.set(key, d);
  }
  /** Every address a default route of this crawl points at. */
  const gateways = new Set<string>();
  for (const d of src.devices) {
    const viaDefault = (d.routes ?? []).filter((r) => isDefaultRoute(r.prefix)).flatMap((r) => r.nextHops);
    for (const hop of [...defaultNextHops(d), ...viaDefault]) {
      if (hop?.trim()) gateways.add(hop.trim());
    }
  }

  const placed = [...entries.values()].filter((e) => !include || include.has(e.klass));
  const placedKeys = new Set(placed.map((e) => e.key));

  // A device already on the diagram is the same device found again. It keeps
  // its node and its position; only what the crawl newly knows is written.
  const alreadyDrawn = new Map<string, string>();
  /** What that node already carries, for the fields that merge rather than
   *  overwrite — a serial list being the one that must. */
  const alreadyDrawnData = new Map<string, DeviceNodeData>();
  for (const n of opts.existingNodes ?? []) {
    const key = identityOfNode(n);
    if (key) {
      alreadyDrawn.set(key, n.id);
      alreadyDrawnData.set(key, n.data as DeviceNodeData);
    }
  }

  // The same nodes again, indexed by *every* identifier they carry
  // rather than by the one canonical key. This is what lets a device the
  // sweep placed be recognised as the device a switch reports on a port.
  // First writer wins, so an earlier node is never stolen by a later one
  // that happens to share an address.
  const drawnByAnyKey = new Map<string, string>();
  const drawnDataById = new Map<string, DeviceNodeData>();
  for (const n of opts.existingNodes ?? []) {
    drawnDataById.set(n.id, n.data as DeviceNodeData);
    for (const key of identitiesOfNode(n)) {
      if (!drawnByAnyKey.has(key)) drawnByAnyKey.set(key, n.id);
    }
  }
  // And by the chassis MAC a neighbour once reported for it, after every
  // key above: a later run may see the device by that MAC alone, on a port
  // or in a firewall's list. Looked up here only. A sweep goes by
  // `identitiesOfNode`, where a device's MAC is the one an interface of it
  // answers with.
  for (const n of opts.existingNodes ?? []) {
    if (n.type !== 'device') continue;
    const chassis = macKey((n.data as DeviceNodeData).chassisMac);
    if (chassis && !drawnByAnyKey.has(`m:${chassis}`)) drawnByAnyKey.set(`m:${chassis}`, n.id);
  }
  /** The node already drawn for any of these identifiers, if there is one. */
  const findDrawn = (keys: (string | null)[]): string | undefined => {
    for (const key of keys) {
      if (!key) continue;
      const hit = drawnByAnyKey.get(key);
      if (hit) return hit;
    }
    return undefined;
  };

  /**
   * The node already drawn at this sighting's address — if it can be the
   * same device.
   *
   * An address is the weakest of the keys, and a drawn device lists every
   * address on its interfaces, shared ones included. So two things overrule
   * it: serials that name different chassis; and, where the address is not
   * the one the drawn device is managed on, a name of its own that differs.
   * A device drawn under one name and reported under another *at its
   * management address* is still the same device — that is what this lookup
   * is for.
   */
  const drawnAtAddress = (e: Entry): string | undefined => {
    const address = e.address?.trim();
    if (!address) return undefined;
    const hit = drawnByAnyKey.get(`a:${address}`);
    if (!hit) return undefined;
    const had = drawnDataById.get(hit);
    if (!had) return hit;
    if (serialsDisagree(had.serial, e.serial)) return undefined;
    if (e.read && boxBehindAnotherPort(had, e)) return undefined;
    const bare = (a: string) => a.trim().split('/')[0]!.trim();
    const primary = had.addresses?.find((a) => a.isPrimary)?.address ?? had.addresses?.[0]?.address ?? '';
    if (bare(primary) !== address) {
      const theirs = identity(e.name, '');
      const mine = [had.label, had.hostname].map((n) => identity(n ?? '', '')).filter((k) => k.startsWith('n:'));
      if (theirs.startsWith('n:') && mine.length > 0 && !mine.includes(theirs)) return undefined;
    }
    return hit;
  };

  const bareAddress = (a: string) => a.trim().split('/')[0]!.trim();
  /** A drawn device found by name, if it can be this sighting's device. */
  const byName = (id: string | undefined, e: Entry): string | undefined => {
    if (id === undefined) return undefined;
    const had = drawnDataById.get(id);
    if (had && e.read && boxBehindAnotherPort(had, e)) return undefined;
    if (!had || !serialsDisagree(had.serial, e.serial)) return id;
    const address = e.address?.trim();
    return address && (had.addresses ?? []).some((a) => bareAddress(a.address ?? '') === address) ? id : undefined;
  };
  /** The drawn device whose serial is this sighting's. */
  const drawnBySerial = (e: Entry): string | undefined => {
    if (!e.serial) return undefined;
    for (const [id, had] of drawnDataById) {
      if (had.serial && !serialsDisagree(had.serial, e.serial)) return id;
    }
    return undefined;
  };
  /** The keys of devices that share their name with another of this run. */
  const sharedKeys = new Set([
    ...[...sharing.values()].flatMap((several) => several.map((c) => c.key)),
    ...[...splitKey.values()].filter((k): k is string => k !== null),
  ]);

  // In the order of how far each device is from the seed. Where each one
  // stands is settled once every device and link of the run is known, by
  // the arrangement at the end of this; until then all stand at the start.
  const byDepth = new Map<number, Entry[]>();
  for (const e of placed) {
    const row = byDepth.get(e.depth) ?? [];
    row.push(e);
    byDepth.set(e.depth, row);
  }

  const nodeFor = new Map<string, string>();
  const nodes: TopoNode[] = [];
  const edgesFromAttached: TopoEdge[] = [];
  const updated: { id: string; data: Partial<DeviceNodeData> }[] = [];
  /** Devices this run read in part, by node id. */
  const partial = new Set<string>();
  /** Devices this run read to their end, by node id: what they report of
   *  their neighbours is all of it. One read over SNMP that named none may
   *  have no table of them. */
  const full = new Set<string>();
  /** Those of them that named a neighbour themselves. */
  const speaks = new Set<string>();
  /** Those of them no neighbour table was read of. */
  const notAsked = new Set<string>();
  const routesRead = new Set<string>();
  const noteReading = (id: string, e: Entry) => {
    if (e.incomplete) partial.add(id);
    else if (e.read) {
      const d = crawledByKey.get(e.key);
      if (e.via !== 'SNMP' || (d?.neighbors.length ?? 0) > 0) full.add(id);
      if (d && !hearsNeighbours(d)) notAsked.add(id);
      if (d?.routes?.length) routesRead.add(id);
      if (d && !d.namesNoNeighbour && d.neighbors.some((n) => n.discoveredBy === 'cdp' || n.discoveredBy === 'lldp')) speaks.add(id);
    }
  };
  /** The switches of this run, by the key each is filed under, that were
   *  not read to their end: seen by a neighbour alone, or cut short. */
  const switchesUnread = new Set([...entries.values()].filter((e) => e.klass === 'switch' && (!e.read || e.incomplete)).map((e) => e.key));
  /** What this run judged a device on: a switch's part is where it sits
   *  among the others, so it is not settled until those it is cabled to
   *  have been read as well. */
  const readingOf = (e: Entry): keyof typeof JUDGED => {
    if (!e.read || e.incomplete) return 'part';
    // SNMP gives no spanning tree and no port modes, and often no class.
    if (e.via === 'SNMP') return 'snmp';
    if (e.klass !== 'switch') return 'whole';
    const unread = cabledNeighbours(crawledByKey.get(e.key) ?? { neighbors: [] }).some((n) => {
      const key = reportedKey(n);
      return key !== null && switchesUnread.has(followed(key));
    });
    return unread ? 'alone' : 'whole';
  };
  /** What a new device keeps of how it was judged, where more is to be read of it. */
  const judgedFrom = (e: Entry): Partial<DeviceNodeData> => {
    const reading = readingOf(e);
    // What a neighbour names it as settles anything but these three.
    const refined = e.klass === 'switch' || e.klass === 'router' || e.klass === 'unknown';
    if (e.wayOut || reading === 'whole' || !refined) return {};
    return { judgedOn: { reading, ...(e.role ? { role: ROLE_LABEL[e.role.role] } : {}), deviceType: glyphFor(e.klass, e.role?.role) } };
  };
  const mainAddresses: BuiltTopology['mainAddresses'] = [];
  const older: BuiltTopology['older'] = new Map();
  const rejudged: BuiltTopology['rejudged'] = [];
  const locations: { id: string; location: string }[] = [];
  const ports: BuiltTopology['ports'] = [];
  for (const [depth, row] of [...byDepth.entries()].sort((a, b) => a[0] - b[0])) {
    row.sort((a, b) => a.name.localeCompare(b.name));
    row.forEach((e) => {
      // The same multi-key lookup the attached devices got.
      // Keyed on one canonical string, `LAB-CORE-SW1` never recognised the
      // `192.168.77.7` a sweep had already drawn, so the crawl kept both --
      // which is the "disconnected" diagram, reported twice.
      // A name is the weakest way to find a device again, and it is not
      // enough where the drawn device's serial names a different chassis
      // and this address is none of its own: that is another device of
      // the same name (another site's `Switch`), and taking it for the
      // drawn one wrote its address and serial onto it. For a name that
      // several devices of this run share, a name finds nothing at all:
      // each is found by its address, or by its serial.
      const seen = sharedKeys.has(e.key)
        ? (drawnAtAddress(e) ?? drawnBySerial(e) ?? (macKey(e.mac) ? findDrawn([`m:${macKey(e.mac)}`]) : undefined))
        : (byName(alreadyDrawn.get(e.key), e) ??
          byName(findDrawn([e.key]), e) ??
          drawnAtAddress(e) ??
          byName(findDrawn([identity(e.name, '')]), e));
      if (seen) {
        nodeFor.set(e.key, seen);
        if (e.location) locations.push({ id: seen, location: e.location });
        // Only what a crawl can newly establish. The label is left alone: a
        // name someone corrected by hand should not be overwritten by the one
        // a neighbour advertises.
        const patch: Partial<DeviceNodeData> = {};
        noteReading(seen, e);
        const drawnData = drawnDataById.get(seen) ?? alreadyDrawnData.get(e.key);
        if (speaks.has(seen) && !drawnData?.namesNeighbours) patch.namesNeighbours = true;
        /** What this run has of a device an earlier run read is only what
         *  a neighbour or a controller says of it: it fills what is blank
         *  and replaces nothing. The Dashboard is no neighbour: it is where
         *  its devices are managed, and what it says of them is current. */
        const managedThere = !e.read && Object.values(e.evidence ?? {}).some((x) => x.source === DASHBOARD);
        const onlySaid = !e.read && !managedThere && readBefore(drawnData);
        // Its own interface addresses join the ones it has; the address
        // it is managed on is the primary. What was typed stays.
        const before = drawnData?.addresses;
        if ((e.address || e.interfaces?.length) && !(onlySaid && before?.length)) {
          const interfaces = e.interfaces ?? [];
          const main = before?.find((a) => a.isPrimary)?.address ?? before?.[0]?.address ?? '';
          // The address its checks and logins use is not moved because
          // this run came to the device by another of its addresses, or
          // prefers its loopback: it stays while it is still the
          // device's, and while nothing read says that it is not. The
          // other is offered. A device known only by what a neighbour
          // said is managed from the address that was dialled.
          const listed = interfaces.some((i) => bareAddress(i.ip) === bareAddress(main));
          const stays =
            Boolean(main) && Boolean(e.address) && bareAddress(main) !== bareAddress(e.address) && !managedThere &&
            !heardOf(drawnData) &&
            (listed || Boolean(e.incomplete) || interfaces.length === 0);
          const next = withInterfaceAddresses(before, stays ? '' : e.address, stays ? [...interfaces, { ip: e.address, interface: null }] : interfaces, uid, { dialled: Boolean(e.read) });
          if (!sameAddresses(next, before)) patch.addresses = next;
          if (stays && e.read) {
            mainAddresses.push({ id: seen, was: bareAddress(main), now: bareAddress(e.address), addresses: next.map((a) => ({ ...a, isPrimary: bareAddress(a.address) === bareAddress(e.address) })), ports: {} });
          }
        }
        // The port it was logged in to on, where the device is not dialled
        // there. It is the port of the address that was dialled, so it goes
        // with that address: with the row that moves the device to it, or
        // with the offer to; and by itself only onto a device that is
        // managed on that very address.
        for (const [over, port] of [['ssh', e.sshPort], ['telnet', e.telnetPort]] as const) {
          if (!port || port === (ownPort(drawnData, over) ?? USUAL_PORT[over])) continue;
          const at = bareAddress(e.dialled ?? e.address);
          const mainOf = (list: readonly NodeAddress[] | undefined) => bareAddress(list?.find((a) => a.isPrimary)?.address ?? list?.[0]?.address ?? '');
          const written = { [over === 'ssh' ? 'sshPort' : 'telnetPort']: port === USUAL_PORT[over] ? undefined : port };
          const offered = mainAddresses.find((m) => m.id === seen && m.now === at);
          if (mainOf(before) === at) ports.push({ id: seen, over, port, same: drawnData !== undefined && namesDrawn(drawnData, e) });
          else if (mainOf(patch.addresses) === at) Object.assign(patch, written);
          else if (offered) Object.assign(offered.ports, written);
        }
        // An earlier version wrote the maker where no model was read, or a
        // neighbour's whole description of the device: that is no model, and
        // gives way to one that is, or to none.
        const drawnModel = drawnData?.model?.trim();
        const noModel = Boolean(drawnModel) && (drawnModel!.toLowerCase() === e.vendor?.trim().toLowerCase() || isNoModel(drawnData!));
        if (e.platform && !(onlySaid && drawnModel && !noModel)) patch.model = e.platform;
        else if (!e.platform && noModel) patch.model = undefined;
        // The maker of the platform it was recognised as, or the one its own
        // description names where only a neighbour spoke of it; where nobody
        // has written one.
        if (maker(e) && !(drawnDataById.get(seen)?.vendor ?? alreadyDrawnData.get(e.key)?.vendor)?.trim()) patch.vendor = maker(e)!;
        // The OS the device reported and how it was reached. Both
        // were known and both were thrown away.
        //
        // The hostname too, and it earns its place twice over: the label is
        // deliberately left alone so a name someone corrected survives a
        // re-crawl, which means a switch the sweep drew as `192.168.77.7`
        // has the crawl's name nowhere — and `switchPort` on the hosts
        // hanging off it names it `ACC-SW1`. Without this the two never meet
        // and the layout cannot tell what is plugged into what.
        if (e.name && !looksLikeAddress(e.name) && !(onlySaid && drawnData?.hostname?.trim())) patch.hostname = e.name;
        if (e.osVersion && !(onlySaid && drawnData?.osVersion?.trim())) patch.osVersion = e.osVersion;
        Object.assign(patch, onlySaid && drawnData?.stackKind ? {} : stackFields(e.stack));
        if (e.haPair && !(onlySaid && drawnData?.haPair)) patch.haPair = { kind: e.haPair.kind, name: e.haPair.name ?? null, peers: e.haPair.peers };
        // A reading that was cut short does not replace a fuller one: where
        // an earlier run read a table this one came back without, the
        // earlier reading stays whole, with its own date, and the note on
        // the device says so. One that lost nothing is the newer reading.
        // Nor does one that brought none of the tables back: the device
        // was read, and the time it was read is kept beside the earlier
        // tables, each with its own time. A whole reading that brought
        // some of them replaces those, and the ones it came back without
        // stay as they were read.
        const earlier = drawnDataById.get(seen)?.inventory;
        if (e.read && e.inventory && earlier && e.inventory.collectedAt < earlier.collectedAt) older.set(seen, { read: e.inventory.collectedAt, held: earlier.collectedAt });
        const less = Boolean(earlier && hasLess(e.inventory, earlier));
        const keptEarlier = less && Boolean(e.incomplete || holdsNoTables(e.inventory));
        if (keptEarlier && earlier && e.inventory && e.inventory.collectedAt > (earlier.readAt ?? earlier.collectedAt)) {
          patch.inventory = { ...earlier, readAt: e.inventory.collectedAt };
        } else if (e.inventory && !keptEarlier) patch.inventory = less && earlier ? withEarlierTables(e.inventory, earlier) : e.inventory;
        // The addresses it answers for and does not own go by the tables
        // they come from, whichever of the readings the rest is taken from.
        if (patch.inventory && e.inventory && earlier) {
          const listed = new Set((patch.addresses ?? before ?? []).map((a) => bareAddress(a.address)));
          patch.inventory = withVirtuals(patch.inventory, virtualsAfter(e.inventory.virtualAddresses, e.virtualTablesRead, earlier.virtualAddresses, {
            has: (address) => listed.has(address),
            judged: (address) => sharedInRun().has(address),
          }));
        }
        if (e.incomplete) {
          const now = { reason: e.incomplete.reason, notRead: e.incomplete.notRead ?? [], ...(keptEarlier ? { keptEarlier: true } : {}) };
          if (JSON.stringify(drawnDataById.get(seen)?.readInPart ?? null) !== JSON.stringify(now)) patch.readInPart = now;
        } else if (e.read && drawnDataById.get(seen)?.readInPart) {
          // Read in full this time: the note goes. An undefined in a patch
          // removes the field.
          patch.readInPart = undefined;
        }
        if (e.dnsName) patch.dnsName = e.dnsName;
        // Newer evidence replaces older per field; what this crawl
        // did not read keeps its earlier source. A route naming an address
        // is no reading of the device at it, and only fills what is blank.
        if (e.evidence && Object.keys(e.evidence).length > 0) {
          const before = drawnDataById.get(seen)?.evidence ?? alreadyDrawnData.get(e.key)?.evidence ?? {};
          const next = e.wayOut || onlySaid ? { ...e.evidence, ...before } : { ...before, ...e.evidence };
          const same = Object.keys(next).length === Object.keys(before).length && Object.entries(next).every(([k, v]) => before[k] === v);
          if (!same) patch.evidence = next;
        }
        // A role only where nobody has written one; the glyph a person
        // chose is left alone.
        //
        // One judged on less than this run has read is judged again, and
        // so is the shape that was drawn for it; each only while it still
        // is what a run made it.
        const judged = drawnData?.judgedOn;
        const reading = readingOf(e);
        const roleNow = e.role ? ROLE_LABEL[e.role.role] : undefined;
        // SNMP has too little to take a role back or draw another shape: it
        // names a role where there is none, and a login settles it.
        const names = !drawnData?.role && roleNow;
        if (judged && reading === 'snmp') {
          if (!e.wayOut && names && !judged.role && JUDGED[judged.reading] <= JUDGED.snmp) {
            patch.role = roleNow;
            patch.roleEvidence = e.role ? roleReasons(e.role, true) : undefined;
            patch.judgedOn = { reading, role: roleNow, deviceType: judged.deviceType };
          }
        } else if (judged && !e.wayOut && (JUDGED[reading] > JUDGED[judged.reading] || (reading === judged.reading && names))) {
          const glyph = glyphFor(e.klass, e.role?.role);
          if (drawnData?.role === judged.role) {
            if (roleNow !== judged.role) patch.role = roleNow;
            patch.roleEvidence = e.role ? roleReasons(e.role, reading !== 'part') : undefined;
          }
          if (drawnData?.deviceType === judged.deviceType && glyph !== judged.deviceType) patch.deviceType = glyph;
          patch.judgedOn = reading === 'whole' ? undefined : { reading, ...(roleNow ? { role: roleNow } : {}), deviceType: glyph };
        } else if (e.role && !drawnData?.role) {
          patch.role = roleNow;
          patch.roleEvidence = roleReasons(e.role, reading !== 'part');
          if (reading !== 'whole' && drawnData) patch.judgedOn = { reading, role: roleNow, deviceType: drawnData.deviceType };
        }
        // Read whole, as when it was drawn, and judged otherwise now.
        if (!judged && reading === 'whole' && e.role && e.read && !e.wayOut && !onlySaid && drawnData && !older.has(seen)) {
          const again = judgedAgain(drawnData, e.klass, e.role);
          if (again) rejudged.push({ id: seen, role: ROLE_LABEL[e.role.role], ...again });
        }
        // A drawn device a route merely names keeps whatever found it, and
        // one that was read says so after a neighbour names it.
        // One the assistant drew keeps saying so while it lists an address
        // this run did not read on it: that address is still the
        // assistant's word, and no saved login goes there for it.
        const readHere = new Set([e.address, ...(e.interfaces ?? []).map((i) => i.ip)].map((a) => bareAddress(a ?? '')));
        const stillTheAssistants = drawnData?.discoveredVia === 'Assistant' && !(e.read && (before ?? []).every((a) => readHere.has(bareAddress(a.address))));
        if (e.via && !e.wayOut && !onlySaid && !stillTheAssistants && !(managedThere && readBefore(drawnData))) patch.discoveredVia = e.via;
        const hadData = drawnDataById.get(seen);
        const chassis = chassisOf.get(e.key);
        if (chassis && !macKey(hadData?.chassisMac)) patch.chassisMac = chassis;
        const managedBy = managedByOf.get(e.key);
        if (managedBy && hadData?.managedBy !== managedBy) patch.managedBy = managedBy;
        // Merged with whatever is already on the node, so a re-crawl that
        // reaches a stack through a different neighbour adds a member rather
        // than replacing the one already recorded.
        if (e.serial) {
          // By node id, because the node may have been found by an address or
          // a name rather than by this entry's own key.
          const already = drawnDataById.get(seen)?.serial ?? alreadyDrawnData.get(e.key)?.serial;
          patch.serial = mergeSerials(already, e.serial);
        }
        if (Object.keys(patch).length > 0) updated.push({ id: seen, data: patch });
        return;
      }
      const id = uid();
      nodeFor.set(e.key, id);
      noteReading(id, e);
      if (e.location) locations.push({ id, location: e.location });
      // "Ubiquiti device" beats "7456.3c00.0001" on a diagram. The identity
      // key stays the MAC, so two devices from the same maker remain two
      // devices — only what is drawn changes.
      const label = looksLikeMac(e.name) && e.vendor ? `${e.vendor} device` : e.name;
      const data: DeviceNodeData = {
        label,
        // A role, where the evidence decided one, draws with its own
        // glyph, so arranging top to bottom puts it on its row.
        //
        // **unless the class is more specific than the role.** A
        // controller and an access point share the `wireless` role, which is
        // right for layout and wrong for the picture — one role maps to one
        // glyph, so every AP was drawn as a controller while `CLASS_GLYPH`
        // held the correct answer and was never asked. The role is kept; only
        // the glyph defers to the class.
        // The way out draws as the cloud a provider is drawn with: nobody
        // logged in to it, and what is beyond it is not this network.
        deviceType: e.wayOut ? 'internet' : glyphFor(e.klass, e.role?.role),
        tags: [e.reached ? 'discovered' : 'seen-only'],
        ...(e.role ? { role: ROLE_LABEL[e.role.role], roleEvidence: roleReasons(e.role, readingOf(e) !== 'part') } : {}),
        ...judgedFrom(e),
        ...(speaks.has(id) ? { namesNeighbours: true } : {}),
        ...(e.wayOut
          ? { role: t('topology.wayOut.role'), roleEvidence: t('topology.wayOut.evidence', { devices: (wayOutOf.get(e.key) ?? []).join(', ') }) }
          : {}),
        ...(e.evidence && Object.keys(e.evidence).length > 0 ? { evidence: e.evidence } : {}),
        addresses: withInterfaceAddresses([], e.address, e.interfaces ?? [], uid, { dialled: Boolean(e.read) }),
        locked: false,
        maintenance: false,
        showDetails: true,
        // The model it names, or none: a maker's name is no model, and an
        // inventory that groups by model would make one of every device of
        // that maker.
        ...(e.platform ? { model: e.platform } : {}),
        ...(maker(e) ? { vendor: maker(e)! } : {}),
        ...(e.serial ? { serial: e.serial } : {}),
        ...(e.mac ? { mac: e.mac } : {}),
        ...(chassisOf.has(e.key) ? { chassisMac: chassisOf.get(e.key) } : {}),
        ...(managedByOf.has(e.key) ? { managedBy: managedByOf.get(e.key) } : {}),
        ...(e.osVersion ? { osVersion: e.osVersion } : {}),
        // Where it answers, so whatever logs in to it next dials there. A
        // device on the usual port says nothing of it.
        ...(e.sshPort && e.sshPort !== USUAL_PORT.ssh ? { sshPort: e.sshPort } : {}),
        ...(e.telnetPort && e.telnetPort !== USUAL_PORT.telnet ? { telnetPort: e.telnetPort } : {}),
        ...(e.via ? { discoveredVia: e.via } : {}),
        ...stackFields(e.stack),
        ...(e.haPair ? { haPair: { kind: e.haPair.kind, name: e.haPair.name ?? null, peers: e.haPair.peers } } : {}),
        ...(e.inventory ? { inventory: e.inventory } : {}),
        ...(e.incomplete ? { readInPart: { reason: e.incomplete.reason, notRead: e.incomplete.notRead ?? [] } } : {}),
        ...(e.dnsName ? { dnsName: e.dnsName } : {}),
        // The name the network gave it, kept apart from a label someone may
        // rename — the same field a re-crawl writes, so finding it
        // again is not reported as a change.
        ...(e.name && !looksLikeAddress(e.name) && !looksLikeMac(e.name) ? { hostname: e.name } : {}),
      };
      depthOf.set(id, depth);
      if (e.reached) loggedInTo.add(id);
      if (e.wayOut) waysOut.add(id);
      if (!e.wayOut && !e.role && e.klass === 'switch') partUnknown.add(id);
      nodes.push({
        id,
        type: 'device',
        position: { x: origin.x, y: origin.y },
        ...size,
        data,
      } as TopoNode);
    });
  }

  // An entry that once stood for two devices comes apart here. Two boxes
  // that share a part's serial, a system MAC or an address were at one time
  // drawn as one device, whose entry then listed the addresses and serials
  // of both. This run has read them as two, and the second has its own
  // node by now; what this run read on that other device, and did not read
  // on this one, is taken off this one's entry. Only on a full reading of
  // this device that reported its own addresses: nothing is removed on the
  // strength of what was not read. An address both hold stays on both, and
  // one read on neither is somebody's, and stays.
  //
  // An address row a person typed stays as well, though the run read that
  // address on another device: the standby unit's address typed onto a
  // pair drawn as one is theirs to keep. A row says nothing of who wrote
  // it, so it is told by its label. A discovery labels a row with the
  // interface the address is on, or with a stand-in where none was named
  // (`withInterfaceAddresses`); a row goes only when its label is the
  // interface the other device has that address on in this run, or one of
  // the stand-ins. And an address one of the device's own checks is aimed
  // at never goes: the check would be left watching an address its device
  // no longer lists.
  {
    const readOn = new Map<string, { addresses: Set<string>; serials: Set<string>; whole: boolean; on: Map<string, Set<string>> }>();
    for (const e of placed) {
      const id = nodeFor.get(e.key);
      if (!id || !e.read) continue;
      const own = readOn.get(id) ?? { addresses: new Set<string>(), serials: new Set<string>(), whole: true, on: new Map<string, Set<string>>() };
      for (const ip of [e.address, ...(e.interfaces ?? []).map((i) => i.ip)]) {
        if (ip?.trim()) own.addresses.add(bareAddress(ip));
      }
      for (const i of e.interfaces ?? []) {
        const name = i.interface?.trim().toLowerCase();
        if (!name || !i.ip?.trim()) continue;
        const ip = bareAddress(i.ip);
        own.on.set(ip, (own.on.get(ip) ?? new Set<string>()).add(name));
      }
      for (const serial of parseSerials(e.serial ?? '')) own.serials.add(serial.toUpperCase());
      if (e.incomplete || !(e.interfaces ?? []).length) own.whole = false;
      readOn.set(id, own);
    }
    const elsewhere = (id: string, pick: (r: { addresses: Set<string>; serials: Set<string> }) => Set<string>, value: string) =>
      [...readOn].some(([other, r]) => other !== id && pick(r).has(value));
    /** Whether a row's label is one a discovery gives an address read on another device. */
    const discoveryWrote = (id: string, label: string, ip: string) => {
      const said = label.trim().toLowerCase();
      if (DISCOVERY_LABELS.has(said)) return true;
      return [...readOn].some(([other, r]) => other !== id && r.on.get(ip)?.has(said));
    };
    /** Whether a check's target is this address: alone, with a port, or inside a URL. */
    const aimedAt = (target: string, ip: string) => {
      for (let at = target.indexOf(ip); at !== -1; at = target.indexOf(ip, at + 1)) {
        const [before, after] = [target[at - 1] ?? '', target[at + ip.length] ?? ''];
        const part = ip.includes(':') ? /[0-9a-f:]/i : /[0-9.]/;
        if (!part.test(before) && !part.test(after)) return true;
      }
      return false;
    };
    const watched = (id: string, ip: string) =>
      ip !== '' && (opts.checks ?? []).some((c) => c.objectKind === 'node' && c.objectId === id && aimedAt(c.target ?? '', ip));
    for (const [id, own] of readOn) {
      const had = drawnDataById.get(id);
      if (!had || !own.whole) continue;
      const patch = updated.find((u) => u.id === id)?.data;
      const listed = patch?.addresses ?? had.addresses ?? [];
      const addresses = listed.filter((a) => {
        const ip = bareAddress(a.address ?? '');
        if (a.isPrimary || own.addresses.has(ip) || !elsewhere(id, (r) => r.addresses, ip)) return true;
        return !discoveryWrote(id, a.label ?? '', ip) || watched(id, ip);
      });
      const serials = parseSerials(patch?.serial ?? had.serial ?? '');
      const kept = serials.filter((x) => own.serials.has(x.toUpperCase()) || !elsewhere(id, (r) => r.serials, x.toUpperCase()));
      const cleaned: Partial<DeviceNodeData> = {};
      if (addresses.length !== listed.length) cleaned.addresses = addresses;
      if (own.serials.size > 0 && kept.length !== serials.length) cleaned.serial = formatSerials(kept);
      if (Object.keys(cleaned).length === 0) continue;
      if (patch) Object.assign(patch, cleaned);
      else updated.push({ id, data: cleaned });
    }
  }

  // ---------------------------------------------------------------- 
  //
  // A StackWise Virtual or VSS pair answers on one address with one hostname,
  // so everything above has drawn it as one node. It is two chassis, and the
  // whole reason it exists is that either can fail — so it is split here, and
  // the inter-switch link drawn between the halves.
  //
  // VSX and a FortiSwitch MCLAG pair are *not* split: each half is its own
  // SSH target, so a crawl already reached them as two devices. Splitting
  // those would invent two more.
  const splitInto = new Map<string, { first: string; byChassis: Map<string, string> }>();
  for (const d of src.devices) {
    const stack = d.stack;
    if (!stack || stack.kind === 'vsx' || stack.kind === 'forti-link-stack') continue;
    if (stack.members.length < 2) continue;
    // Only the one-management-plane pairs need splitting.
    if (stack.kind !== 'stack-wise-virtual' && stack.kind !== 'vss') continue;

    const key = keyOf(d);
    const drawnId = nodeFor.get(key);
    if (!drawnId) continue;
    const made = nodes.find((n) => n.id === drawnId);
    // The pair may be on the page already, split by an earlier crawl. Its
    // chassis are found again there, so that a link on the second chassis'
    // port lands on the second chassis; one that is missing is made. Left
    // to the nodes of this run alone, a crawl of a pair already drawn put
    // every link of the second chassis on the first.
    const drawn = made ? undefined : (opts.existingNodes ?? []).find((n) => n.id === drawnId);
    const anchor = made ?? ((drawn?.data as DeviceNodeData | undefined)?.stackSplit ? drawn : undefined);
    if (!anchor) continue;

    const byChassis = new Map<string, string>();
    const base = anchor.data as DeviceNodeData;
    /** The pair's own name, without the member a chassis' label ends in. */
    const pairLabel = made ? base.label : base.label.replace(/ \([^()]+\)$/, '');
    // Which member the chassis that answers on the pair's address is.
    const anchorMember = made
      ? stack.members[0]!.id
      : (base.stackMember ?? /\(([^()]+)\)$/.exec(base.label)?.[1] ?? stack.members[0]!.id);
    byChassis.set(anchorMember, drawnId);
    if (made) {
      // The node already drawn becomes the first member, keeping its
      // position and anything the operator has done to it.
      anchor.data = {
        ...base,
        label: `${base.label} (${anchorMember})`,
        stackSplit: true,
        stackPair: key,
        stackMember: anchorMember,
        notes: [base.notes, `${stack.kind.toUpperCase()} member ${anchorMember}`]
          .filter(Boolean)
          .join(' — '),
      } as DeviceNodeData;
    } else {
      // The other chassis already on the page: by the member each says it
      // is, or, for one split before that was kept, by its label.
      for (const n of opts.existingNodes ?? []) {
        const data = n.data as DeviceNodeData;
        if (n.id === drawnId || !data.stackSplit) continue;
        const member = stack.members.find(
          (m) => (data.stackPair === key && data.stackMember === m.id) || data.label === `${pairLabel} (${m.id})`,
        );
        if (member && !byChassis.has(member.id)) byChassis.set(member.id, n.id);
      }
    }

    const missing = stack.members.filter((m) => !byChassis.has(m.id));
    for (const [i, member] of missing.entries()) {
      const id = uid();
      byChassis.set(member.id, id);
      nodes.push({
        id,
        type: 'device',
        position: { x: anchor.position.x + (i + 1) * ((anchor.width ?? size.width) + BESIDE_PAIR), y: anchor.position.y },
        width: anchor.width,
        height: anchor.height,
        data: {
          ...base,
          label: `${pairLabel} (${member.id})`,
          stackSplit: true,
          stackPair: key,
          stackMember: member.id,
          // The second chassis is not reachable at the pair's address: the
          // pair answers on one. Giving it the same address would put two
          // probes on one box and call a dead chassis healthy.
          addresses: [],
          notes: `${stack.kind.toUpperCase()} member ${member.id}`,
          ...(member.serial ? { serial: member.serial } : {}),
        } as DeviceNodeData,
      } as TopoNode);

      // The link that makes it a pair rather than two switches.
      edgesFromAttached.push({
        id: uid(),
        source: drawnId,
        target: id,
        sourceHandle: 'r',
        targetHandle: 'l',
        type: 'live',
        data: {
          sourcePortLabel: '',
          targetPortLabel: '',
          label: stack.interSwitchLink ?? 'ISL',
          notes: `${stack.kind.toUpperCase()} inter-switch link${
            stack.interSwitchLink ? `: ${stack.interSwitchLink}` : ''
          }`,
          enabled: true,
          maintenance: false,
          healthRule: { type: 'both-endpoints' },
        } as LinkData,
      } as TopoEdge);
    }
    splitInto.set(key, { first: drawnId, byChassis });
  }

  /** The node a link should land on, once a pair has been split. */
  const endpointFor = (key: string, iface: string): string | undefined => {
    const split = splitInto.get(key);
    const drawn = nodeFor.get(key);
    if (!split) return drawn;
    const chassis = chassisOfPort(iface);
    // A port with no member number in it stays on the first chassis rather
    // than being placed at random.
    return (chassis && split.byChassis.get(chassis)) ?? split.first;
  };

  // Cables already drawn, keyed the same way the new ones are, so a second
  // crawl does not draw every link a second time on top of the first.
  const drawnLinks = new Set(
    (opts.existingEdges ?? []).map((e) => edgeSignature(e, (id) => id)),
  );
  const seenLinks = new Set<string>();
  const seenEdges = new Set<string>();
  const linkUpdates: LinkUpdate[] = [];
  /** The drawn links between two nodes, to find again one this run writes
   *  differently. */
  const drawnBetween = new Map<string, DrawnLink[]>();
  const asDrawn = (e: TopoEdge): DrawnLink => ({ id: e.id, source: e.source, target: e.target, data: e.data as Partial<LinkData> | undefined });
  for (const e of opts.existingEdges ?? []) {
    const pair = [e.source, e.target].sort().join('|');
    drawnBetween.set(pair, [...(drawnBetween.get(pair) ?? []), asDrawn(e)]);
  }
  /** An end of a cable whose port-channels nothing here has read. */
  const openEnd = (node: string, port: string) => ({ node, port, members: [], bundlesRead: false });

  // Silent devices, hung off the port each was learned on: each names the
  // switch that sees it, which is what puts it under that switch when the
  // run is arranged.
  // One node per crowded port, made the first time something behind it
  // is actually placed — so a switch is never drawn for a crowd that was
  // filtered out and is not there.
  const inferredIds = new Map<string, string>();
  const existingById = new Map((opts.existingNodes ?? []).map((n) => [n.id, n]));
  const tagsOf = (n: TopoNode | undefined): string[] => (n?.type === 'device' ? ((n.data as DeviceNodeData).tags ?? []) : []);
  /** Nodes that stand for a device of this crawl, new or already drawn. */
  const ofThisCrawl = new Set<string>([
    ...nodeFor.values(),
    ...[...splitInto.values()].flatMap((s) => [...s.byChassis.values()]),
  ]);
  /** Whether a drawn node is a device some crawl placed in the topology,
   *  rather than a host a sweep found or one hung off a port. */
  const isTopologyDevice = (id: string): boolean => {
    if (ofThisCrawl.has(id)) return true;
    const tags = tagsOf(existingById.get(id));
    return tags.includes('discovered') || tags.includes('inferred') || (tags.includes('seen-only') && !tags.includes('attached'));
  };
  /** The entry a device is filed under, by the name and address a sighting gives for it. */
  const entryKeyOf = (name: string, address?: string | null): string | null => {
    const plain = identity(name, '');
    if (sharing.has(plain)) return keyOfReport(name, [address]);
    const key = followed(plain);
    if (nodeFor.has(key)) return key;
    return knownAs.get(`a:${address?.trim() ?? ''}`) ?? key;
  };
  // Pairs of nodes something already joins, on the page or in this crawl.
  const pairOf = (x: string, y: string) => [x, y].sort().join('|');
  const linkedPairs = new Set<string>();
  for (const e of opts.existingEdges ?? []) {
    if (!((e.data ?? {}) as LinkData).layer3) linkedPairs.add(pairOf(e.source, e.target));
  }
  for (const { a, b } of links.values()) {
    const [x, y] = [endpointFor(a.key, a.iface), endpointFor(b.key, b.iface)];
    if (x && y) linkedPairs.add(pairOf(x, y));
  }
  /**
   * The unmanaged switch an earlier draw made for this port of this device.
   *
   * Found by its cable first — whatever the link out of this port ends in —
   * and, where that link has been removed, by the switch and port it says
   * it is on. Two draws name a switch and a port differently
   * (`sw1.example.net GigabitEthernet0/5`, `SW1 Gi0/5`), so both are
   * compared as identities rather than as text.
   */
  const drawnInferred = (onSwitch: string, onSwitchNode: TopoNode, crowd: InferredSwitch): TopoNode | undefined => {
    const port = shortInterface(crowd.port).toLowerCase();
    for (const e of opts.existingEdges ?? []) {
      const d = (e.data ?? {}) as LinkData;
      if (d.layer3) continue;
      const far = e.source === onSwitch ? e.target : e.target === onSwitch ? e.source : undefined;
      if (far === undefined) continue;
      const label = e.source === onSwitch ? d.sourcePortLabel : d.targetPortLabel;
      if (shortInterface(label ?? '').toLowerCase() !== port) continue;
      const node = existingById.get(far);
      if (tagsOf(node).includes('inferred')) return node;
    }
    const data = onSwitchNode.data as DeviceNodeData;
    const names = new Set(
      [crowd.host, data.label, data.hostname].map((n) => identity(n ?? '', '')).filter((k) => k.startsWith('n:')),
    );
    return (opts.existingNodes ?? []).find((n) => {
      if (!tagsOf(n).includes('inferred')) return false;
      // "<switch> <port>", and either can have a space in it.
      const where = (n.data as DeviceNodeData).switchPort?.trim() ?? '';
      for (let cut = where.indexOf(' '); cut > 0; cut = where.indexOf(' ', cut + 1)) {
        if (names.has(identity(where.slice(0, cut), '')) && shortInterface(where.slice(cut + 1)).toLowerCase() === port) return true;
      }
      return false;
    });
  };
  /**
   * The one device drawn under a name, where this crawl has none of it.
   *
   * For a name the page alone knows: an access point drawn by hand or by an
   * earlier run. Two drawn under one name name neither, and neither does a
   * name several devices of this run share.
   */
  const drawnAlone = (name: string): string | undefined => {
    const key = identity(name, '');
    if (!key.startsWith('n:') || sharing.has(key) || [...sharedKeys].some((k) => k.startsWith(`${key}#`) || k.startsWith(`${key}@`))) return undefined;
    const found = (opts.existingNodes ?? []).filter((n) => {
      if (!standsForDevice(n)) return false;
      const d = n.data as DeviceNodeData;
      return [d.label, d.hostname].some((x) => identity(x ?? '', '') === key);
    });
    return found.length === 1 ? found[0]!.id : undefined;
  };
  for (const entry of opts.attached ?? []) {
    const { device: a, host, hostAddress } = entry;
    // The switch that learned it. Where two switches share that name, the
    // one at the address it was learned from.
    const switchKey = entryKeyOf(host, hostAddress);
    const onSwitch = switchKey === null ? undefined : endpointFor(switchKey, a.port);
    if (onSwitch === undefined) continue;
    // The switch may be a node this run created, or one already on the
    // diagram that the crawl recognised. Looking only at the new
    // ones meant that the moment the join started working, the switch a
    // sweep had already drawn anchored nothing and its ports went unlinked.
    const onSwitchNode =
      nodes.find((n) => n.id === onSwitch) ??
      existingById.get(onSwitch);
    if (!onSwitchNode) continue;

    // What kind of place the sighting names. A router or firewall that knew
    // an address and no interface for it has not said where the thing is,
    // and a cable drawn from that would be invented.
    const place = entry.place ?? (entry.behind ? 'behind' : placeOf(a, switchKey === null ? undefined : crawledByKey.get(switchKey)));
    if (place === 'nowhere') continue;

    // Is this already on the diagram? A ping sweep places hosts it
    // knows by name and address, and this is the moment the crawl can say
    // which switch port one of them hangs off. Matching on the MAC first is
    // what joins the two: the sweep read it out of the ARP table, the switch
    // learned it on a port, and it is the same twelve digits.
    const mac = macKey(a.mac);
    const existing = findDrawn([
      mac ? `m:${mac}` : null,
      a.address ? `a:${a.address}` : null,
      a.hostname ? identity(a.hostname, '') : null,
    ]);

    // A device the topology already has — one this crawl reached or heard
    // of, the learning device itself included, or one an earlier crawl
    // drew — is not something attached. It is never drawn again and never
    // rewritten as a thing seen on a port. Alone on a switch port it is
    // still evidence: that is where its cable goes, and where nothing joins
    // the two already, the cable is drawn and says what it was read from.
    const knownKey = sightingIdentifiers(a).map((id) => knownAs.get(id)).find((k) => k !== undefined);
    const knownNode =
      knownKey !== undefined
        ? endpointFor(knownKey, '')
        : existing !== undefined && isTopologyDevice(existing)
          ? existing
          : undefined;
    if (knownKey !== undefined || knownNode !== undefined) {
      const alone = place === 'port' && !entry.behind && a.portPopulation === 1;
      if (knownNode === undefined || knownNode === onSwitch || !alone) continue;
      const cable = [`${onSwitch}/${shortInterface(a.port)}`, `${knownNode}/`].sort().join('::');
      if (drawnLinks.has(cable)) {
        seenLinks.add(cable);
        continue;
      }
      if (linkedPairs.has(pairOf(onSwitch, knownNode))) continue;
      seenLinks.add(cable);
      drawnLinks.add(cable);
      linkedPairs.add(pairOf(onSwitch, knownNode));
      edgesFromAttached.push({
        id: uid(),
        source: onSwitch,
        target: knownNode,
        sourceHandle: 'b',
        targetHandle: 't',
        type: 'live',
        data: {
          sourcePortLabel: shortInterface(a.port),
          targetPortLabel: '',
          label: t('topology.link.fromMacTable'),
          notes: t('topology.link.fromMacTableNote'),
          enabled: true,
          maintenance: false,
          healthRule: { type: 'both-endpoints' },
        } as LinkData,
      } as TopoEdge);
      continue;
    }

    // Is this one of the crowds? If so it hangs off the inferred switch, and
    // the inferred switch hangs off the port. Only a switch port has one: a
    // crowd with no port named is behind the device itself.
    const crowd = place === 'port' && !entry.behind && a.port.trim() ? behindInferred(entry, opts.inferred ?? []) : undefined;
    let parent = onSwitch;
    let portLabel = shortInterface(a.port);
    /** The device the port leads to, when the sighting is behind it. */
    let through: string | undefined;
    // A wireless client's access point, as its controller names it: the
    // device of that name in this crawl, or the one device drawn under it.
    const radioName = a.accessPoint?.trim() || undefined;
    const behind = entry.behind ?? (radioName ? { host: radioName } : undefined);
    /** Whether what it is behind is the access point it is a client of. */
    const ofRadio = radioName !== undefined && behind !== undefined && identity(behind.host, '') === identity(radioName, '');
    if (behind) {
      const key = entryKeyOf(behind.host, behind.hostAddress);
      const id = (key === null ? undefined : endpointFor(key, '')) ?? (ofRadio ? drawnAlone(behind.host) : undefined);
      const node = id === undefined ? undefined : (nodes.find((n) => n.id === id) ?? existingById.get(id));
      // Where that device is not on the diagram, the port is all there is.
      if (id !== undefined && node && id !== onSwitch) {
        parent = id;
        portLabel = '';
        through = behind.host;
      }
    }
    if (through === undefined && crowd) {
      const key = `${crowd.host} :: ${crowd.port}`;
      let id = inferredIds.get(key);
      if (id === undefined) {
        // The one an earlier draw made is the same switch found again.
        const drawn = drawnInferred(onSwitch, onSwitchNode, crowd);
        id = drawn?.id ?? uid();
        inferredIds.set(key, id);
        if (!drawn) {
          // One step from the seed further than the switch that learned
          // the crowd.
          depthOf.set(id, (depthOf.get(onSwitch) ?? 0) + 1);
          const node = {
            id,
            type: 'device',
            position: { x: origin.x, y: origin.y },
            ...size,
            data: {
              label: `Unmanaged switch on ${shortInterface(crowd.port)}`,
              deviceType: 'access-switch',
              // Tagged so it can be filtered out wholesale by anyone who does
              // not want deductions on their diagram.
              tags: ['inferred', 'attached'],
              addresses: [],
              locked: false,
              maintenance: false,
              showDetails: true,
              switchPort: `${crowd.host} ${shortInterface(crowd.port)}`,
              discoveredVia: 'Inferred from the MAC table',
              notes:
                `${crowd.macs.length} addresses are learned on ${crowd.host} ${shortInterface(crowd.port)} ` +
                'and nothing on that port answered LLDP or CDP. Something is bridging them — a switch, ' +
                'a hub or a virtual bridge. What it is was not discovered; that it is there was.',
            } as DeviceNodeData,
          } as TopoNode;
          nodes.push(node);
        }
        // And cable it to the port the crowd was learned on.
        const upward = [`${onSwitch}/${shortInterface(crowd.port)}`, `${id}/`].sort().join('::');
        if (!drawnLinks.has(upward)) {
          drawnLinks.add(upward);
          edgesFromAttached.push({
            id: uid(),
            source: onSwitch,
            target: id,
            sourceHandle: 'b',
            targetHandle: 't',
            type: 'live',
            data: {
              sourcePortLabel: shortInterface(crowd.port),
              targetPortLabel: '',
              label: '',
              enabled: true,
              maintenance: false,
              healthRule: { type: 'follow-source' },
            } as LinkData,
          } as TopoEdge);
        }
        seenLinks.add(upward);
      }
      parent = id;
      // The inferred switch has no port names — nothing told us any.
      portLabel = '';
    }
    const vlanNote = a.vlan ? `, VLAN ${a.vlan}` : '';
    const clientOf = through !== undefined && ofRadio;
    const note = clientOf
      ? `${t(a.port.trim() ? 'topology.attached.clientOf' : 'topology.attached.clientOfNoNetwork', { device: through ?? '', network: a.port, host, mac: a.mac })}${vlanNote}`
      : through
      ? `${t('topology.attached.learnedBehind', { host, port: a.port, device: through, mac: a.mac })}${vlanNote}`
      : a.port.trim()
        ? `Learned on ${host} ${a.port}, MAC ${a.mac}${vlanNote}`
        : `${t('topology.attached.seenBehind', { host, mac: a.mac })}${vlanNote}`;
    /** What it hangs off, as the layout reads it: the device, and the port where there is one. */
    const switchPort = through ?? `${host} ${shortInterface(a.port)}`.trim();
    // The registry that owns a reserved block built nothing.
    const maker = makerOf(a);
    // What it was seen as, in the words the device carries: a MAC on a
    // switch port, a host a firewall or router lists on an interface, a
    // client of a wireless network or of an access point.
    const lister = switchKey === null ? undefined : crawledByKey.get(switchKey);
    const seenAs = clientOf || (place === 'radio' && lister?.class !== 'wireless-controller')
      ? t('topology.via.accessPoint')
      : place === 'radio' || (place === 'interface' && a.portKind === 'ssid')
        ? t('topology.via.wirelessNetwork')
        : place === 'interface'
          ? lister?.class === 'firewall'
            ? t('topology.via.firewallInterface')
            : t('topology.via.routedInterface')
        : place === 'behind' && !a.port.trim()
          ? t('topology.via.behind')
          : t('topology.via.switchPort');

    let id: string;
    if (existing) {
      // Keep the node, and with it wherever the operator dragged it. Only
      // what the crawl newly establishes is written, and the MAC is written
      // so the next crawl recognises it without needing the address again.
      id = existing;
      const had = drawnDataById.get(existing);
      // The switch and port get their own field. They used to be
      // written into `notes`, which clobbered anything a person had typed
      // there — and a re-crawl did it every time.
      const patch: Partial<DeviceNodeData> = {
        switchPort,
        discoveredVia: seenAs,
      };
      if (!had?.notes) patch.notes = note;
      if (!macKey(had?.mac)) patch.mac = a.mac;
      if (a.vlan && !had?.vlan) patch.vlan = a.vlan;
      if (maker && !had?.vendor) patch.vendor = maker;
      updated.push({ id: existing, data: patch });
    } else {
      id = uid();
      // A name the device gave beats a maker inferred from its MAC: "HPLJ-3rdfloor"
      // is findable on a floor, "Hewlett Packard device" is not. And what a
      // thing is beats who registered its address: the next hop of a default
      // route is the gateway, and a virtual router's address names its
      // protocol and group.
      const virtual = virtualRouterOf(a.mac);
      const gateway = Boolean(a.address && gateways.has(a.address.trim()));
      const label =
        a.hostname ||
        (gateway
          ? a.port.trim()
            ? t('topology.attached.gatewayOn', { port: shortInterface(a.port) })
            : t('topology.attached.gateway')
          : virtual
            ? t('topology.attached.virtualRouter', virtual)
            : maker
              ? `${maker} device`
              : a.mac);
      // One row below what it hangs off — the switch, or the crowd's
      // inferred switch — so the final pass keeps it there.
      depthOf.set(id, (depthOf.get(parent) ?? 0) + 1);
      nodes.push({
        id,
        type: 'device',
        position: { x: origin.x, y: origin.y },
        ...size,
        data: {
          // A glyph only where a device that could actually tell us said so. An
          // OUI says who built something, not what it does, and a wrong glyph is
          // worse than a plain one. A gateway and a virtual router are routers
          // by what they do.
          label,
          deviceType: a.class ? (CLASS_GLYPH[a.class] ?? 'generic') : gateway || virtual ? 'router' : 'generic',
          tags: ['seen-only', 'attached'],
          addresses: a.address
            ? [{ id: uid(), label: 'Learned', address: a.address, isPrimary: true }]
            : [],
          locked: false,
          maintenance: false,
          showDetails: true,
          mac: a.mac,
          switchPort,
          discoveredVia: seenAs,
          ...(maker ? { vendor: maker } : {}),
          ...(a.vlan ? { vlan: a.vlan } : {}),
          notes: virtual ? `${note}; ${t('topology.attached.virtualAddressNote', virtual)}` : note,
        } as DeviceNodeData,
      } as TopoNode);
    }

    // A host already cabled to this port on this switch is not a second
    // cable. Without this a re-crawl stacked a fresh link on the old one
    // every time, which is the same fault the discovered links were already
    // guarded against.
    const cable = [`${parent}/${portLabel}`, `${id}/`].sort().join('::');
    seenLinks.add(cable);
    if (drawnLinks.has(cable)) continue;
    drawnLinks.add(cable);
    // Nor is one whose far port has a name on the page: the table that
    // placed the host has none for it.
    const known = portLabel ? drawnBetween.get(pairOf(parent, id))?.find((d) => standingOf(d, { a: openEnd(parent, portLabel), b: openEnd(id, '') }) === 'same') : undefined;
    if (known) {
      seenEdges.add(known.id);
      continue;
    }

    edgesFromAttached.push({
      id: uid(),
      source: parent,
      target: id,
      sourceHandle: 'b',
      targetHandle: 't',
      type: 'live',
      data: {
        sourcePortLabel: portLabel,
        targetPortLabel: '',
        label: '',
        enabled: true,
        maintenance: false,
        healthRule: { type: 'follow-source' },
      } as LinkData,
    } as TopoEdge);
  }

  const edges: TopoEdge[] = [];
  let danglingLinks = 0;
  /** Whether this run read which of a device's ports are bundled: it lists
   *  some, or was logged in to and read in full. SNMP is not asked for them. */
  const bundlesRead = (key: string): boolean => {
    const d = crawledByKey.get(key);
    if (!d || d.reachedBy === 'reported') return false;
    return (d.portChannels ?? []).length > 0 || (d.reachedBy === 'ssh' && !readInPart(d));
  };
  const withBundles = [...nodeFor].filter(([key]) => bundlesRead(key)).map(([, id]) => id);
  /** Each cable of the run between two nodes of the page, with its text as
   *  a drawn link's is compared. */
  const cables = [...links.values()].flatMap((link) => {
    const source = endpointFor(link.a.key, link.a.iface || (link.members?.a[0] ?? ''));
    const target = endpointFor(link.b.key, link.b.iface || (link.members?.b[0] ?? ''));
    if (!source || !target) {
      // One end was filtered off the diagram. Counted rather than dropped
      // silently, so the interface can say the picture is incomplete. The
      // way out is no cable, and leaving it off leaves no cable hanging.
      if (!link.wayOut && (!placedKeys.has(link.a.key) || !placedKeys.has(link.b.key))) danglingLinks += 1;
      return [];
    }
    const found: FoundLink = {
      a: { node: source, port: link.a.iface, members: link.members?.a ?? [], bundlesRead: bundlesRead(link.a.key) },
      b: { node: target, port: link.b.iface, members: link.members?.b ?? [], bundlesRead: bundlesRead(link.b.key) },
      ...(link.wayOut ? { wayOut: true } : {}),
    };
    const already = [`${source}/${shortInterface(link.a.iface)}`, `${target}/${shortInterface(link.b.iface)}`].sort().join('::');
    return [{ ...link, source, target, found, already }];
  });
  // Every drawn link one of them is word for word, first: such a link is
  // spoken for, and is never taken for another that is only written alike.
  const drawnById = new Map((opts.existingEdges ?? []).map((e) => [e.id, e]));
  const wordForWord = new Map<string, string>();
  for (const e of opts.existingEdges ?? []) {
    const d = (e.data ?? {}) as Partial<LinkData>;
    if (d.layer3 || d.overlay || d.relation === 'managed') continue;
    const text = edgeSignature(e, (id) => id);
    if (!wordForWord.has(text)) wordForWord.set(text, e.id);
  }
  const taken = new Set(cables.flatMap((c) => wordForWord.get(c.already) ?? []));
  const checked = (id: string) => (opts.checks ?? []).some((c) => c.objectId === id);
  const byDiscovery = (e: TopoEdge) => {
    const d = (e.data ?? {}) as Partial<LinkData>;
    return d.relation === 'wayOut' || (d.notes ?? '').startsWith('Discovered:') || d.notes === t('topology.link.fromMacTableNote');
  };
  for (const { a, b, members, unseen, wayOut, subnet, source, target, found, already } of cables) {
    seenLinks.add(already);
    const exact = wordForWord.get(already);
    if (exact) seenEdges.add(exact);
    const alike = { same: [] as TopoEdge[], whole: [] as TopoEdge[], member: [] as TopoEdge[] };
    for (const d of drawnBetween.get(pairOf(source, target)) ?? []) {
      if (d.id === exact || taken.has(d.id)) continue;
      const standing = standingOf(d, found);
      if (standing) alike[standing].push(drawnById.get(d.id)!);
    }
    const bundled = members !== undefined;

    // How it is written on the diagram.
    // One end of a port-channel nobody named shows the port, where the
    // reports name one alone.
    const shown = (iface: string, ports: readonly string[] | undefined) => iface || (ports?.length === 1 ? ports[0]! : '');
    const [aShown, bShown] = [shown(a.iface, members?.a), shown(b.iface, members?.b)];
    // The members of the end whose table named the port-channel.
    const listed = members && (a.iface || !b.iface ? members.a : members.b);
    const bundleNote = listed?.length ? ` \u2014 ${t('topology.bundledPorts', { count: listed.length, ports: listed.join(', ') })}` : '';
    /** Each end's port, or its members where nobody named the port-channel;
     *  `drawn` is the names a link on the page has for the two. */
    const saidOf = (drawn?: [string | undefined, string | undefined]) =>
      [a.iface || drawn?.[0] || (members?.a ?? []).join(', '), b.iface || drawn?.[1] || (members?.b ?? []).join(', ')].filter(Boolean).join(' \u2194 ');
    const unseenNote = unseen ? ` \u2014 ${t(unseen === 'description' ? 'topology.link.fromDescriptionNote' : 'topology.link.byHandNote')}` : '';
    const wayOutNote = () =>
      t(a.iface.trim() ? 'topology.link.wayOutNoteOn' : 'topology.link.wayOutNote', {
        device: entries.get(a.key)?.name ?? '',
        address: entries.get(b.key)?.address || entries.get(b.key)?.name || '',
        port: a.iface,
      });
    const noteOf = (said: string) => (wayOut ? wayOutNote() : said ? `Discovered: ${said}${bundleNote}${unseenNote}` : unseen ? t(unseen === 'description' ? 'topology.link.fromDescriptionNote' : 'topology.link.byHandNote') : undefined);

    // The drawn links that are this one: its port-channel drawn whole, the
    // same link with a port left out or named otherwise, or its members
    // each drawn as a cable.
    for (const e of [...alike.whole, ...alike.same, ...alike.member]) seenEdges.add(e.id);
    if (alike.whole.length > 0) continue;
    // Two port-channels on the page could each be this one: neither is
    // taken for it, and nothing is drawn beside them.
    if (bundled && !exact && severalLinks(alike.same.map(asDrawn), source)) continue;
    const base =
      (exact ? drawnById.get(exact) : undefined) ?? alike.same[0] ??
      alike.member.find((e) => checked(e.id)) ?? alike.member[0];
    if (base) {
      const straight = base.source === source;
      const learned = portsLearned(asDrawn(base), found);
      const folds = bundled ? [...alike.same, ...alike.member].filter((e) => e.id !== base.id) : [];
      if (!learned && folds.length === 0) continue;
      const had = (base.data ?? {}) as LinkData;
      const mine = byDiscovery(base);
      const note = noteOf(saidOf(members && (straight ? [had.sourcePortLabel, had.targetPortLabel] : [had.targetPortLabel, had.sourcePortLabel])));
      const data: Partial<LinkData> = {
        ...had,
        ...learned,
        // The note a discovery wrote is written again; a person's stays.
        ...((mine || !had.notes) && note !== undefined ? { notes: note } : {}),
        // It said it was read from a table or a description; now a protocol heard it.
        ...(had.fromSubnet && !subnet ? { fromSubnet: undefined } : {}),
        ...(!unseen && (had.label === t('topology.link.fromMacTable') || had.label === t('topology.link.fromDescription')) ? { label: '' } : {}),
        ...(members ? { bundle: membersLearned(asDrawn(base), found) } : {}),
      };
      for (const e of [base, ...folds]) taken.add(e.id);
      linkUpdates.push({
        edge: { ...base, data } as TopoEdge,
        was: { sourcePortLabel: had.sourcePortLabel ?? '', targetPortLabel: had.targetPortLabel ?? '' },
        folds,
        byHand:
          folds.some((e) => !byDiscovery(e) || checked(e.id)) ||
          (!mine && ((learned !== null && Boolean(had.sourcePortLabel) && learned.sourcePortLabel !== had.sourcePortLabel) || (learned !== null && Boolean(had.targetPortLabel) && learned.targetPortLabel !== had.targetPortLabel))),
      });
      continue;
    }

    // No path type, colour, direction or width: those are style, and
    // `store.addEdge` fills them from the document's default. Naming
    // them here is how every discovered link came out smooth-step no matter
    // what the default said.
    // An arrow only where a device's own forwarding decision says
    // which way is out. `a` sends unknown traffic to an address `b` owns, so
    // the traffic leaves a towards b — and the reverse for the other end.
    // Where neither end has a default route pointing at the other the link
    // stays undirected, because a guessed arrow is worse than none.
    const note = noteOf(saidOf());
    let direction: LinkData['direction'] | undefined;
    if (wayOut || forwardsTo(a.key, b.key)) direction = 'forward';
    else if (forwardsTo(b.key, a.key)) direction = 'reverse';

    // The way out is no cable anything heard: a carrier circuit in the
    // stroke, the arrow at the far end, and a note that says where it comes
    // from. It is not offered for removal as a link neither end reported.
    if (wayOut) {
      edges.push({
        id: uid(),
        source,
        target,
        sourceHandle: 't',
        targetHandle: 'b',
        type: 'live',
        data: {
          sourcePortLabel: shortInterface(a.iface),
          targetPortLabel: '',
          label: '',
          notes: note,
          direction,
          cableType: 'wan',
          relation: 'wayOut',
          enabled: true,
          maintenance: false,
          healthRule: { type: 'both-endpoints' },
        } as Partial<LinkData>,
      } as TopoEdge);
      continue;
    }

    const data: Partial<LinkData> = {
      sourcePortLabel: shortInterface(aShown),
      targetPortLabel: shortInterface(bShown),
      label: unseen ? t(unseen === 'description' ? 'topology.link.fromDescription' : 'topology.link.byHand') : '',
      notes: note,
      ...(members ? { bundle: { source: members.a, target: members.b } } : {}),
      ...(subnet ? { fromSubnet: true } : {}),
      ...(direction ? { direction } : {}),
      enabled: true,
      maintenance: false,
      healthRule: { type: 'both-endpoints' },
    };
    edges.push({
      id: uid(),
      source,
      target,
      sourceHandle: 'b',
      targetHandle: 't',
      type: 'live',
      data,
    } as TopoEdge);
  }

  // Who administers whom, as a line of its own kind: thin and dashed, in the
  // look a management link has, with no port at either end. A controller
  // lists every device it manages, cabled or not, so the line is drawn only
  // to a managed device no cable reaches, on the page or in this crawl;
  // the device says who manages it either way.
  {
    const drawnRelations = new Set<string>();
    for (const e of opts.existingEdges ?? []) {
      if (((e.data ?? {}) as LinkData).relation === 'managed') drawnRelations.add(pairOf(e.source, e.target));
    }
    const newById = new Map(nodes.map((n) => [n.id, n]));
    const cabled = devicesWithACable(
      [...(opts.existingEdges ?? []), ...edges, ...edgesFromAttached],
      (id) => tagsOf(newById.get(id) ?? existingById.get(id)).includes('attached'),
    );
    for (const r of relations.values()) {
      const source = endpointFor(r.by, '');
      const target = endpointFor(r.of, '');
      if (!source || !target || source === target) continue;
      const pair = pairOf(source, target);
      if (cabled.has(target)) continue;
      seenLinks.add([`${source}/`, `${target}/`].sort().join('::'));
      if (drawnRelations.has(pair)) continue;
      drawnRelations.add(pair);
      const how = r.how === 'fortiLink' ? t('topology.link.managedOverFortiLink') : t('topology.link.managedByController');
      edges.push({
        id: uid(),
        source,
        target,
        sourceHandle: 'b',
        targetHandle: 't',
        type: 'live',
        data: {
          sourcePortLabel: '',
          targetPortLabel: '',
          label: t('topology.link.managed'),
          notes: t('topology.link.managedNote', { by: entries.get(r.by)?.name ?? '', of: entries.get(r.of)?.name ?? '', how }),
          linkKind: 'management',
          lineStyle: 'dashed',
          relation: 'managed',
          enabled: true,
          maintenance: false,
          healthRule: { type: 'both-endpoints' },
        } as Partial<LinkData>,
      } as TopoEdge);
    }
  }

  void projectId;

  // ---------------------------------------------------------------- 
  //
  // The same devices, a second kind of link. A cable says what is plugged into
  // what; a route whose next hop is another crawled device's address says
  // where traffic is *sent*, which on a routed estate is not the same picture.
  // Both are drawn on one set of devices, each on its own view, so either can
  // be shown, hidden or printed without two diagrams to keep in step.
  const logicalView = opts.views?.logical;
  if (logicalView) {
    const l3Drawn = new Map(
      (opts.existingEdges ?? [])
        .filter((e) => (e.data as LinkData | undefined)?.layer3)
        .map((e): [string, TopoEdge | null] => [[e.source, e.target].sort().join('::'), e]),
    );
    const hops = new Map<string, { from: string; to: string; prefixes: string[] }>();
    for (const d of src.devices) {
      const from = keyOf(d);
      for (const r of d.routes ?? []) {
        for (const hop of r.nextHops) {
          const to = ownerOfAddress.get(hop.trim());
          if (!to || to === from) continue;
          const k = `${from}>${to}`;
          const entry = hops.get(k) ?? { from, to, prefixes: [] };
          if (!entry.prefixes.includes(r.prefix)) entry.prefixes.push(r.prefix);
          hops.set(k, entry);
        }
      }
    }
    for (const { from, to, prefixes } of hops.values()) {
      const source = endpointFor(from, '');
      const target = endpointFor(to, '');
      if (!source || !target || source === target) continue;
      const pair = [source, target].sort().join('::');
      seenLinks.add(`l3:${pair}`);
      const back = hops.get(`${to}>${from}`);
      const isWayOut = !back && prefixes.some(isDefaultRoute);
      const notes = () => {
        const shown = prefixes.slice(0, 3).join(', ') + (prefixes.length > 3 ? ` and ${prefixes.length - 3} more` : '');
        return `Routes ${shown} via this device${back ? `; it routes ${back.prefixes.length} prefix${back.prefixes.length === 1 ? '' : 'es'} back` : ''}.`;
      };
      const drawn = l3Drawn.get(pair);
      if (drawn !== undefined) {
        // Drawn already. Where the run found a default route that goes by it
        // and the link does not say so, it is said on the link: an
        // arrangement reads off it which of the two stands above.
        const had = drawn?.data as LinkData | undefined;
        const direction = drawn?.source === source ? 'forward' : 'reverse';
        if (isWayOut && drawn && had && had.direction !== 'both' && !(byDefaultRoute(had) && had.direction === direction)) {
          linkUpdates.push({
            edge: { ...drawn, data: { ...had, direction, defaultRoute: true, ...(!had.notes || had.notes.startsWith('Routes ') ? { notes: notes() } : {}) } } as TopoEdge,
            was: { sourcePortLabel: had.sourcePortLabel ?? '', targetPortLabel: had.targetPortLabel ?? '' },
            folds: [],
            byHand: false,
            wayOut: entries.get(from)?.name ?? '',
          });
        }
        continue;
      }
      l3Drawn.set(pair, null);
      edges.push({
        id: uid(),
        source,
        target,
        sourceHandle: 'b',
        targetHandle: 't',
        type: 'live',
        data: {
          sourcePortLabel: '',
          targetPortLabel: '',
          label: 'L3',
          notes: notes(),
          direction: back ? 'both' : 'forward',
          ...(isWayOut ? { defaultRoute: true } : {}),
          // No line style of its own: being a layer-3 hop is what draws it
          // dotted, and a style here would stand in the way of that.
          layer3: true,
          layers: [logicalView],
          enabled: true,
          maintenance: false,
          healthRule: { type: 'both-endpoints' },
        } as Partial<LinkData>,
      } as TopoEdge);
    }
  }
  // ---------------------------------------------------------------- 
  //
  // Tunnels: a VXLAN, IPsec, GRE or DMVPN overlay between two devices is not
  // a cable and not a route, so it is its own dashed edge, labelled with its
  // kind and name, one per pair and kind. The far end is the device the
  // collection named, else the one owning the far address.
  {
    const keyOfName = new Map<string, string>();
    // A name several devices share names none of them: a tunnel to it is
    // found by the far address instead.
    for (const d of src.devices) if (!ownKey.has(d)) keyOfName.set(d.hostname.trim().toLowerCase(), keyOf(d));
    const overlayDrawn = new Set(
      (opts.existingEdges ?? [])
        .filter((e) => (e.data as LinkData | undefined)?.overlay)
        .map((e) => `${[e.source, e.target].sort().join('::')}:${String((e.data as LinkData).label)}`),
    );
    const tunnels = new Map<string, { from: string; to: string; kind: string; names: Set<string> }>();
    const add = (from: string, to: string | undefined, kind: string, name?: string | null) => {
      if (!to || to === from) return;
      const k = `${[from, to].sort().join('::')}:${kind}`;
      const t = tunnels.get(k) ?? { from, to, kind, names: new Set<string>() };
      if (name) t.names.add(name);
      tunnels.set(k, t);
    };
    for (const d of src.devices) {
      const from = keyOf(d);
      for (const t of d.tunnels ?? []) {
        const to = (t.peer && keyOfName.get(t.peer.trim().toLowerCase())) || (t.remote ? ownerOfAddress.get(t.remote.trim()) : undefined);
        add(from, to, t.kind, t.name);
      }
      // A crawl's own VXLAN peers.
      for (const p of d.overlay?.peers ?? []) add(from, ownerOfAddress.get(p.address.trim()), 'vxlan', p.vnis.length ? `VNI ${p.vnis.join(', ')}` : null);
    }
    for (const t of tunnels.values()) {
      const source = endpointFor(t.from, '');
      const target = endpointFor(t.to, '');
      if (!source || !target || source === target) continue;
      const kind = t.kind.toUpperCase() === 'IPSEC' ? 'IPsec' : t.kind.toUpperCase();
      const label = [kind, ...t.names].join(' ');
      const pairKey = `${[source, target].sort().join('::')}:${label}`;
      seenLinks.add(`overlay:${pairKey}`);
      if (overlayDrawn.has(pairKey)) continue;
      overlayDrawn.add(pairKey);
      edges.push({
        id: uid(),
        source,
        target,
        sourceHandle: 'b',
        targetHandle: 't',
        type: 'live',
        data: {
          sourcePortLabel: '',
          targetPortLabel: '',
          label,
          notes: `A ${kind} tunnel, not a cable: what carries it is the routed path between the two ends.`,
          direction: 'both',
          // Dashed because it is a tunnel; no line style of its own.
          overlay: true,
          ...(logicalView ? { layers: [logicalView] } : {}),
          enabled: true,
          maintenance: false,
          healthRule: { type: 'both-endpoints' },
        } as Partial<LinkData>,
      } as TopoEdge);
    }
  }
  // Cables belong to the physical view.
  if (opts.views?.physical) {
    for (const e of [...edges, ...edgesFromAttached]) {
      const d = e.data as Partial<LinkData>;
      // A management relation is no cable: it shows wherever its ends do.
      if (!d.layer3 && !d.overlay && d.relation !== 'managed') d.layers = [opts.views.physical];
    }
  }

  // Arrange the devices being added, and only those.
  //
  // A discovery never moves anything that is drawn: what stands on the page
  // is a drawing somebody made. A device arriving for the first time was
  // never placed by anyone, so the new ones are arranged by layer, by the
  // arrangement the Arrange by layer button runs: from the links of the
  // run, the direction a device proved a link forwards in, what a MAC
  // table says hangs off which switch, and each device's real size with
  // its name under it. Every existing device stays exactly where it is and
  // is ground the new ones are kept clear of; the new block starts at the
  // left edge of the drawing, under the lowest thing on it.
  const existingNodes = opts.existingNodes ?? [];
  if (nodes.length > 0) {
    const fresh = new Set(nodes.map((n) => n.id));
    // What the arrangement reads is the run's own evidence. A switch no
    // evidence gave a part to is in no layer by what it is: it goes under
    // what it was found through, as a link between two devices found at
    // different distances from the seed runs down from the nearer one
    // wherever one of the two is such a switch. A device nobody logged in
    // to has no distance of its own: it was found through the device that
    // names it, and hangs under that one. A direction a device proved
    // stands, and so does the layer of every device whose part is known.
    const page = [...existingNodes, ...nodes.map((n) => (partUnknown.has(n.id) ? ({ ...n, data: { ...n.data, deviceType: 'generic' } } as TopoNode) : n))];
    const links = [...edges, ...edgesFromAttached].map((e) => {
      const said = (e.data as Partial<LinkData> | undefined)?.direction;
      if (said && said !== 'none') return e;
      if (!partUnknown.has(e.source) && !partUnknown.has(e.target)) return e;
      const sourceRead = loggedInTo.has(e.source);
      const targetRead = loggedInTo.has(e.target);
      // `reverse`: the source end is the way out.
      if (sourceRead !== targetRead) {
        if (waysOut.has(sourceRead ? e.target : e.source)) return e;
        return { ...e, data: { ...e.data, direction: sourceRead ? 'reverse' : 'forward' } } as TopoEdge;
      }
      if (!sourceRead) return e;
      const from = depthOf.get(e.source);
      const to = depthOf.get(e.target);
      if (from === undefined || to === undefined || from === to) return e;
      return { ...e, data: { ...e.data, direction: from < to ? 'reverse' : 'forward' } } as TopoEdge;
    });
    // The other one of a pair that is drawn already (its second chassis, read
    // for the first time, or the peer its cluster names) stands beside it,
    // and not among the devices nobody has seen before.
    for (const n of besideTheirPartner(existingNodes, nodes, [...(opts.existingEdges ?? []), ...links], opts.nodeStyle)) {
      fresh.delete(n.id);
      (n.data as DeviceNodeData).placedBy = 'layout';
    }
    let start = origin;
    if (existingNodes.length) {
      const devices = laidOut([...existingNodes, ...nodes.filter((n) => !fresh.has(n.id))]);
      const feet = footprintsOf(devices, opts.existingEdges ?? [], opts.nodeStyle);
      let left = Infinity;
      let foot = -Infinity;
      for (const n of [...existingNodes, ...devices.filter((d) => !fresh.has(d.id))]) {
        const f = feet.get(n.id);
        const box = f
          ? footprintBox(n.position, f)
          : { x: n.position.x, y: n.position.y, w: n.width ?? n.measured?.width ?? 76, h: n.height ?? n.measured?.height ?? 76 };
        left = Math.min(left, box.x);
        foot = Math.max(foot, box.y + box.h);
      }
      start = { x: Math.round(left), y: Math.round(foot + NEW_BLOCK_DROP) };
    }
    // The seed, where this run drew it: the root where nothing else says
    // which way up a group of devices is.
    const seed = nodes.find((n) => depthOf.get(n.id) === 0)?.id;
    const done = arrangePage(page, links, tierLayout, { nodeStyle: opts.nodeStyle, linkPath: opts.linkPath ?? BUILT_IN_LINK_STYLE.pathType, only: fresh, othersStay: true, unplaced: fresh, origin: start, middle: existingNodes.length === 0, root: seed });
    let k = 0;
    for (const n of nodes) {
      if (!fresh.has(n.id)) continue;
      const at = done.placed.get(n.id);
      if (at) {
        n.position = at;
        // Signed, so a later move by hand is known for one and pins it.
        (n.data as DeviceNodeData).placedBy = 'layout';
      } else {
        // Nothing the arrangement takes for a device: in a row at the start.
        n.position = { x: start.x + (k % LOOSE_ROW) * LOOSE_STEP, y: start.y };
        k += 1;
      }
    }
  }

  // Every link above was written bottom-to-top, which is right for a tier
  // above a tier and wrong for two devices placed side by side. Now that the
  // positions are settled, each one leaves the nearer side.
  const positioned = new Map<string, TopoNode>(
    [...nodes, ...existingNodes].map((n) => [n.id, n]),
  );
  const routed = [...edges, ...edgesFromAttached].map((e) => {
    const source = positioned.get(e.source);
    const target = positioned.get(e.target);
    if (!source || !target) return e;
    return { ...e, ...chooseHandles(source, target) };
  });

  // A switch's part is where it sits among the others. A run that did not
  // read every switch the diagram has around it knows less of that than the
  // one that drew it, and does not correct it.
  const aroundIt = new Map<string, boolean>();
  const beside = new Map<string, string[]>();
  for (const e of rejudged.length ? opts.existingEdges ?? [] : []) {
    const d = e.data as Partial<LinkData> | undefined;
    if (d?.layer3 || d?.overlay || d?.relation === 'managed') continue;
    beside.set(e.source, [...(beside.get(e.source) ?? []), e.target]);
    beside.set(e.target, [...(beside.get(e.target) ?? []), e.source]);
  }
  const drawnAsSwitch = (id: string) => SWITCH_SYMBOLS.has(drawnDataById.get(id)?.deviceType ?? 'generic') && readBefore(drawnDataById.get(id));
  const readAroundIt = (id: string): boolean => {
    if (!drawnAsSwitch(id)) return true;
    const known = aroundIt.get(id);
    if (known !== undefined) return known;
    const reach = new Set([id]);
    for (const at of reach) for (const next of beside.get(at) ?? []) if (drawnAsSwitch(next)) reach.add(next);
    const all = [...reach].every((x) => full.has(x));
    for (const x of reach) aroundIt.set(x, all);
    return all;
  };

  return { nodes, edges: routed, updated, danglingLinks, seenLinks, locations, ports, rejudged: rejudged.filter((r) => readAroundIt(r.id)), readInPart: [...partial], readInFull: [...full], namesNeighbours: [...full].filter((id) => !notAsked.has(id) && (speaks.has(id) || drawnDataById.get(id)?.namesNeighbours)), routesRead: [...routesRead], bundlesRead: withBundles, seenEdges, linkUpdates, mainAddresses, older };
}
