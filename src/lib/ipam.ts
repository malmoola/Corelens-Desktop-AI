/**
 * Address management, built from what the project already knows.
 *
 * The question this answers is the one an engineer asks with a spreadsheet
 * open beside the diagram: *what is on this network, and which address is
 * free?* Everything needed to answer it is already in the project — a device
 * carries its addresses, a crawled device carries its connected routes, which
 * are the real prefixes with the real masks, and its VLANs. None of that is
 * gathered again here; this is the arithmetic over it.
 *
 * Two things it is not. It is not a source of truth that overrides the
 * network: a subnet nobody has scanned shows what is *known*, not what is
 * there, and the counts say so by naming where each address came from. And it
 * ships nothing pre-filled — no example prefixes, no default supernets, no
 * organisation's addressing plan. What is in it is what the operator
 * put there or what discovery found on their own network.
 *
 * IPv4 only for now, deliberately: a v6 subnet's "free addresses" is not a
 * number anyone wants counted, and pretending otherwise would be worse than
 * saying so. IPv6 addresses on a device are listed against the device; they
 * are simply not bucketed into prefixes here.
 */
import type { ProjectDocument, TopoNode } from '../state/store';
import type { DeviceNodeData, VirtualAddress } from '../types/domain';
import { t } from '../i18n';
import { virtualRouterOf } from './attached';
import { allNodes } from './pages';
import { sharedByDesign, virtualAssignment, virtualName } from './virtualAddress';

/**
 * A routing table of its own.
 *
 * Two networks can hold the same addresses and never meet — a lab beside
 * production, or two customers on one engineer's laptop. Everything in the
 * register belongs to exactly one, and uniqueness is `vrf + address` rather
 * than `address`, which is the whole reason this exists.
 */
export interface IpamVrf {
  id: string;
  name: string;
  /** The route distinguisher, where the network has one. Free text: it is
   *  written down to be recognised, not parsed. */
  rd?: string;
  note?: string;
}

/** The VRF everything is in until someone says otherwise. Never stored; a
 *  project with no VRFs behaves exactly as it did before they existed. */
export const DEFAULT_VRF: IpamVrf = { id: 'global', name: 'Global' };

/**
 * A folder for address space, not a subnet anything sits on.
 *
 * `10.0.0.0/8` holds Region North holds Site Alpha holds the subnets people are
 * actually addressed out of. Two things a flat list cannot do: roll a
 * utilisation figure up to "how full is this site", and say what has *not*
 * been handed out yet, which is what allocating the next free /26 needs.
 */
export interface IpamContainer {
  id: string;
  parentId?: string;
  name: string;
  cidr: string;
  note?: string;
  vrfId?: string;
}

/** A subnet the operator declared by hand, as it is kept on the project. */
export interface IpamSubnet {
  id: string;
  /** `10.0.0.0/24`. The one field that must parse. */
  cidr: string;
  name?: string;
  vlan?: number;
  note?: string;
  vrfId?: string;
  /** The container it was allocated out of, where it was. */
  containerId?: string;
  /** Where it is and whose it is. An address in it with no site or
   *  tenant of its own takes these. */
  siteId?: string;
  tenantId?: string;
  /** Values of the operator's own fields, by field id. */
  custom?: Record<string, string>;
}

/**
 * Where something physically is — a building, a data centre, a
 * branch. A list of its own, rather than free text on every record, so that
 * "HQ" and "hq " are one place and renaming it renames it everywhere.
 */
export interface IpamSite {
  id: string;
  name: string;
  note?: string;
}

/**
 * Whose something is — a department, a business unit, a customer of
 * the network. The same shape as a site and a separate list, because where a
 * subnet is and who it belongs to are independent: one building holds several
 * tenants and one tenant spans several buildings.
 */
export interface IpamTenant {
  id: string;
  name: string;
  note?: string;
}

/** What a custom field holds, which decides how a value is checked. */
export type CustomFieldType = 'text' | 'number' | 'choice' | 'date';

export const CUSTOM_FIELD_TYPES: CustomFieldType[] = ['text', 'number', 'choice', 'date'];

/**
 * A field the operator adds to the register — "circuit id",
 * "cost centre", "patch panel". Defined once, then offered on every record it
 * applies to, filterable as `name:value` and choosable as a column.
 */
export interface IpamCustomField {
  id: string;
  name: string;
  type: CustomFieldType;
  /** The allowed answers, for `choice`. */
  choices?: string[];
  /** Which records carry it. */
  on: ('subnet' | 'address')[];
}

/**
 * What an address is spoken for as.
 *
 * The three are not decoration: they are what makes a free count mean
 * anything. *reserved* is held for something not built yet, *in use* is a real
 * address on something not drawn — a printer, a server, a static lease — and
 * *excluded* is an address nobody may hand out, which is neither free nor in
 * use and has to be subtracted from both.
 */
export type EntryKind = 'reserved' | 'in-use' | 'excluded';

export const ENTRY_KINDS: EntryKind[] = ['reserved', 'in-use', 'excluded'];

/**
 * How an address is used, where the register knows.
 *
 * Separate from the kind above, which says whether an address may be handed
 * out. This says what it *is*, and it is the difference between a printer and
 * a gateway when someone is reading the subnet to decide where to put a new
 * box.
 */
export type AssignmentType =
  | 'static'
  | 'dhcp'
  | 'dhcp-reservation'
  | 'gateway'
  | 'infrastructure'
  | 'virtual-ip'
  | 'loopback'
  | 'transit'
  | 'unknown';

export const ASSIGNMENT_TYPES: AssignmentType[] = [
  'static', 'dhcp', 'dhcp-reservation', 'gateway', 'infrastructure',
  'virtual-ip', 'loopback', 'transit', 'unknown',
];

/** An address the register itself holds, rather than one read off a device. */
export interface IpamEntry {
  id: string;
  address: string;
  label: string;
  kind: EntryKind;
  note?: string;
  /** What is actually on the address, where it is known. */
  assignment?: AssignmentType;
  hostname?: string;
  fqdn?: string;
  mac?: string;
  owner?: string;
  purpose?: string;
  /** Which routing table. Absent means the default one. */
  vrfId?: string;
  /** Free labels an operator puts on an address — "core", "pci",
   *  "to-decommission". Lower-cased on the way in so `PCI` and `pci` are one
   *  tag; a register where they are two is a register nobody trusts. */
  tags?: string[];
  /** Where and whose, where it differs from its subnet. */
  siteId?: string;
  tenantId?: string;
  /** Values of the operator's own fields, by field id. */
  custom?: Record<string, string>;
  /** The device on the diagram this address is on, by node id, and
   *  which of its interfaces. The link is the node, not its name, so renaming
   *  the device on the diagram does not break it. */
  deviceId?: string;
  deviceInterface?: string;
}

