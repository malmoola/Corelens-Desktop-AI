/**
 * What the diagram already knows about a swept host, and how a sweep
 * may update a device it did not draw.
 *
 * A ping sweep learns an address, a MAC, a name from whoever answers, and
 * open ports. A crawl learns far more — the device's own hostname, its model
 * and serial, the switch port it hangs off — and writes all of it onto the
 * diagram. The two halves used to know nothing about each other, so a host
 * the crawler had named was still a dash in the sweep's table.
 *
 * The diagram is the source, not the crawl panel: crawl results live only in
 * that panel's memory and are gone after a restart, while what was drawn is
 * saved with the project. The match is the same multi-key identity the crawl
 * and the sweep already share (`findDrawnNode`: MAC, then address, then name).
 */
import type { DeviceNodeData } from '../types/domain';
import type { DeviceClassName, SweepSnmpIdentity, SweepSnmpResult } from './ipc';
import { t } from '../i18n';
import { virtualRouterOf } from './attached';
import { findDrawnNode } from './topology';

type DrawnNodes = Parameters<typeof findDrawnNode>[0];

const SWEEP = 'Ping sweep';

const text = (v: unknown) => (typeof v === 'string' && v.trim() ? v.trim() : undefined);

export interface SweptHost {
  ip: string;
  hostname: string | null;
  mac: string | null;
  vendor: string | null;
  ports: { port: number; service: string }[];
  /** From the host's certificate, where it carried one. */
  serial?: string | null;
  /** What the host said over SNMP, where it was asked and answered. */
  snmp?: Pick<SweepSnmpIdentity, 'name' | 'vendor' | 'model' | 'serial' | 'class'> | null;
}

/**
 * What a swept host is, from everything the sweep and the optional SNMP
 * step learned, the sweep's own first: a name the network gave (PTR,
 * LLMNR, NetBIOS, mDNS, certificate) before the one the host gives over
 * SNMP, the MAC's manufacturer before the one its `sysObjectID` names, the
 * certificate's serial before ENTITY-MIB's. The model and the class come
 * from SNMP alone; a class SNMP could not tell is left out.
 */
export function sweptFacts(host: SweptHost): {
  name?: string; vendor?: string; serial?: string; model?: string; klass?: DeviceClassName;
} {
  const s = host.snmp ?? null;
  const name = text(host.hostname) ?? text(s?.name);
  // A virtual router's MAC names no maker: its prefix is the protocol's.
  const vendor = (virtualRouterOf(host.mac) ? undefined : text(host.vendor)) ?? text(s?.vendor);
  const serial = text(host.serial) ?? text(s?.serial);
  const model = text(s?.model);
  const klass = s?.class && s.class !== 'unknown' ? s.class : undefined;
  return {
    ...(name ? { name } : {}),
    ...(vendor ? { vendor } : {}),
    ...(serial ? { serial } : {}),
    ...(model ? { model } : {}),
    ...(klass ? { klass } : {}),
  };
}

/**
 * What the sweep's table says of who made a host, and where that is from:
 * the maker its MAC's prefix is registered to, else the one its SNMP
 * `sysObjectID` names. A virtual router's MAC is said to be one, with its
 * protocol and group, as the crawl's results say it: the prefix belongs to
 * the protocol and to no maker. What the router answering there said of
 * itself over SNMP is added after it.
 */
export function sweptMaker(host: Pick<SweptHost, 'mac' | 'vendor' | 'snmp'>): { text: string; from: 'virtual' | 'mac' | 'snmp' } | null {
  const said = text(host.snmp?.vendor);
  const virtual = virtualRouterOf(host.mac);
  if (virtual) {
    const what = t('topology.attached.virtualRouter', virtual);
    return { text: said ? `${what} · ${said}` : what, from: 'virtual' };
  }
  const registered = text(host.vendor);
  if (registered) return { text: registered, from: 'mac' };
  return said ? { text: said, from: 'snmp' } : null;
}

/** The ticked rows' addresses, each once, in the table's order: the hosts
 *  the optional SNMP step asks. */
