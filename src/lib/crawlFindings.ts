/**
 * What is wrong with the network a crawl found: the things an
 * engineer would otherwise find by staring at the diagram.
 *
 * - **One-way links** — A reports B as a neighbour and B, also logged into,
 *   does not report A: a duplex or cabling fault, or CDP/LLDP off on one end.
 * - **Links not seen** — drawn on the diagram between two devices this crawl
 *   reached, but neither reported them. Unplugged, or never there.
 * - **Unidentified links** — a trunk port that is up with no neighbour on it:
 *   something is connected that did not say what it is. Not a port with one
 *   host alone on it, and on a switch whose every port is a trunk only a
 *   port with a crowd learned on it.
 * - **Loops** — bridging links in a ring, every port on it read as
 *   forwarding in one VLAN by its own device's spanning tree. A ring that
 *   *is* broken by a blocked port is a redundant path, not a loop, and is
 *   reported as a blocked link instead. What makes a ring is in rings.ts.
 * - **Spanning tree not read** — switches cabled in a ring, and one of them
 *   gave no spanning tree: whether anything blocks the ring is not known.
 * - **Port outside spanning tree** — a ring nothing blocks, one port of which
 *   carries VLANs and is not in its own switch's spanning tree.
 * - **Blocked links** — a link whose port spanning tree has blocked, in
 *   every VLAN or in some: which, and which it forwards all the same.
 * - **Orphans** — a device reached with no link to anything.
 * - **Duplicate MACs** — one MAC learned as the only device on two different
 *   switch ports: a cloned VM, a MAC someone typed, or a bridge loop.
 * - **Duplicate addresses** — one address claimed by two different
 *   MACs. A static address typed onto a second machine, a DHCP pool
 *   overlapping something reserved, or a device that came back with a new
 *   network card and the old ARP entry has not aged out. It is a classic
 *   cause of "it works intermittently", and it is invisible on a diagram.
 * - **Not on the known list** — something alone on an access port whose MAC,
 *   and whose maker's prefix, is on none of the project's list of known
 *   devices. Only where the project keeps such a list.
 *
 * Observation only. Nothing here is inferred from names or port numbers; each
 * finding says which devices and ports it is about.
 *
 * A device whose reading was cut short gives no finding that rests on
 * something missing from its tables: a link only the other end reports, a
 * drawn link not seen, a trunk with no neighbour, an orphan. Nor does one
 * whose neighbour tables were not read. What it did report is judged like
 * anything else.
 */
import { t } from '../i18n';
import type { CrawledDevice, CrawlResult } from './ipc';
import { placeOf } from './attached';
import { readInPart } from './incomplete';
import { compressVlans } from './inventory';
import { knownMatch, type KnownEntry } from './knownEndpoints';
import { isCableLink } from './managedLine';
import { cabledNeighbours, hearsNeighbours, isWayOut, namedBy } from './neighbourKinds';
import { bundleOf, cablingOf, linksOf, portKey as port, deviceKey as key, type Ring } from './rings';
import { macKey, shortInterface } from './topology';
import { kindOf } from './linkStyle';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

export type FindingKind =
  | 'one-way' | 'not-seen' | 'unidentified' | 'loop' | 'loop-unread' | 'loop-outside' | 'blocked' | 'orphan'
  | 'duplicate-mac' | 'duplicate-ip'
  /** On an access port and on none of the project's known-device list. */
  | 'unknown-endpoint'
  /** A rule the operator wrote, broken. See intentChecks.ts. */
  | 'intent'
  /** A host key trusted on first contact, written down so day-one
   *  trust is visible afterwards. Information, not a fault. */
  | 'host-key-new';

export interface Finding {
  kind: FindingKind;
  severity: 'warning' | 'info';
  message: string;
  devices: string[];
}

/** A cable drawn on the diagram, by the names of the devices it joins. */
export interface DrawnLink {
  a: string;
  b: string;
}

/**
 * The cables drawn between devices, for {@link crawlFindings} to compare
 * with what the devices report. A tunnel, a layer-3 hop, a way out and a
 * relation between a controller and what it manages are drawn as links too,
 * by a discovery or by hand, and no neighbour table is where one is seen.
 */