/**
 * A span of a subnet spoken for as a whole.
 *
 * The reason this exists rather than two hundred `excluded` records: a DHCP
 * pool is one decision, and an engineer will mark one range where they will
 * never mark two hundred addresses. Without it a pool reads as empty space,
 * someone takes the "next free" address out of the middle of it, and the
 * server leases the same one to a laptop that afternoon.
 */
export type RangeKind = 'dhcp' | 'excluded';

export const RANGE_KINDS: RangeKind[] = ['dhcp', 'excluded'];

export interface IpamRange {
  id: string;
  /** First and last address of the span, inclusive. */
  from: string;
  to: string;
  kind: RangeKind;
  name?: string;
  note?: string;
  /** The routing table it is in. Absent means the Global one, which is
   *  where every range saved before this field was. */
  vrfId?: string;
}

/** The shape, kept so a project saved that morning still opens.
 *  `migrate.ts` turns it into entries; nothing else reads it. */
export interface IpamReservation {
  id: string;
  address: string;
  label: string;
  note?: string;
}

/** The project's half of all this: declarations, never discoveries. */
/** One thing that happened to the register. */
export interface IpamAuditEntry {
  id: string;
  /** Epoch milliseconds. */
  at: number;
  /** 'added' | 'edited' | 'removed' | 'split' | 'merged' | 'allocated'. */
  action: string;
  /** 'subnet' | 'address' | 'range' | 'container' | 'vrf'. */
  object: string;
  /** What it was, in the words the table shows — `10.20.30.0/24`. */
  label: string;
  /** Field-by-field, for the readable diff. Only what changed. */
  changes?: { field: string; before?: string; after?: string }[];
}

/**
 * A filter worth keeping.
 *
 * "Everything a crawl found in VLAN 14 that nobody has tagged" is
 * `source:crawled vlan:14 -tag:audited` — a sentence worth writing once and
 * not retyping. A view is only the query: it holds no addresses, so it can
 * never go stale, and it answers freshly every time it is opened.
 */
export interface IpamView {
  id: string;
  name: string;
  query: string;
}

export interface IpamState {
  subnets?: IpamSubnet[];
  entries?: IpamEntry[];
  /** DHCP pools and excluded spans. */
  ranges?: IpamRange[];
  /** The hierarchy, the routing tables, and what happened. */
  containers?: IpamContainer[];
  vrfs?: IpamVrf[];
  audit?: IpamAuditEntry[];
  /** Filters worth keeping, by name. */
  views?: IpamView[];
  /** Places, owners, and the operator's own fields. */
  sites?: IpamSite[];
  tenants?: IpamTenant[];
  customFields?: IpamCustomField[];
  /** Pre-LT-289. Read only by the migration. */
  reservations?: IpamReservation[];
}

/** The most history a project carries. Past this the oldest go: a register's
 *  history is worth keeping, and worth keeping bounded — this travels inside
 *  every exported package. */
export const AUDIT_LIMIT = 500;

/** Where the register learned an address. A typed one carries a `kind`. */
export type AddressSource = 'drawn' | 'crawled' | 'typed';

export interface IpamAddress {
  address: string;
  /** Sorts and compares as a number, which is the whole reason this exists. */
  value: number;
  /** Set where the row is a span of addresses, a translation pool read off a
   *  firewall: its last address, the first being `address`. */
  to?: string;
  toValue?: number;
  label: string;
  source: AddressSource;
  /** Set when `source` is 'typed' — what the register holds it as. */
  kind?: EntryKind;
  /** Set when `source` is 'typed' — so the row can be edited or removed. */
  entryId?: string;
  nodeId?: string;
  /** Which of the device's addresses this is: the id lets an edit
   *  here write through to the right one on the device. */
  addressId?: string;
  /** Which of the device's addresses this is — "Management", "Loopback0". */
  interfaceLabel?: string;
  mac?: string;
  vlan?: string;
  note?: string;
  assignment?: AssignmentType;
  hostname?: string;
  fqdn?: string;
  owner?: string;
  purpose?: string;
  /** Set when the address falls inside a range. */
  inRange?: { id: string; kind: RangeKind; name?: string };
  /** Which routing table this is in. */
  vrfId: string;
  /** The tags on the entry behind this address, where there is one. */
  tags?: string[];
  /** Where and whose, with where the answer came from — its own
   *  record, the device it is on, or the subnet it is in. A value inherited
   *  from the subnet reads differently from one set on the address, and the
   *  table says which. */
  site?: { name: string; from: 'own' | 'device' | 'subnet' };
  tenant?: { name: string; from: 'own' | 'subnet' };
  /** The operator's own fields, by field id. */
  custom?: Record<string, string>;
  /** The device this address is on. Set for an address read off a
   *  device, and for a typed one linked to a device. `deviceMissing` is a link
   *  whose device has since been deleted from the diagram. */
  deviceLabel?: string;
  deviceInterface?: string;
  deviceMissing?: boolean;
  /** For a typed address linked to a device that is still drawn: that
   *  device's id, so the row can lead to it. One read off a device has
   *  `nodeId` for the same. */
  deviceId?: string;
  /** Set where a run read the address as nobody's own: what it is, and the
   *  devices that answer for it. */
  virtual?: { kind: string; name: string; on: string[] };
}

export type SubnetOrigin = 'declared' | 'connected route' | 'from addresses';

export interface IpamBlock {
  cidr: string;
  /** Network address as a number, and the prefix length, for containment. */
  network: number;
  prefix: number;
  name?: string;
  vlan?: number;
  note?: string;
  origin: SubnetOrigin;
  /** Addresses that belong here, in address order. */
  addresses: IpamAddress[];
  /** Usable host addresses: the block minus network and broadcast, except
   *  for /31 and /32 where every address is usable (RFC 3021). */
  usable: number;
  /** Addresses something is on: devices, plus entries held as reserved or in
   *  use. An excluded address is not one of these. */
  used: number;
  /** Addresses nobody may hand out. Subtracted from free, counted in neither. */
  excluded: number;
  /** Usable addresses inside a DHCP pool. Not free to hand out by
   *  hand, and not "used" either — a server owns them. */
  pooled: number;
  free: number;
  /** The ranges that fall in this block, in address order. */
  ranges: (IpamRange & { fromValue: number; toValue: number; size: number })[];
  /** The lowest usable address nothing is on, or null when the block is full
   *  or too large to walk (anything shorter than a /16 — a /8 has sixteen
   *  million addresses and the answer is always "the second one"). */
  nextFree: string | null;
  /** Set when the subnet is in the register by hand, which is what makes it
   *  editable. A derived block has none until it is adopted. */
  subnetId?: string;
  /** Set when a block the operator declared is also one the network confirms —
   *  a device's connected route, or simply addresses sitting in it. Adopting a
   *  subnet must not hide where it came from. */
  alsoDerived?: Exclude<SubnetOrigin, 'declared'>;
  /** The interface a connected route named, kept as a suggestion for the name
   *  field even after the subnet is declared. */
  routeInterface?: string;
  /** Which routing table, and which folder of address space. */
  vrfId: string;
  containerId?: string;
  /** From the declared subnet. */
  siteId?: string;
  tenantId?: string;
  custom?: Record<string, string>;
}