export function snmpTargets(hits: readonly (SweptHost & { picked: boolean })[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const h of hits) {
    if (!h.picked || seen.has(h.ip)) continue;
    seen.add(h.ip);
    out.push(h.ip);
  }
  return out;
}

/** What asking `asked` ticked hosts over SNMP came to, in one line: the
 *  counts, and that it was stopped where it was. */
export function snmpSummary(asked: number, r: SweepSnmpResult): string {
  const counts = { hosts: t('plural.host', { count: asked }), identified: r.identified.length, refused: r.refused, silent: r.silent };
  return t(r.stopped ? 'sweep.snmpStopped' : 'sweep.snmpSummary', counts);
}

/** The rows with what SNMP said about each attached. A row the answer does
 *  not name keeps what it had. */
export function withSnmp<T extends SweptHost>(hits: readonly T[], identified: readonly SweepSnmpIdentity[]): T[] {
  const byIp = new Map(identified.map((i) => [i.ip, i]));
  return hits.map((h) => {
    const i = byIp.get(h.ip);
    if (!i) return h;
    return { ...h, snmp: { name: i.name, vendor: i.vendor, model: i.model, serial: i.serial, class: i.class } };
  });
}

/** A drawn device's knowledge, as the sweep table shows it. */
export interface KnownDevice {
  nodeId: string;
  label: string;
  hostname?: string;
  model?: string;
  serial?: string;
  osVersion?: string;
  switchPort?: string;
  discoveredVia?: string;
}

/**
 * A first guess at a subnet's gateway: its first usable address, which is where
 * most networks put the router. Only a starting value for a field the
 * operator can change; empty for anything that is not an IPv4 CIDR.
 */