export function drawnCables(
  nodes: readonly Pick<TopoNode, 'id' | 'type' | 'data'>[],
  edges: readonly Pick<TopoEdge, 'source' | 'target' | 'data'>[],
): DrawnLink[] {
  const names = new Map<string, string>();
  for (const n of nodes) {
    if (n.type !== 'device') continue;
    const d = n.data as DeviceNodeData;
    names.set(n.id, d.hostname || d.label);
  }
  return edges
    .filter((e) => {
      const d = (e.data ?? {}) as Partial<LinkData>;
      return isCableLink(d) && ['cable', 'bundle'].includes(kindOf(d));
    })
    .map((e) => ({ a: names.get(e.source) ?? '', b: names.get(e.target) ?? '' }))
    .filter((l) => l.a && l.b);
}

export const FINDING_LABEL: Record<FindingKind, string> = {
  'one-way': 'One-way link',
  'not-seen': 'Link not seen',
  unidentified: 'Unidentified link',
  loop: 'Loop',
  get 'loop-unread'() {
    return t('findings.loopUnread');
  },
  get 'loop-outside'() {
    return t('findings.loopOutside');
  },
  blocked: 'Blocked by spanning tree',
  orphan: 'Orphan',
  'duplicate-mac': 'Duplicate MAC',
  'duplicate-ip': 'Duplicate address',
  get 'unknown-endpoint'() {
    return t('findings.unknownEndpoint');
  },
  intent: 'Intent',
  'host-key-new': 'First contact',
};

/** One finding per host key this crawl met for the first time. */
export function firstSeenKeyFindings(keys: readonly { host: string; port: number; fingerprint: string }[] | undefined): Finding[] {
  return (keys ?? []).map((k) => ({
    kind: 'host-key-new',
    severity: 'info',
    message: `${k.host}${k.port === 22 ? '' : `:${k.port}`} was trusted on first contact; its key is ${k.fingerprint}. If this device was not new to you, confirm the key with someone who can see it.`,
    devices: [k.host],
  }));
}

/** How many of a ring's cables a finding names. */
const CABLES_NAMED = 8;