export interface IpamConflict {
  vrfId: string;
  cidr: string;
  address: string;
  holders: { nodeId: string; label: string }[];
}

/**
 * A DHCP pool at odds with the register.
 *
 * `pools-overlap` is two pools in one routing table that share addresses:
 * two servers, or two scopes on one, that will lease the same address to
 * two hosts. `held-in-pool` is an address kept by hand (static, or
 * reserved for something other than a DHCP reservation) inside a pool,
 * which the server will lease to somebody else.
 */
export interface IpamPoolConflict {
  kind: 'pools-overlap' | 'held-in-pool';
  vrfId: string;
  cidr: string;
  ranges: { id: string; from: string; to: string; name?: string }[];
  /** For `pools-overlap`, the shared span. */
  from?: string;
  to?: string;
  /** For `held-in-pool`, the address and the record holding it. */
  address?: string;
  label?: string;
  entryId?: string;
}

export interface IpamContainerNode {
  id: string;
  name: string;
  cidr: string;
  network: number;
  prefix: number;
  vrfId: string;
  note?: string;
  parentId?: string;
  children: IpamContainerNode[];
  /** Subnets directly inside this container and no deeper one. */
  subnets: IpamBlock[];
  /** Every address of the block, used or not. */
  capacity: number;
  /** Address space already given to a child container or a subnet — the area
   *  it covers, so an overlap is not counted twice. */
  allocated: number;
  /** Set when children overlap each other, which is a fact about the data
   *  rather than an error: a subnet and a container can describe the same
   *  addresses, and the rollup would otherwise hide it behind a total. */
  overlapping?: boolean;
  freeSpace: number;
  /** Rolled up from everything underneath. */
  usable: number;
  used: number;
}

export interface IpamModel {
  blocks: IpamBlock[];
  vrfs: IpamVrf[];
  containers: IpamContainerNode[];
  conflicts: IpamConflict[];
  /** DHCP pools that overlap, and addresses held by hand inside a pool. */
  poolConflicts: IpamPoolConflict[];
  /** Addresses that parse but sit in no block — only possible when a block
   *  was removed while something was still on it. Kept visible rather than
   *  dropped: an address that vanishes from a register is worse than one in
   *  an awkward place. */
  loose: IpamAddress[];
  /** Devices carrying an address that is not IPv4, or not an address at all. */
  skipped: { nodeId: string; label: string; address: string }[];
}

const V4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/;

/** An IPv4 address as a number, or null when it is not one. */
export function toValue(address: string): number | null {
  const m = V4.exec(address.trim());
  if (!m) return null;
  const octets = m.slice(1, 5).map(Number);
  if (octets.some((o) => o > 255)) return null;
  return octets.reduce((acc, o) => acc * 256 + o, 0);
}

/**
 * The address in one written with its prefix, `10.20.30.4/24`; anything else
 * as it is. A subnet written the same way, `10.20.30.0/24`, is no device's
 * address and stays whole, so it is not read as one.
 */
export function hostOf(address: string): string {
  const text = (address ?? '').trim();
  const cidr = parseCidr(text);
  if (!cidr) return text;
  const host = text.split('/')[0]!.trim();
  return cidr.prefix <= 30 && toValue(host) === cidr.network ? text : host;
}

export function toAddress(value: number): string {
  return [24, 16, 8, 0].map((shift) => Math.floor(value / 2 ** shift) % 256).join('.');
}

/** `10.0.0.0/24` as its network number and prefix, or null. */
export function parseCidr(cidr: string): { network: number; prefix: number } | null {
  const [head, tail, ...rest] = cidr.trim().split('/');
  if (rest.length || !head || tail === undefined) return null;
  const prefix = Number(tail);
  if (!Number.isInteger(prefix) || prefix < 0 || prefix > 32 || tail.trim() === '') return null;
  const value = toValue(head);
  if (value === null) return null;
  const size = 2 ** (32 - prefix);
  return { network: Math.floor(value / size) * size, prefix };
}

/** The IPv4 addresses a virtual address stands for, first and last: one
 *  address, or a pool's span. */
export function spanOf(v: Pick<VirtualAddress, 'address' | 'to'>): { from: number; to: number } | null {
  const from = toValue(v.address);
  const to = v.to ? toValue(v.to) : from;
  return from === null || to === null || to < from ? null : { from, to };
}

/** Whether a row stands for an address: its own, or one inside its span. */
export const covers = (a: Pick<IpamAddress, 'value' | 'toValue'>, value: number): boolean =>
  value >= a.value && value <= (a.toValue ?? a.value);

/** A row's address as it is written: one, or the first and the last. */
export const writtenAddress = (a: Pick<IpamAddress, 'address' | 'to'>): string => (a.to ? `${a.address}-${a.to}` : a.address);

/** The canonical form: the network address, not whatever was typed inside it. */
export function normaliseCidr(cidr: string): string | null {
  const parsed = parseCidr(cidr);
  return parsed ? `${toAddress(parsed.network)}/${parsed.prefix}` : null;
}

/** Why a typed subnet cannot be used, in the words to put under the field. */
export function subnetProblem(cidr: string): string | null {
  if (!cidr.trim()) return 'Give a subnet, like 10.20.30.0/24.';
  return parseCidr(cidr) ? null : 'That is not an IPv4 subnet. It wants an address and a prefix, like 10.20.30.0/24.';
}

/** Why a typed range cannot be used, in the words to put under the field. */
export function rangeProblem(from: string, to: string, block?: { network: number; prefix: number }): string | null {
  const a = toValue(from);
  const b = toValue(to);
  if (a === null) return 'The first address is not an IPv4 address.';
  if (b === null) return 'The last address is not an IPv4 address.';
  if (b < a) return 'The last address comes before the first one.';
  if (block && (!contains(block, a) || !contains(block, b))) return 'The range has to sit inside the subnet.';
  return null;
}

function contains(block: { network: number; prefix: number }, value: number): boolean {
  const size = 2 ** (32 - block.prefix);
  return value >= block.network && value < block.network + size;
}

function usableOf(prefix: number): number {
  const size = 2 ** (32 - prefix);
  return prefix >= 31 ? size : Math.max(size - 2, 0);
}

