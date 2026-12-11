/**
 * A large, invented register for measuring and pinning `buildIpam`.
 *
 * Every address is in 198.18.0.0/15, the range set aside for benchmarking
 * (RFC 2544), or in the documentation ranges; every name is made up. The
 * same seed always gives the same register, so a timing taken before a
 * change and one taken after it measure the same work, and a digest of the
 * model built from it can be pinned in a test.
 *
 * The shapes are the ones a crawled campus gives the register: declared
 * subnets nested inside each other (a /24 with /26s and /30s in it), the
 * same prefixes again in other routing tables, devices whose connected
 * routes declare subnets of their own, typed records linked to devices and
 * to ones since deleted, pools and excluded spans, records still in the
 * old reservation shape, sites, tenants and containers.
 */
import type { TopoNode } from '../state/store';
import type { IpamState, IpamEntry, IpamRange, IpamSubnet, IpamContainer, IpamReservation } from './ipam';
import { toAddress, toValue } from './ipam';

export interface ScaleSize {
  /** Declared subnets, across every routing table. */
  subnets: number;
  /** Addresses: on devices and typed, together. */
  addresses: number;
}

/** A small, fixed pseudo-random sequence (mulberry32). */
function random(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const BASE = toValue('198.18.0.0')!;
/** 198.18.0.0/15: 512 /24s. */
const SPAN = 2 ** 17;
const VRFS = ['global', 'vrf-lab', 'vrf-dmz', 'vrf-oob'];
const KINDS: IpamEntry['kind'][] = ['in-use', 'reserved', 'excluded'];
const ASSIGNMENTS: NonNullable<IpamEntry['assignment']>[] = ['static', 'dhcp', 'dhcp-reservation', 'virtual-ip', 'loopback'];

export function scaleRegister(size: ScaleSize, seed = 1): { nodes: TopoNode[]; ipam: IpamState } {
  const rnd = random(seed);
  const pick = <T,>(xs: readonly T[]): T => xs[Math.floor(rnd() * xs.length)]!;
  const int = (n: number) => Math.floor(rnd() * n);
  const at = (offset: number) => toAddress(BASE + (offset % SPAN));
  const cidr = (offset: number, prefix: number) => {
    const size = 2 ** (32 - prefix);
    return `${toAddress(BASE + Math.floor((offset % SPAN) / size) * size)}/${prefix}`;
  };

  const sites = Array.from({ length: 12 }, (_, i) => ({ id: `site-${i}`, name: `Site ${String(i).padStart(2, '0')}` }));
  const tenants = Array.from({ length: 6 }, (_, i) => ({ id: `tenant-${i}`, name: `Tenant ${i}` }));

  // Containers: the /15 itself, /18s inside it, /20s inside those; two in
  // another table. Some carry a parent that disagrees with their prefix.
  const containers: IpamContainer[] = [{ id: 'c-root', name: 'Bench', cidr: '198.18.0.0/15' }];
  for (let i = 0; i < 8; i++) containers.push({ id: `c18-${i}`, name: `Block ${i}`, cidr: cidr(i * 2 ** 14, 18), parentId: 'c-root' });
  for (let i = 0; i < 24; i++) {
    containers.push({ id: `c20-${i}`, name: `Area ${i}`, cidr: cidr(i * 2 ** 12 + int(2 ** 12), 20), parentId: i % 5 === 0 ? 'c-root' : `c18-${i % 8}` });
  }
  containers.push({ id: 'c-lab', name: 'Lab', cidr: '198.18.0.0/16', vrfId: 'vrf-lab' });
  containers.push({ id: 'c-dmz', name: 'DMZ', cidr: '198.19.0.0/16', vrfId: 'vrf-dmz' });

  // Declared subnets: whole /24s, /26s inside them, /30s inside those, and
  // the same prefixes again in the other tables. Some are declared twice.
  const subnets: IpamSubnet[] = [];
  for (let i = 0; subnets.length < size.subnets; i++) {
    const roll = rnd();
    const prefix = roll < 0.25 ? 24 : roll < 0.7 ? 26 : roll < 0.9 ? 30 : roll < 0.97 ? 22 : 31;
    const vrfId = rnd() < 0.7 ? undefined : pick(VRFS.slice(1));
    subnets.push({
      id: `s-${i}`,
      cidr: cidr(int(SPAN), prefix),
      ...(rnd() < 0.6 ? { name: `NET-${i}` } : {}),
      ...(rnd() < 0.4 ? { vlan: 2 + int(4000) } : {}),
      ...(vrfId ? { vrfId } : {}),
      ...(rnd() < 0.3 ? { siteId: pick(sites).id } : {}),
      ...(rnd() < 0.2 ? { tenantId: pick(tenants).id } : {}),
      ...(rnd() < 0.1 ? { containerId: pick(containers).id } : {}),
      ...(rnd() < 0.05 ? { custom: { owner: `team-${int(9)}` } } : {}),
    });
    // A prefix that does not parse, now and then: skipped, as it should be.
    if (i % 997 === 3) subnets.push({ id: `s-bad-${i}`, cidr: '198.18.0.0/40' });
  }

  // Devices: a third of the addresses, one to three each, some with
  // connected routes and some with an address that is not IPv4.
  const nodes: TopoNode[] = [];
  let placed = 0;
  const deviceTarget = Math.floor(size.addresses / 3);
  for (let i = 0; placed < deviceTarget; i++) {
    const count = 1 + int(3);
    const addresses = Array.from({ length: count }, (_, k) => {
      // A few devices share an address with another: the conflict list.
      const offset = rnd() < 0.01 ? (i - 1) * 7 : int(SPAN);
      return { id: `n${i}-a${k}`, label: k === 0 ? 'Management' : `Vlan${k}`, address: at(offset), isPrimary: k === 0 };
    });
    if (i % 211 === 5) addresses.push({ id: `n${i}-v6`, label: 'v6', address: '2001:db8::1', isPrimary: false });
    placed += count;
    const routes = rnd() < 0.15
      ? Array.from({ length: 1 + int(3) }, () => ({
        family: 4 as const, protocol: 'connected', prefix: cidr(int(SPAN), pick([24, 26, 29, 30])), interface: `Vlan${int(4000)}`,
      }))
      : undefined;
    nodes.push({
      id: `n${i}`,
      type: 'device',
      position: { x: 0, y: 0 },
      data: {
        label: `BENCH-${String(i).padStart(5, '0')}`,
        addresses,
        tags: [],
        ...(rnd() < 0.5 ? { discoveredVia: 'SSH login' } : {}),
        ...(rnd() < 0.3 ? { mac: `02:00:00:${[i >> 16, i >> 8, i].map((x) => (x & 255).toString(16).padStart(2, '0')).join(':')}` } : {}),
        ...(rnd() < 0.2 ? { site: pick(sites).name } : {}),
        ...(routes ? { inventory: { routes } } : {}),
      },
    } as unknown as TopoNode);
  }

  // Typed records: the rest, some in other tables, some linked to a device
  // and some to one that is gone.
  const entries: IpamEntry[] = [];
  for (let i = 0; placed + entries.length < size.addresses; i++) {
    const vrfId = rnd() < 0.8 ? undefined : pick(VRFS);
    const linked = rnd() < 0.1 ? (rnd() < 0.9 ? `n${int(nodes.length)}` : `gone-${i}`) : undefined;
    entries.push({
      id: `e-${i}`,
      address: at(int(SPAN)),
      label: rnd() < 0.1 ? '' : `host-${i}`,
      kind: pick(KINDS),
      ...(rnd() < 0.5 ? { assignment: pick(ASSIGNMENTS) } : {}),
      ...(vrfId ? { vrfId } : {}),
      ...(rnd() < 0.2 ? { hostname: `h${i}.example.test` } : {}),
      ...(rnd() < 0.1 ? { tags: ['bench', `t${int(5)}`] } : {}),
      ...(rnd() < 0.2 ? { siteId: pick(sites).id } : {}),
      ...(rnd() < 0.1 ? { tenantId: pick(tenants).id } : {}),
      ...(linked ? { deviceId: linked, deviceInterface: `Gi1/0/${int(48)}` } : {}),
      ...(rnd() < 0.05 ? { custom: { owner: `team-${int(9)}` } } : {}),
    });
  }

  // The old shape: a reservation with an entry's id or address is
  // superseded; the rest are read as reserved entries.
  const reservations: IpamReservation[] = [];
  for (let i = 0; i < Math.floor(size.addresses / 50); i++) {
    const shadow = i % 3 === 0 && entries.length ? entries[int(entries.length)]! : null;
    reservations.push(shadow && i % 2 === 0
      ? { id: shadow.id, address: at(int(SPAN)), label: 'old' }
      : shadow
        ? { id: `r-${i}`, address: ` ${shadow.address} `, label: 'old' }
        : { id: `r-${i}`, address: at(int(SPAN)), label: `old-${i}` });
  }

  // Pools and excluded spans inside the declared subnets, a few overlapping.
  const ranges: IpamRange[] = [];
  for (let i = 0; i < Math.floor(size.subnets / 6); i++) {
    const s = subnets[int(subnets.length)]!;
    const [net, prefix] = s.cidr.split('/');
    const start = toValue(net!);
    if (start === null || Number(prefix) > 30) continue;
    const room = 2 ** (32 - Number(prefix));
    const from = start + 1 + int(Math.max(room - 4, 1));
    const to = Math.min(from + int(room / 2), start + room - 2);
    ranges.push({
      id: `g-${i}`, from: toAddress(from), to: toAddress(to), kind: rnd() < 0.7 ? 'dhcp' : 'excluded',
      ...(rnd() < 0.5 ? { name: `POOL-${i}` } : {}),
      ...(s.vrfId ? { vrfId: s.vrfId } : {}),
    });
  }

  return {
    nodes,
    ipam: {
      subnets, entries, ranges, containers, reservations, sites, tenants,
      vrfs: VRFS.slice(1).map((id) => ({ id, name: id.replace('vrf-', '').toUpperCase() })),
    },
  };
}