export function gatewayGuess(cidr: string): string {
  const m = /^\s*(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\/(\d{1,2})\s*$/.exec(cidr);
  if (!m) return '';
  const octets = m.slice(1, 5).map(Number);
  const prefix = Number(m[5]);
  if (octets.some((o) => o > 255) || prefix > 30) return '';
  const ip = octets.reduce((acc, o) => (acc * 256) + o, 0);
  const size = 2 ** (32 - prefix);
  const first = Math.floor(ip / size) * size + 1;
  return [24, 16, 8, 0].map((shift) => Math.floor(first / 2 ** shift) % 256).join('.');
}

const IPV4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/;

/**
 * The gateway this machine's default route goes through, offered as a
 * seed while the seed box is empty. Never once something is typed there:
 * an offer only, taken by pressing, and nothing a person wrote is replaced.
 */
export function gatewayOffer(nets: { gateway: string | null } | null, typed: string): string | null {
  if (typed.trim()) return null;
  const g = nets?.gateway?.trim() ?? '';
  const m = IPV4.exec(g);
  if (!m || m.slice(1).some((o) => Number(o) > 255)) return null;
  return g;
}

/** The most addresses one sweep takes, all its subnets together. Mirrors
 *  `sweep::MAX_SWEEP_HOSTS`, which `start_sweep` holds a run to. */
export const MAX_SWEEP_HOSTS = 65534;

/** This machine's subnets as a sweep's list, the default route's first,
 *  each once, and no more of them than one sweep takes together: a subnet
 *  that would carry the list past that (a container bridge's /16 beside
 *  the office /24) is left out, so the filled list can be swept as it is.
 *  The first is always kept; each subnet alone is within the limit. */
export function machineSubnets(nets: { interfaces: { subnet: string; hosts: number }[] } | null): string[] {
  const out: string[] = [];
  let total = 0;
  for (const i of nets?.interfaces ?? []) {
    const subnet = i.subnet.trim();
    if (!subnet || out.includes(subnet)) continue;
    const hosts = Number.isFinite(i.hosts) && i.hosts > 0 ? i.hosts : 0;
    if (out.length && total + hosts > MAX_SWEEP_HOSTS) continue;
    out.push(subnet);
    total += hosts;
  }
  return out;
}

/** The drawn device this host is, or null when nothing on the diagram is. */
export function knownOnDiagram(nodes: DrawnNodes, host: SweptHost): KnownDevice | null {
  const id = findDrawnNode(nodes, { mac: host.mac, address: host.ip, name: host.hostname });
  if (!id) return null;
  const node = nodes.find((n) => n.id === id);
  if (!node) return null;
  const d = (node.data ?? {}) as Partial<DeviceNodeData>;
  return {
    nodeId: id,
    label: text(d.label) ?? host.ip,
    hostname: text(d.hostname),
    model: text(d.model),
    serial: text(d.serial),
    osVersion: text(d.osVersion),
    switchPort: text(d.switchPort),
    discoveredVia: text(d.discoveredVia),
  };
}

/**
 * What a sweep writes onto a device that is already drawn.
 *
 * The sweep is the authority on what it proved itself: the ports that
 * answered. For the rest it only fills gaps. A MAC or manufacturer the device
 * lacks is added; a hostname is added only when there is none, because a name
 * the device gave over SSH outranks one a neighbour answered over mDNS; and
 * `discoveredVia` is only claimed for a device nothing else has claimed, so the
 * record of a crawl logging in is not rewritten as "Ping sweep".
 */
export function sweepPatch(existing: Partial<DeviceNodeData>, host: SweptHost): Partial<DeviceNodeData> {
  const patch: Partial<DeviceNodeData> = {};
  const facts = sweptFacts(host);
  if (host.mac && !text(existing.mac)) patch.mac = host.mac;
  if (facts.vendor && !text(existing.vendor)) patch.vendor = facts.vendor;
  if (facts.name && !text(existing.hostname)) patch.hostname = facts.name;
  // A serial from a certificate or ENTITY-MIB fills a gap; one a crawl read
  // off the device (or someone typed) is not replaced.
  if (facts.serial && !text(existing.serial)) patch.serial = facts.serial;
  if (facts.model && !text(existing.model)) patch.model = facts.model;
  if (host.ports.length) patch.openPorts = host.ports.map((p) => `${p.port}/${p.service}`).join(', ');
  if (!text(existing.discoveredVia)) patch.discoveredVia = SWEEP;
  return patch;
}

/**
 * What the diagram knows of each row, worked out once per row.
 *
 * Asked again for every row each time one arrived, a sweep that found a few
 * thousand hosts searched the diagram millions of times over its run. The
 * answers are kept until the diagram changes (`source`, the document) and
 * looked up again for a row whose MAC or name changed.
 */
export class KnownIndex {
  private source: unknown = undefined;
  private nodes: DrawnNodes = [];
  private byIp = new Map<string, { key: string; known: KnownDevice | null }>();

  lookup(source: unknown, nodesOf: () => DrawnNodes, hosts: readonly SweptHost[]): Map<string, KnownDevice | null> {
    if (source !== this.source) {
      this.source = source;
      this.nodes = nodesOf();
      this.byIp.clear();
    }
    const out = new Map<string, KnownDevice | null>();
    for (const h of hosts) {
      const key = `${h.mac ?? ''}|${h.hostname ?? ''}`;
      let held = this.byIp.get(h.ip);
      if (!held || held.key !== key) {
        held = { key, known: knownOnDiagram(this.nodes, h) };
        this.byIp.set(h.ip, held);
      }
      out.set(h.ip, held.known);
    }
    return out;
  }
}

/** The ports a crawl logs in on: SSH and Telnet. */
export const LOGIN_PORTS: readonly number[] = [22, 23];

/**
 * The ticked rows Discover devices could reach, as seeds: those with SSH or
 * Telnet open, and those that identified themselves over SNMP, each address
 * once, in the table's order.
 *
 * The sweep tries TCP ports only, so a device that answers SNMP and nothing
 * else is among them only once the SNMP step has heard from it; Discover
 * devices then reaches it with its own SNMP logins.
 */
export function seedsFromHits(hits: readonly (SweptHost & { picked: boolean })[]): string[] {
  const seeds: string[] = [];
  const seen = new Set<string>();
  for (const h of hits) {
    if (!h.picked || seen.has(h.ip)) continue;
    if (!h.ports.some((p) => LOGIN_PORTS.includes(p.port)) && !h.snmp) continue;
    seen.add(h.ip);
    seeds.push(h.ip);
  }
  return seeds;
}