/** The /24 an address sits in — the fallback when nothing declares its mask —
 *  or, for a span that is in no one /24, the smallest network that holds it. */
function twentyFourOf(value: number, to = value): { network: number; prefix: number } {
  let prefix = 24;
  while (Math.floor(value / 2 ** (32 - prefix)) !== Math.floor(to / 2 ** (32 - prefix))) prefix -= 1;
  const size = 2 ** (32 - prefix);
  return { network: Math.floor(value / size) * size, prefix };
}

const text = (v: unknown) => (typeof v === 'string' && v.trim() ? v.trim() : undefined);

/**
 * Everything the project knows about addresses, bucketed into blocks.
 *
 * Blocks come from three places, in this order of authority: what the operator
 * declared, the connected routes a crawl read off the devices themselves (a
 * route to one host is a device's own address or a loopback, and no subnet), and
 * failing both, the /24 around an address that is otherwise homeless. An
 * address lands in the *most specific* block that contains it, which is what
 * the device's own routing table would do with it.
 */
export function buildIpam(nodes: readonly TopoNode[], state: IpamState | undefined): IpamModel {
  const blocks: IpamBlock[] = [];
  // The blocks by routing table, then by prefix length, then by network
  // address. A register of a crawled campus holds thousands of subnets and
  // tens of thousands of addresses, and finding an address's subnet by
  // trying every block was the square of that on every edit; this finds it
  // in at most 33 lookups, one per prefix length.
  const byVrf = new Map<string, Map<number, IpamBlock>[]>();
  const tableOf = (vrfId: string) => {
    let table = byVrf.get(vrfId);
    if (!table) {
      table = Array.from({ length: 33 }, () => new Map<number, IpamBlock>());
      byVrf.set(vrfId, table);
    }
    return table;
  };
  const add = (
    parsed: { network: number; prefix: number },
    origin: SubnetOrigin,
    extra: Partial<IpamBlock> & { vrfId?: string } = {},
  ) => {
    const cidr = `${toAddress(parsed.network)}/${parsed.prefix}`;
    const vrfId = extra.vrfId ?? DEFAULT_VRF.id;
    // Keyed by routing table as well as prefix: the same subnet in two VRFs is
    // two subnets, and that is the point of having them.
    const table = tableOf(vrfId);
    const already = table[parsed.prefix]!.get(parsed.network);
    if (already) {
      // A subnet the operator declared *and* the network confirms. Adopting
      // one must not throw away the fact that a device routes it.
      if (origin !== 'declared' && !already.alsoDerived) already.alsoDerived = origin;
      if (extra.routeInterface && !already.routeInterface) already.routeInterface = extra.routeInterface;
      return;
    }
    const block: IpamBlock = {
      cidr,
      network: parsed.network,
      prefix: parsed.prefix,
      origin,
      addresses: [],
      usable: usableOf(parsed.prefix),
      used: 0,
      excluded: 0,
      pooled: 0,
      ranges: [],
      free: usableOf(parsed.prefix),
      nextFree: null,
      ...extra,
      // After the spread: `extra` carries an explicit `vrfId: undefined` when
      // the caller did not set one, which would undo the default above.
      vrfId,
    };
    blocks.push(block);
    table[parsed.prefix]!.set(parsed.network, block);
  };

  for (const s of state?.subnets ?? []) {
    const parsed = parseCidr(s.cidr);
    if (!parsed) continue;
    add(parsed, 'declared', {
      name: s.name, vlan: s.vlan, note: s.note, subnetId: s.id,
      vrfId: s.vrfId, containerId: s.containerId,
      siteId: s.siteId, tenantId: s.tenantId, custom: s.custom,
    });
  }

  // Ids to names, once. An id with no name behind it — a site since
  // removed — resolves to nothing, which is the honest answer.
  // The first of each id, as a search from the front would find it.
  const firstNames = (list: readonly { id: string; name: string }[] | undefined) => {
    const names = new Map<string, string>();
    for (const x of list ?? []) if (!names.has(x.id)) names.set(x.id, x.name);
    return names;
  };
  const siteNames = firstNames(state?.sites);
  const tenantNames = firstNames(state?.tenants);
  const siteName = (id?: string) => (id ? siteNames.get(id) : undefined);
  const tenantName = (id?: string) => (id ? tenantNames.get(id) : undefined);
  const labelOf = new Map<string, string>();
  for (const n of nodes) {
    if (n.type === 'device') labelOf.set(n.id, text((n.data as Partial<DeviceNodeData>)?.label) ?? n.id);
  }

  const addresses: IpamAddress[] = [];
  const skipped: IpamModel['skipped'] = [];
  // What the devices answer for and none owns, by address: a gateway pair
  // both list the one, and it is one address.
  const virtual = new Map<number, { is: VirtualAddress; at: { id: string; label: string; interface?: string }[] }>();
  // The same of the pools they translate to, by first and last address.
  const pools = new Map<string, { from: number; to: number; is: VirtualAddress; at: { id: string; label: string; interface?: string }[] }>();

  for (const n of nodes) {
    if (n.type !== 'device') continue;
    const d = (n.data ?? {}) as Partial<DeviceNodeData>;
    const label = text(d.label) ?? n.id;
    // Connected routes are the only place a real mask is known, so they make
    // blocks before anything is placed in them.
    for (const r of d.inventory?.routes ?? []) {
      if (r.family !== 4 || r.protocol !== 'connected') continue;
      const parsed = parseCidr(r.prefix);
      // A platform lists each of its own addresses as a route to that one
      // host. As a subnet it took the address out of the subnet it is on,
      // which then stood empty with the address offered as free.
      if (parsed && parsed.prefix < 32) add(parsed, 'connected route', { name: text(r.interface), routeInterface: text(r.interface) });
    }
    for (const v of d.inventory?.virtualAddresses ?? []) {
      const at = { id: n.id, label, ...(text(v.interface) ? { interface: text(v.interface) } : {}) };
      const span = spanOf(v);
      if (!span) continue;
      if (span.to > span.from) {
        const key = `${span.from}-${span.to}`;
        const had = pools.get(key);
        if (!had) pools.set(key, { ...span, is: v, at: [at] });
        else if (!had.at.some((x) => x.id === n.id)) had.at.push(at);
        continue;
      }
      const had = virtual.get(span.from);
      // The word of a device that answers for it beats one that heard it.
      if (!had || (v.own && !had.is.own)) virtual.set(span.from, { is: v, at: [at] });
      else if (v.own === had.is.own && !had.at.some((x) => x.id === n.id)) had.at.push(at);
    }
    for (const a of d.addresses ?? []) {
      const host = hostOf(a.address);
      const value = toValue(host);
      if (value === null) {
        if (text(a.address)) skipped.push({ nodeId: n.id, label, address: a.address.trim() });
        continue;
      }
      addresses.push({
        address: host,
        value,
        label,
        // A device on the diagram is in the default routing table: nothing on
        // a drawing says which VRF a box is in, and inventing one would be a
        // guess dressed as a fact.
        vrfId: DEFAULT_VRF.id,
        source: d.discoveredVia ? 'crawled' : 'drawn',
        nodeId: n.id,
        addressId: a.id,
        interfaceLabel: text(a.label),
        mac: text(d.mac),
        vlan: text(d.vlan),
        hostname: text(d.hostname),
        // A device's own address is on that device, and where the
        // device says it is is a more specific answer than its subnet's.
        deviceLabel: label,
        ...(text(d.site) ? { site: { name: text(d.site)!, from: 'device' as const } } : {}),
      });
    }
  }

  // On the list of a device that answers for it, the row is that device's
  // and says what the address is; elsewhere it is a row of its own, beside
  // whatever else is drawn on the address and should not be.
  const onDevices = new Map<number, IpamAddress[]>();
  if (virtual.size > 0) for (const a of addresses) if (virtual.has(a.value)) onDevices.set(a.value, [...(onDevices.get(a.value) ?? []), a]);
  const virtualRow = (value: number, is: VirtualAddress, at: { id: string; label: string; interface?: string }[]): IpamAddress => {
    at.sort((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true }));
    // A device drawn on two pages is one device, and named once.
    const said = { kind: is.kind, name: virtualName(is), on: is.own ? [...new Set(at.map((x) => x.label))] : [] };
    const first = at[0]!;
    return {
      address: toAddress(value),
      value,
      label: said.name,
      vrfId: DEFAULT_VRF.id,
      source: 'crawled',
      assignment: virtualAssignment(is.kind),
      virtual: said,
      note: t(is.own ? 'ipam.virtual.heldBy' : 'ipam.virtual.heardBy', { list: [...new Set(at.map((x) => [x.label, x.interface].filter(Boolean).join(' ')))].join(', ') }),
      ...(is.own ? { deviceId: first.id, deviceLabel: first.label, ...(first.interface ? { deviceInterface: first.interface } : {}) } : {}),
    };
  };
  for (const [value, { is, at }] of virtual) {
    const holders = (onDevices.get(value) ?? []).filter((a) => at.some((x) => x.id === a.nodeId) || virtualRouterOf(a.mac));
    // A translation to an interface's address is that interface's.
    if (holders.length > 0 && !sharedByDesign(is.kind)) continue;
    const row = virtualRow(value, is, at);
    for (const a of holders) Object.assign(a, { virtual: row.virtual, assignment: row.assignment });
    if (holders.length === 0) addresses.push(row);
  }

  for (const e of entriesOf(state)) {
    const value = toValue(e.address ?? '');
    if (value === null) continue;
    addresses.push({
      address: e.address.trim(),
      value,
      label: e.label.trim() || e.kind,
      vrfId: e.vrfId ?? DEFAULT_VRF.id,
      source: 'typed',
      kind: e.kind,
      entryId: e.id,
      note: text(e.note),
      assignment: e.assignment,
      hostname: text(e.hostname),
      fqdn: text(e.fqdn),
      mac: text(e.mac),
      owner: text(e.owner),
      purpose: text(e.purpose),
      ...(e.tags?.length ? { tags: e.tags } : {}),
      ...(siteName(e.siteId) ? { site: { name: siteName(e.siteId)!, from: 'own' as const } } : {}),
      ...(tenantName(e.tenantId) ? { tenant: { name: tenantName(e.tenantId)!, from: 'own' as const } } : {}),
      ...(e.custom && Object.keys(e.custom).length ? { custom: e.custom } : {}),
      ...(e.deviceId
        ? labelOf.has(e.deviceId)
          ? { deviceId: e.deviceId, deviceLabel: labelOf.get(e.deviceId), deviceInterface: text(e.deviceInterface) }
          : { deviceMissing: true, deviceInterface: text(e.deviceInterface) }
        : {}),
    });
  }

  /** The most specific block holding an address, *inside its own routing
   *  table* — a /30 inside a declared /16 wins, exactly as the routing table
   *  would have it, and a block in another VRF is not a candidate at all. */
  const holderOf = (value: number, vrfId: string = DEFAULT_VRF.id): IpamBlock | undefined => {
    const table = byVrf.get(vrfId);
    if (!table) return undefined;
    for (let prefix = 32; prefix >= 0; prefix -= 1) {
      const level = table[prefix]!;
      if (level.size === 0) continue;
      const size = 2 ** (32 - prefix);
      const found = level.get(Math.floor(value / size) * size);
      if (found) return found;
    }
    return undefined;
  };

  // Anything still homeless makes its own /24, so nothing is invisible. An
  // address that already has a home *confirms* it: a subnet someone declared
  // and then put devices on was still derived from those addresses, and
  // adopting it must not erase that.
  for (const a of addresses) {
    const holder = holderOf(a.value, a.vrfId);
    if (holder) {
      if (holder.origin === 'declared' && !holder.alsoDerived) holder.alsoDerived = 'from addresses';
      continue;
    }
    add(twentyFourOf(a.value), 'from addresses', { vrfId: a.vrfId });
  }

  // A pool is one row, and not one for each of its addresses: a row in each
  // subnet it runs through, holding the part of it that is there.
  for (const { from, to, is, at } of pools.values()) {
    const row = virtualRow(from, is, at);
    // Where the subnet that holds the pool's addresses may change.
    const edges = new Set([from]);
    for (const b of blocks) {
      if (b.vrfId !== DEFAULT_VRF.id) continue;
      for (const edge of [b.network, b.network + 2 ** (32 - b.prefix)]) if (edge > from && edge <= to) edges.add(edge);
    }
    const starts = [...edges].sort((x, y) => x - y);
    let last: { row: IpamAddress; holder: IpamBlock | undefined } | undefined;
    starts.forEach((start, i) => {
      const end = (starts[i + 1] ?? to + 1) - 1;
      const holder = holderOf(start);
      if (!holder) add(twentyFourOf(start, end), 'from addresses');
      if (last && last.holder && last.holder === holder) {
        Object.assign(last.row, { to: toAddress(end), toValue: end });
        return;
      }
      last = { holder, row: { ...row, address: toAddress(start), value: start, ...(end > start ? { to: toAddress(end), toValue: end } : {}) } };
      addresses.push(last.row);
    });
  }

  // Each address's home, now that every block exists: asked once and used
  // both to file it and to find the ones with none.
  const loose: IpamAddress[] = [];
  for (const a of addresses) {
    const holder = holderOf(a.value, a.vrfId);
    if (!holder) {
      loose.push(a);
      continue;
    }
    holder.addresses.push(a);
    // What the address does not say for itself, its subnet says.
    if (!a.site && siteName(holder.siteId)) a.site = { name: siteName(holder.siteId)!, from: 'subnet' };
    if (!a.tenant && tenantName(holder.tenantId)) a.tenant = { name: tenantName(holder.tenantId)!, from: 'subnet' };
  }

  // Spans, placed in whichever block holds their first address.
  for (const r of state?.ranges ?? []) {
    const fromValue = toValue(r.from ?? '');
    const toValueEnd = toValue(r.to ?? '');
    if (fromValue === null || toValueEnd === null || toValueEnd < fromValue) continue;
    const holder = holderOf(fromValue, r.vrfId ?? DEFAULT_VRF.id);
    if (!holder) continue;
    holder.ranges.push({ ...r, fromValue, toValue: toValueEnd, size: toValueEnd - fromValue + 1 });
  }

  // Each routing table's blocks in address order, the larger first where
  // two start together. A block's subnets are then the run straight after
  // it that starts inside it: an aligned block that starts inside another
  // is always smaller than it.
  const ordered = new Map<string, IpamBlock[]>();
  for (const b of blocks) {
    const list = ordered.get(b.vrfId);
    if (list) list.push(b);
    else ordered.set(b.vrfId, [b]);
  }
  const positionOf = new Map<IpamBlock, number>();
  for (const list of ordered.values()) {
    list.sort((x, y) => x.network - y.network || x.prefix - y.prefix);
    list.forEach((b, i) => positionOf.set(b, i));
  }

  for (const b of blocks) {
    b.addresses.sort((x, y) => x.value - y.value || x.label.localeCompare(y.label));
    b.ranges.sort((x, y) => x.fromValue - y.fromValue);

    /** Every usable address of this block a range covers, by kind. Counted by
     *  walking only where the block is small enough to walk; a /8 with a pool
     *  in it is counted by arithmetic instead. */
    const size = 2 ** (32 - b.prefix);
    const firstUsable = b.prefix >= 31 ? b.network : b.network + 1;
    const lastUsable = b.prefix >= 31 ? b.network + size - 1 : b.network + size - 2;
    const clamp = (r: { fromValue: number; toValue: number }) => {
      const from = Math.max(r.fromValue, firstUsable);
      const to = Math.min(r.toValue, lastUsable);
      return to < from ? null : { from, to };
    };

    // By address, not by row: a device with two names on one address is one
    // address taken, and an excluded address is neither used nor free.
    const excluded = new Set<number>();
    const used = new Set<number>();
    for (const a of b.addresses) {
      if (a.toValue === undefined) (a.kind === 'excluded' ? excluded : used).add(a.value);
      // A pool written as a whole network holds its hosts, and neither this
      // subnet's network address nor its broadcast one.
      else for (let v = Math.max(a.value, firstUsable); v <= Math.min(a.toValue, lastUsable); v += 1) used.add(v);
    }
    // An address both excluded and in use is in use; the exclusion is the
    // thing that turned out to be wrong, and hiding it would be the lie.
    for (const v of used) excluded.delete(v);

    // A range's addresses, minus anything already counted as used or
    // excluded on its own — a DHCP reservation inside its own pool is one
    // address, not two.
    let pooled = 0;
    let rangeExcluded = 0;
    const covered = new Set<number>();
    for (const r of b.ranges) {
      const span = clamp(r);
      if (!span) continue;
      let count = span.to - span.from + 1;
      // Walk only what is worth walking; beyond that the overlap with
      // individual records is a rounding error on a number in the millions.
      if (count <= 65536) {
        count = 0;
        for (let v = span.from; v <= span.to; v += 1) {
          if (covered.has(v)) continue;
          covered.add(v);
          if (used.has(v) || excluded.has(v)) continue;
          count += 1;
        }
      }
      if (r.kind === 'dhcp') pooled += count;
      else rangeExcluded += count;
    }

    // The subnets inside this one, in its routing table: each is somebody
    // else's to address out of, whole. An address is filed in the most
    // specific subnet that holds it, so this one's own list says nothing
    // of what is on them, and it used to offer, as its next free address,
    // one a router was on. Only the outermost are kept: what is inside
    // them is inside their span.
    const nested: { fromValue: number; toValue: number }[] = [];
    const peers = ordered.get(b.vrfId)!;
    for (let i = positionOf.get(b)! + 1; i < peers.length; i += 1) {
      const x = peers[i]!;
      if (!contains(b, x.network)) break;
      const span = { fromValue: x.network, toValue: x.network + 2 ** (32 - x.prefix) - 1 };
      const last = nested[nested.length - 1];
      if (!last || span.fromValue > last.toValue) nested.push(span);
    }
    // How many of this subnet's usable addresses they take, less what a
    // range of this subnet has already counted over the same addresses.
    let held = 0;
    for (const span of nested) {
      const part = clamp(span);
      if (!part) continue;
      held += part.to - part.from + 1;
      for (let v = part.from; v <= part.to && part.to - part.from < 65536; v += 1) if (covered.has(v)) held -= 1;
    }

    b.used = used.size;
    b.excluded = excluded.size + rangeExcluded;
    b.pooled = pooled;
    b.free = Math.max(b.usable - b.used - b.excluded - b.pooled - Math.max(held, 0), 0);
    b.nextFree = nextFreeIn(b, new Set([...used, ...excluded]), [...b.ranges, ...nested]);

    // Tell each address which range it sits in, so the row can say so.
    for (const a of b.addresses) {
      const r = b.ranges.find((x) => a.value >= x.fromValue && a.value <= x.toValue);
      if (r) a.inRange = { id: r.id, kind: r.kind, name: r.name };
    }
  }

  blocks.sort((a, b) => a.vrfId.localeCompare(b.vrfId) || a.network - b.network || a.prefix - b.prefix);

  return {
    blocks,
    loose,
    skipped,
    vrfs: vrfsOf(state),
    containers: containerTree(state, blocks),
    conflicts: conflictsIn(blocks),
    poolConflicts: poolConflictsIn(blocks),
  };
}