export function crawlFindings(
  result: Pick<CrawlResult, 'devices' | 'firstSeenKeys'>,
  drawn: readonly DrawnLink[] = [],
  known: readonly KnownEntry[] = [],
): Finding[] {
  const findings: Finding[] = [];
  const reached = new Map<string, CrawledDevice>();
  for (const d of result.devices) if (d.reachedBy !== 'reported') reached.set(key(d.hostname), d);
  const all = new Map<string, CrawledDevice>();
  for (const d of result.devices) all.set(key(d.hostname), d);
  // A device as a finding writes it: its own name, and for one the run
  // only heard of, the name its neighbours give it. Never the key, which
  // is in lower case to compare by.
  const written = new Map<string, string>();
  for (const d of result.devices) written.set(key(d.hostname), d.hostname);
  for (const d of result.devices) {
    for (const n of d.neighbors) {
      const name = (n.shortName || n.deviceId).trim();
      if (name && !written.has(key(name))) written.set(key(name), name);
    }
  }
  const nameOf = (k: string) => written.get(k) ?? k;

  // Every cable, once each. The next hop of a default route is none: two
  // firewalls that share a provider are not thereby joined.
  const { cables, trees, loops, unread, outside } = cablingOf(result.devices);
  const reports = new Set<string>();
  for (const d of result.devices) {
    for (const n of cabledNeighbours(d)) reports.add(`${key(d.hostname)}>${key(n.shortName || n.deviceId)}`);
  }

  // One-way links. Only what a neighbour protocol heard: a cable read from
  // a description, or two ends of one subnet, is no device seeing another.
  for (const d of reached.values()) {
    const self = key(d.hostname);
    for (const n of cabledNeighbours(d)) {
      if (n.discoveredBy !== 'cdp' && n.discoveredBy !== 'lldp') continue;
      const other = key(n.shortName || n.deviceId);
      const peer = reached.get(other);
      if (!peer || peer.reachedBy === 'snmp' || d.reachedBy === 'snmp') continue;
      // A peer read in part may only not have been asked for its
      // neighbours, and a peer whose table of this protocol was not read
      // has nothing to see this device in.
      if (readInPart(peer) || !hearsNeighbours(peer, n.discoveredBy)) continue;
      if (!reports.has(`${other}>${self}`)) {
        findings.push({
          kind: 'one-way',
          severity: 'warning',
          message: `${d.hostname} sees ${peer.hostname} on ${shortInterface(n.localInterface ?? '?')}, but ${peer.hostname} does not see ${d.hostname}.`,
          devices: [d.hostname, peer.hostname],
        });
      }
    }
  }

  // Links on the diagram that neither end reported.
  const linked = new Set(cables.map((c) => [c.a.device, c.b.device].sort().join('|')));
  // A device placed on a port by its address is drawn there with a cable.
  for (const d of result.devices) {
    for (const a of d.attached ?? []) if (a.hostname) linked.add([key(d.hostname), key(a.hostname)].sort().join('|'));
  }
  for (const l of drawn) {
    const a = reached.get(key(l.a));
    const b = reached.get(key(l.b));
    if (!a || !b || a === b) continue;
    if (readInPart(a) || readInPart(b)) continue;
    // Neither can say it sees the other where one was not asked, or has no
    // table to be asked for.
    if (!hearsNeighbours(a) || !hearsNeighbours(b)) continue;
    if (!linked.has([key(l.a), key(l.b)].sort().join('|'))) {
      findings.push({
        kind: 'not-seen',
        severity: 'warning',
        message: `The diagram links ${a.hostname} and ${b.hostname}, but neither reported the other.`,
        devices: [a.hostname, b.hostname],
      });
    }
  }

  // Up trunks with nothing identified on them: something is plugged in
  // that did not say what it is, most likely a switch nobody logged in to.
  // Only a device heard on the port identifies it. A default route that
  // leaves by the port names an address somewhere beyond it, so the trunk
  // is still reported, and the finding says so.
  //
  // The device's own forwarding table is heard too. One address alone on
  // the port is a host plugged into it: that is what is there, and it is
  // listed with the device. Several are a crowd something is bridging, and
  // the finding says how many. And where the device calls every port a
  // trunk (a switch whose default port profile carries every VLAN does),
  // the mode says nothing of the far end: such a port is reported only
  // for a crowd.
  for (const d of reached.values()) {
    if (readInPart(d) || !hearsNeighbours(d)) continue;
    const withNeighbour = new Set(cabledNeighbours(d).map((n) => bundleOf(d, port(n.localInterface))));
    const leavesBy = new Map<string, string>();
    for (const n of d.neighbors) {
      if (!isWayOut(n) || !n.localInterface) continue;
      const by = bundleOf(d, port(n.localInterface));
      if (!leavesBy.has(by)) leavesBy.set(by, n.addresses[0]?.ip || n.shortName || n.deviceId);
    }
    const modes = new Map((d.portVlans ?? []).map((p) => [port(p.port), p.mode]));
    const everyPortATrunk = modes.size > 1 && [...modes.values()].every((m) => m === 'trunk');
    /** How many addresses the forwarding table has on each port. */
    const learned = new Map<string, number>();
    for (const a of d.attached ?? []) {
      if (placeOf(a, d) !== 'port') continue;
      const on = bundleOf(d, port(a.port));
      learned.set(on, Math.max(learned.get(on) ?? 0, a.portPopulation));
    }
    for (const p of d.ports ?? []) {
      const name = port(p.port);
      if (p.status !== 'connected' || modes.get(name) !== 'trunk') continue;
      if (withNeighbour.has(name) || withNeighbour.has(bundleOf(d, name))) continue;
      const addresses = learned.get(bundleOf(d, name)) ?? 0;
      if (addresses === 1 || (everyPortATrunk && addresses < 2)) continue;
      const nextHop = leavesBy.get(name) ?? leavesBy.get(bundleOf(d, name));
      findings.push({
        kind: 'unidentified',
        severity: 'info',
        message:
          `${d.hostname} ${p.port} is an up trunk with no neighbour reporting on it.` +
          (addresses > 1 ? ` ${t('crawl.finding.trunkCrowd', { count: addresses })}` : '') +
          (nextHop ? ` ${t('crawl.finding.trunkDefaultRoute', { address: nextHop })}` : ''),
        devices: [d.hostname],
      });
    }
  }

  // Blocked links, the loops nothing blocks, and the rings nobody can say
  // that of.
  const treeOf = (e: { device: string; port: string }) => (e.port !== '' ? trees.get(e.device)?.get(e.port) : undefined);
  /** The trees of a list as a sentence has them: VLANs, or trees by name. */
  const treesSaid = (names: string[]) =>
    names.every((n) => /^\d+$/.test(n))
      ? t('crawl.finding.vlans', { count: names.length, vlans: compressVlans(names.map(Number)).replaceAll(',', ', ') })
      : names.join(', ');
  const cableShown = (c: Ring['cables'][number]) => `${`${nameOf(c.a.device)} ${c.a.shown}`.trim()} – ${`${nameOf(c.b.device)} ${c.b.shown}`.trim()}`;
  for (const c of linksOf(cables)) {
    const ends = [treeOf(c.a), treeOf(c.b)].filter((e) => e?.blocked).map((e) => e!);
    if (ends.length === 0) continue;
    // One VLAN's tree can block the port that another's has for its way to
    // the root: the link carries what neither end blocks.
    const blocked = [...new Set(ends.flatMap((e) => e.blockedIn))];
    const forwards = [...new Set(ends.flatMap((e) => e.forwardsIn))].filter((v) => !blocked.includes(v));
    findings.push({
      kind: 'blocked',
      severity: 'info',
      message: forwards.length
        ? t('crawl.finding.blockedInPart', { link: cableShown(c), blocked: treesSaid(blocked), forwards: treesSaid(forwards) })
        : t('crawl.finding.blocked', { link: cableShown(c) }),
      devices: [nameOf(c.a.device), nameOf(c.b.device)],
    });
  }
  const cablesShown = (r: Ring) => {
    const shown = r.cables.slice(0, CABLES_NAMED).map(cableShown).join('; ');
    const more = r.cables.length - CABLES_NAMED;
    return more > 0 ? `${shown}; ${t('crawl.finding.loopCablesMore', { count: more })}` : shown;
  };
  for (const loop of loops) {
    const names = loop.devices.map(nameOf);
    findings.push({
      kind: 'loop',
      severity: 'warning',
      message: [
        t('crawl.finding.loop', { devices: names.join(', ') }),
        t('crawl.finding.loopCables', { cables: cablesShown(loop) }),
        ...(loop.off.length ? [t('crawl.finding.loopOff', { devices: loop.off.map(nameOf).join(', ') })] : []),
        ...(loop.vlans.length ? [t('crawl.finding.loopVlans', { count: loop.vlans.length, vlans: loop.vlans.join(', ') })] : []),
      ].join(' '),
      devices: names,
    });
  }
  for (const ring of unread) {
    const names = ring.devices.map(nameOf);
    findings.push({
      kind: 'loop-unread',
      severity: 'info',
      message: `${t('crawl.finding.loopUnread', { devices: names.join(', '), unread: ring.unread.map(nameOf).join(', ') })} ${t('crawl.finding.loopCables', { cables: cablesShown(ring) })}`,
      devices: names,
    });
  }
  for (const ring of outside) {
    const names = ring.devices.map(nameOf);
    const ports = ring.ports.map((p) => `${nameOf(p.device)} ${p.shown}`.trim());
    findings.push({
      kind: 'loop-outside',
      severity: 'info',
      message: `${t('crawl.finding.loopOutside', { count: ports.length, devices: names.join(', '), ports: ports.join(', ') })} ${t('crawl.finding.loopCables', { cables: cablesShown(ring) })}`,
      devices: names,
    });
  }

  // Orphans. A device that manages another, is managed by one, or names its
  // way out is joined to something the crawl found, cable or not.
  const touched = new Set(cables.flatMap((c) => [c.a.device, c.b.device]));
  for (const d of result.devices) {
    const names = namedBy(d).map((n) => key(n.shortName || n.deviceId)).filter(Boolean);
    if (names.length === 0) continue;
    touched.add(key(d.hostname));
    for (const name of names) touched.add(name);
  }
  for (const d of reached.values()) {
    if (touched.has(key(d.hostname)) || (d.attached ?? []).length > 0 || readInPart(d) || !hearsNeighbours(d)) continue;
    findings.push({
      kind: 'orphan',
      severity: 'info',
      message: `${d.hostname} was reached but has no link to anything the crawl found.`,
      devices: [d.hostname],
    });
  }

  // Duplicate MACs: the only device on two different ports.
  const seenOn = new Map<string, { device: string; port: string }[]>();
  for (const d of result.devices) {
    for (const a of d.attached ?? []) {
      const mac = macKey(a.mac);
      // Alone on a switch port. Alone on an interface a firewall or router
      // lists it on is the same host seen by what routes for it.
      if (!mac || a.portPopulation !== 1 || placeOf(a, d) !== 'port') continue;
      const where = seenOn.get(mac) ?? [];
      if (!where.some((w) => w.device === d.hostname && port(w.port) === port(a.port))) where.push({ device: d.hostname, port: a.port });
      seenOn.set(mac, where);
    }
  }
  for (const [mac, where] of seenOn) {
    if (where.length < 2) continue;
    findings.push({
      kind: 'duplicate-mac',
      severity: 'warning',
      message: `${mac.match(/../g)!.join(':')} is the only device on ${where.map((w) => `${w.device} ${shortInterface(w.port)}`).join(' and ')}.`,
      devices: [...new Set(where.map((w) => w.device))],
    });
  }

  // Two MACs claiming one address. Grouped by address and counted by
  // *distinct* MAC, because one device learned by three switches is one
  // device — that is the problem and it has already been solved.
  const claimedBy = new Map<string, Map<string, { device: string; port: string }>>();
  for (const d of result.devices) {
    for (const a of d.attached ?? []) {
      const mac = macKey(a.mac);
      const address = a.address?.trim();
      if (!mac || !address) continue;
      const macs = claimedBy.get(address) ?? new Map();
      // First sighting of this MAC is enough to name where it was seen.
      if (!macs.has(mac)) macs.set(mac, { device: d.hostname, port: a.port });
      claimedBy.set(address, macs);
    }
  }
  for (const [address, macs] of claimedBy) {
    if (macs.size < 2) continue;
    const where = [...macs.entries()].map(
      ([mac, w]) => `${mac.match(/../g)!.join(':')} on ${w.device} ${shortInterface(w.port)}`,
    );
    findings.push({
      kind: 'duplicate-ip',
      severity: 'warning',
      message: `${address} is claimed by ${macs.size} different MACs: ${where.join(', ')}.`,
      devices: [...new Set([...macs.values()].map((w) => w.device))],
    });
  }

  // Alone on an access port and on none of the known list. A port with
  // more than one thing behind it leads to another switch, where the thing
  // is placed by that switch's own table.
  if (known.length > 0) {
    const flagged = new Set<string>();
    for (const d of result.devices) {
      for (const a of d.attached ?? []) {
        const mac = macKey(a.mac);
        if (!mac || a.portPopulation !== 1 || placeOf(a, d) !== 'port' || knownMatch(mac, known)) continue;
        const at = `${mac}|${key(d.hostname)}|${port(a.port)}`;
        if (flagged.has(at)) continue;
        flagged.add(at);
        const what = [a.hostname, a.address].filter((x): x is string => !!x && x.trim() !== '');
        findings.push({
          kind: 'unknown-endpoint',
          severity: 'warning',
          message: t('findings.unknownEndpointMessage', {
            mac: mac.match(/../g)!.join(':'),
            what: what.length ? ` (${what.join(', ')})` : '',
            device: d.hostname,
            port: shortInterface(a.port),
          }),
          devices: [d.hostname],
        });
      }
    }
  }

  const order: FindingKind[] = ['loop', 'duplicate-ip', 'duplicate-mac', 'unknown-endpoint', 'one-way', 'not-seen', 'loop-outside', 'blocked', 'loop-unread', 'unidentified', 'orphan', 'host-key-new'];
  // First contact is information, listed after everything that is wrong.
  findings.push(...firstSeenKeyFindings(result.firstSeenKeys));
  return findings.sort((x, y) => order.indexOf(x.kind) - order.indexOf(y.kind));
}