/** The last model built, and the pages and register it was built from. */
let lastModel: { pages: unknown; ipam: unknown; model: IpamModel } | null = null;

/**
 * The register's model for a document, built once for its pages and its
 * register as they stand.
 *
 * The register screen shows its tree, its table or workbench and its
 * dashboard at once, and each used to build the model for itself, again
 * after every change anywhere in the project. The model depends on the
 * pages and the register only, and both are replaced rather than changed
 * in place, so the same two give the same model and it is handed out
 * again. The model is read-only to everyone who is given it.
 */
export function ipamModelOf(doc: Pick<ProjectDocument, 'pages' | 'ipam'>): IpamModel {
  if (lastModel && lastModel.pages === doc.pages && lastModel.ipam === doc.ipam) return lastModel.model;
  const model = buildIpam(allNodes(doc), doc.ipam);
  lastModel = { pages: doc.pages, ipam: doc.ipam, model };
  return model;
}

/**
 * Pools that overlap, and addresses held by hand inside a pool.
 *
 * The pools are the ones typed into the register: Corelens reads leases but
 * never holds a server's scopes, so this is about what the register says.
 * An excluded span inside a pool is how a scope's exclusions are written
 * down, and a static address inside one is where it belongs; a DHCP
 * reservation inside its pool is what a reservation is. None is reported.
 */
export function poolConflictsIn(blocks: readonly IpamBlock[]): IpamPoolConflict[] {
  const out: IpamPoolConflict[] = [];
  const named = (r: IpamBlock['ranges'][number]) => ({ id: r.id, from: r.from, to: r.to, ...(r.name ? { name: r.name } : {}) });
  const pairs = new Set<string>();
  for (const b of blocks) {
    const pools = b.ranges.filter((r) => r.kind === 'dhcp');
    for (let i = 0; i < pools.length; i++) {
      for (let j = i + 1; j < pools.length; j++) {
        const one = pools[i]!;
        const other = pools[j]!;
        const [x, y] = one.fromValue <= other.fromValue ? [one, other] : [other, one];
        const from = Math.max(x.fromValue, y.fromValue);
        const to = Math.min(x.toValue, y.toValue);
        if (from > to) continue;
        // A pool sits in every block that holds it; one pair, once.
        const key = `${b.vrfId}|${[x.id, y.id].sort().join('|')}`;
        if (pairs.has(key)) continue;
        pairs.add(key);
        out.push({
          kind: 'pools-overlap', vrfId: b.vrfId, cidr: b.cidr,
          from: toAddress(from), to: toAddress(to), ranges: [named(x), named(y)],
        });
      }
    }
    for (const a of b.addresses) {
      if (a.source !== 'typed' || !a.entryId) continue;
      const byHand = a.assignment === 'static'
        || (a.kind === 'reserved' && a.assignment !== 'dhcp' && a.assignment !== 'dhcp-reservation');
      if (!byHand || a.kind === 'excluded') continue;
      // A scope's exclusion is where its statics belong.
      const inside = (r: { fromValue: number; toValue: number }) => a.value >= r.fromValue && a.value <= r.toValue;
      if (b.ranges.some((r) => r.kind === 'excluded' && inside(r))) continue;
      const pool = pools.find(inside);
      if (!pool) continue;
      out.push({
        kind: 'held-in-pool', vrfId: b.vrfId, cidr: b.cidr, ranges: [named(pool)],
        address: a.address, label: a.label, entryId: a.entryId,
      });
    }
  }
  const at = (c: IpamPoolConflict) => toValue(c.address ?? c.from ?? '') ?? 0;
  return out.sort((a, b) => a.vrfId.localeCompare(b.vrfId) || at(a) - at(b));
}

/** Every routing table the project has, the default one always first. */
export function vrfsOf(state: IpamState | undefined): IpamVrf[] {
  const own = (state?.vrfs ?? []).filter((v) => v.id !== DEFAULT_VRF.id);
  return [DEFAULT_VRF, ...own];
}

/**
 * Two devices on one address in one routing table.
 *
 * Deliberately narrow. A typed record sitting on an address a device holds is
 * not a conflict — it is somebody documenting the device — and flagging it
 * would train people to ignore the column. Nor is one a run read as shared:
 * a gateway group's, an anycast gateway's. Two *devices* answering to the
 * same address is the fault that takes a network down, and that is what this
 * reports.
 */
export function conflictsIn(blocks: readonly IpamBlock[]): IpamConflict[] {
  const out: IpamConflict[] = [];
  for (const b of blocks) {
    const byValue = new Map<number, IpamAddress[]>();
    for (const a of b.addresses) {
      if (!a.nodeId) continue;
      byValue.set(a.value, [...(byValue.get(a.value) ?? []), a]);
    }
    for (const [value, held] of byValue) {
      const devices = [...new Set(held.map((a) => a.nodeId!))];
      if (devices.length < 2 || held.every((a) => a.virtual)) continue;
      out.push({
        vrfId: b.vrfId,
        cidr: b.cidr,
        address: toAddress(value),
        holders: held
          .filter((a, i) => held.findIndex((x) => x.nodeId === a.nodeId) === i)
          .map((a) => ({ nodeId: a.nodeId!, label: a.label })),
      });
    }
  }
  return out.sort((a, b) => toValue(a.address)! - toValue(b.address)!);
}

/**
 * The containers, as a tree, with each subnet under the most specific one that
 * holds it and the numbers rolled up.
 *
 * `allocated` is the address space already given to something — a child
 * container or a subnet — and `freeSpace` is what is left to allocate out of.
 * That is a different question from how many *addresses* are used, which is
 * `used`, and the two are shown side by side because a container can be full
 * of empty subnets.
 */
export function containerTree(state: IpamState | undefined, blocks: readonly IpamBlock[]): IpamContainerNode[] {
  const parsed = (state?.containers ?? [])
    .map((c) => ({ c, at: parseCidr(c.cidr) }))
    .filter((x): x is { c: IpamContainer; at: { network: number; prefix: number } } => x.at !== null);

  const nodes = new Map<string, IpamContainerNode>();
  for (const { c, at } of parsed) {
    nodes.set(c.id, {
      id: c.id,
      name: c.name,
      cidr: `${toAddress(at.network)}/${at.prefix}`,
      network: at.network,
      prefix: at.prefix,
      vrfId: c.vrfId ?? DEFAULT_VRF.id,
      note: c.note,
      parentId: c.parentId,
      children: [],
      subnets: [],
      capacity: 2 ** (32 - at.prefix),
      allocated: 0,
      overlapping: false,
      freeSpace: 0,
      usable: 0,
      used: 0,
    });
  }

  // A container's parent is the most specific other container that holds it,
  // in the same routing table — worked out rather than trusted, because a
  // `parentId` and a CIDR can disagree and the CIDR is the fact.
  const roots: IpamContainerNode[] = [];
  for (const n of nodes.values()) {
    let best: IpamContainerNode | undefined;
    for (const other of nodes.values()) {
      if (other.id === n.id || other.vrfId !== n.vrfId) continue;
      if (!contains(other, n.network) || other.prefix >= n.prefix) continue;
      if (!best || other.prefix > best.prefix) best = other;
    }
    n.parentId = best?.id;
    if (best) best.children.push(n);
    else roots.push(n);
  }

  for (const b of blocks) {
    let best: IpamContainerNode | undefined;
    for (const n of nodes.values()) {
      if (n.vrfId !== b.vrfId || !contains(n, b.network)) continue;
      if (!best || n.prefix > best.prefix) best = n;
    }
    if (best) best.subnets.push(b);
  }

  const roll = (n: IpamContainerNode): void => {
    n.children.sort((a, b) => a.network - b.network || a.prefix - b.prefix);
    n.subnets.sort((a, b) => a.network - b.network || a.prefix - b.prefix);
    for (const c of n.children) roll(c);
    // The space actually *covered*, not the sum of the parts. A
    // container holding both a /8 subnet and a /24 container that sits inside
    // it was counting the /24 twice and reporting more given out than the
    // container has addresses — a number that cannot be true, printed with a
    // straight face. Merging the spans first makes it the area, and says so
    // when the children overlap.
    const spans = [
      ...n.children.map((c) => [c.network, c.network + c.capacity] as const),
      ...n.subnets.map((b) => [b.network, b.network + 2 ** (32 - b.prefix)] as const),
    ].sort((a, b) => a[0] - b[0]);
    let covered = 0;
    let summed = 0;
    let at = -1;
    for (const [from, to] of spans) {
      summed += to - from;
      const start = Math.max(from, at);
      if (to > start) covered += to - start;
      at = Math.max(at, to);
    }
    n.allocated = covered;
    n.overlapping = summed > covered;
    n.freeSpace = Math.max(n.capacity - n.allocated, 0);
    n.usable =
      n.children.reduce((sum, c) => sum + c.usable, 0) + n.subnets.reduce((sum, b) => sum + b.usable, 0);
    n.used =
      n.children.reduce((sum, c) => sum + c.used, 0) + n.subnets.reduce((sum, b) => sum + b.used, 0);
  };
  roots.sort((a, b) => a.vrfId.localeCompare(b.vrfId) || a.network - b.network || a.prefix - b.prefix);
  for (const r of roots) roll(r);
  return roots;
}

/** The register's own addresses, reading the pre-LT-289 field where a project
 *  has not been through `migrate.ts` — an export opened straight from disk,
 *  for one. */
export function entriesOf(state: IpamState | undefined): IpamEntry[] {
  const entries = state?.entries ?? [];
  const reservations = state?.reservations ?? [];
  if (!reservations.length) return [...entries];
  // A reservation an entry already stands for, by id or by address, is
  // that entry; looked up rather than searched for, once per reservation.
  const ids = new Set(entries.map((e) => e.id));
  const addresses = new Set(entries.map((e) => e.address.trim()));
  const old = reservations.filter((r) => !ids.has(r.id) && !addresses.has(r.address.trim()));
  return [...entries, ...old.map((r): IpamEntry => ({ ...r, kind: 'reserved' }))];
}

/**
 * The lowest usable address in a block that nothing is on.
 *
 * Blocks shorter than a /16 are not walked: the answer for a /8 is always its
 * second address, and counting to sixteen million to say so would hold the
 * interface up for no one's benefit.
 */
export function nextFreeIn(
  block: { network: number; prefix: number },
  taken: ReadonlySet<number>,
  ranges: readonly { fromValue: number; toValue: number }[] = [],
): string | null {
  if (block.prefix < 16) return null;
  const size = 2 ** (32 - block.prefix);
  const first = block.prefix >= 31 ? block.network : block.network + 1;
  const last = block.prefix >= 31 ? block.network + size - 1 : block.network + size - 2;
  for (let v = first; v <= last; v += 1) {
    if (taken.has(v)) continue;
    // A pool is a server's to hand out and an excluded span is nobody's; the
    // next free address is neither.
    if (ranges.some((r) => v >= r.fromValue && v <= r.toValue)) continue;
    return toAddress(v);
  }
  return null;
}

/**
 * A point-to-point subnet: an IPv4 /30 or /31, an IPv6 /126 or /127. It holds
 * the two ends of one link and nothing else.
 */
export function isPointToPoint(cidr: string): boolean {
  const slash = cidr.lastIndexOf('/');
  if (slash < 0) return false;
  const prefix = Number(cidr.slice(slash + 1));
  if (!Number.isInteger(prefix)) return false;
  return cidr.includes(':') ? prefix === 126 || prefix === 127 : prefix === 30 || prefix === 31;
}

/**
 * A point-to-point subnet with both ends in use. That is how such a subnet is
 * meant to be used, so it is shown as in use rather than as running out.
 */
export function linkInUse(block: Pick<IpamBlock, 'cidr' | 'used' | 'usable'>): boolean {
  return block.usable > 0 && block.used >= block.usable && isPointToPoint(block.cidr);
}

/** A block's utilisation as a percentage, rounded, 0 when it has no room. */
export function utilisation(block: IpamBlock): number {
  return block.usable === 0 ? 0 : Math.round((block.used / block.usable) * 100);
}

/**
 * The register as rows, for the CSV the spreadsheet this replaces was.
 *
 * One row per known address rather than one per subnet: a subnet summary is
 * two sums away from this, and the rows are what gets pasted into a change
 * request.
 */
export function ipamRows(model: IpamModel, fields: readonly IpamCustomField[] = []): string[][] {
  // Where, whose, which device, the tags and the operator's own
  // fields, after the columns that were already there — so a spreadsheet
  // built against the old export still finds everything where it was, and
  // the import, which reads by heading, still round-trips.
  const own = fields.filter((f) => f.on.includes('address'));
  const rows: string[][] = [
    ['Subnet', 'Subnet name', 'VLAN', 'Address', 'Name', 'Held as', 'Used as', 'Hostname',
     'FQDN', 'Owner', 'Purpose', 'Interface', 'MAC', 'In range', 'Known from', 'Note',
     'Site', 'Tenant', 'Device', 'Tags', ...own.map((f) => f.name)],
  ];
  const row = (b: IpamBlock | null, a: IpamAddress) => [
    b?.cidr ?? '',
    b?.name ?? '',
    b?.vlan === undefined ? '' : String(b.vlan),
    writtenAddress(a),
    a.label,
    a.kind ?? '',
    a.assignment ?? '',
    a.hostname ?? '',
    a.fqdn ?? '',
    a.owner ?? '',
    a.purpose ?? '',
    a.interfaceLabel ?? a.deviceInterface ?? '',
    a.mac ?? '',
    a.inRange ? (a.inRange.name ?? a.inRange.kind) : '',
    a.source,
    a.note ?? '',
    a.site?.name ?? '',
    a.tenant?.name ?? '',
    a.deviceLabel ?? '',
    (a.tags ?? []).join(', '),
    ...own.map((f) => a.custom?.[f.id] ?? ''),
  ];
  for (const b of model.blocks) for (const a of b.addresses) rows.push(row(b, a));
  for (const a of model.loose) rows.push(row(null, a));
  return rows;
}
