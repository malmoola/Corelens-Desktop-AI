/**
 * Nine invented topologies the automatic layouts are held to: the tests of
 * each layout's rules read them, and so does the script that pictures a
 * layout before and after.
 *
 * Every name is made up (CORE-1, DIST-A1, ACC-017) and every address is a
 * documentation address (RFC 5737, RFC 3849). None of this describes a
 * network that exists.
 *
 * Each builder returns the page as it would be loaded and the facts a
 * layout is held to, known from how the topology was made:
 *
 *   level    id -> how far from the way out (0 is the top)
 *   pairs    devices that are a redundant pair
 *   locked   ids that are locked
 *   section  a drawn section and the devices that stand in it
 */
import type { DeviceType } from '../types/domain';

export interface FixtureNode {
  id: string;
  type: 'device';
  position: { x: number; y: number };
  width: number;
  height: number;
  data: {
    label: string;
    deviceType: DeviceType;
    tags: string[];
    locked: boolean;
    maintenance: boolean;
    showDetails: boolean;
    addresses: { id: string; label: string; address: string; isPrimary: boolean }[];
    site?: string;
    [key: string]: unknown;
  };
}

export interface FixtureEdge {
  id: string;
  source: string;
  target: string;
  type: 'live';
  data: {
    sourcePortLabel: string;
    targetPortLabel: string;
    label: string;
    pathType: 'bezier';
    direction: 'none';
    width: number;
    color: string;
    enabled: boolean;
    maintenance: boolean;
    healthRule: { type: 'manual'; manualStatus: 'unknown' };
  };
}

export interface FixtureFacts {
  level: Record<string, number>;
  pairs: [string, string][];
  locked: string[];
  section: { id: string; holds: string[] } | null;
}

export interface LayoutFixture {
  key: string;
  title: string;
  nodes: FixtureNode[];
  edges: FixtureEdge[];
  facts: FixtureFacts;
}

const SIZE = 76;

function docAddress(i: number): string {
  const v4 = ['192.0.2', '198.51.100', '203.0.113'];
  if (i < 254 * v4.length) return `${v4[Math.floor(i / 254)]}.${(i % 254) + 1}`;
  return `2001:db8::${(i + 1).toString(16)}`;
}

interface Builder {
  nodes: FixtureNode[];
  edges: FixtureEdge[];
  level: Record<string, number>;
  pairs: [string, string][];
  dev: (label: string, deviceType: DeviceType, level: number, over?: Record<string, unknown>) => string;
  link: (a: string, b: string) => void;
  pair: (a: string, b: string) => void;
}

/** A topology being put together. */
function builder({ ports = false } = {}): Builder {
  const nodes: FixtureNode[] = [];
  const edges: FixtureEdge[] = [];
  const level: Record<string, number> = {};
  const pairs: [string, string][] = [];
  const nextPort = new Map<string, number>();
  const port = (id: string, stem: string) => {
    const k = (nextPort.get(id) ?? 0) + 1;
    nextPort.set(id, k);
    return `${stem}${Math.floor((k - 1) / 48) + 1}/0/${((k - 1) % 48) + 1}`;
  };
  const dev: Builder['dev'] = (label, deviceType, lvl, over = {}) => {
    const id = label.toLowerCase();
    const k = nodes.length;
    nodes.push({
      id, type: 'device', position: { x: 0, y: 0 }, width: SIZE, height: SIZE,
      data: {
        label, deviceType, tags: [], locked: false, maintenance: false, showDetails: true,
        addresses: deviceType === 'internet' ? [] : [{ id: `a-${id}`, label: 'Management', address: docAddress(k), isPrimary: true }],
        ...over,
      },
    });
    level[id] = lvl;
    return id;
  };
  const link: Builder['link'] = (a, b) => {
    const k = edges.length;
    // The end nearer the way out is the source, as a crawl writes a link.
    edges.push({
      id: `l${k}`, source: a, target: b, type: 'live',
      data: {
        sourcePortLabel: ports ? port(a, 'Te') : '', targetPortLabel: ports ? port(b, 'Gi') : '', label: '',
        pathType: 'bezier', direction: 'none', width: 2, color: '#2fbf6b', enabled: true, maintenance: false,
        healthRule: { type: 'manual', manualStatus: 'unknown' },
      },
    });
  };
  const pair: Builder['pair'] = (a, b) => { pairs.push([a, b]); };
  return { nodes, edges, level, pairs, dev, link, pair };
}

/** On a grid in the order the devices were made: nothing has arranged them. */
function scatter(nodes: FixtureNode[]): void {
  const cols = Math.max(4, Math.ceil(Math.sqrt(nodes.length * 1.6)));
  nodes.forEach((n, i) => { n.position = { x: (i % cols) * 180, y: Math.floor(i / cols) * 160 }; });
}

function pack(key: string, title: string, b: Builder, extra: Partial<FixtureFacts> = {}): LayoutFixture {
  return { key, title, nodes: b.nodes, edges: b.edges, facts: { level: b.level, pairs: b.pairs, locked: [], section: null, ...extra } };
}

/** 1. A small office: one firewall, one core switch, four access switches,
 *  six access points. */
export function smallOffice(): LayoutFixture {
  const b = builder();
  const fw = b.dev('FW-1', 'firewall', 0);
  const core = b.dev('CORE-1', 'core-switch', 1);
  b.link(fw, core);
  const acc = [1, 2, 3, 4].map((i) => b.dev(`ACC-${i}`, 'access-switch', 2));
  for (const a of acc) b.link(core, a);
  [0, 0, 1, 2, 2, 3].forEach((on, i) => b.link(acc[on]!, b.dev(`AP-${i + 1}`, 'access-point', 3)));
  scatter(b.nodes);
  return pack('1-office', 'Small office', b);
}

interface CampusOptions {
  pre?: string;
  site?: string;
  distPairs?: number;
  accessPerPair?: number;
  aps?: number;
  servers?: number;
  apsPerAccess?: number;
  internet?: boolean;
}

/** One campus: the internet, a firewall pair, a core pair, distribution
 *  pairs, access switches dual-homed to their pair, access points, servers
 *  on the core pair. `pre` goes before every name, `site` onto every device. */
function campusInto(b: Builder, { pre = '', site, distPairs = 4, accessPerPair = 12, aps = 8, servers = 4, apsPerAccess = 0, internet = true }: CampusOptions = {}) {
  const over = site ? { site } : {};
  const n = (s: string) => `${pre}${s}`;
  const fw1 = b.dev(n('FW-1'), 'firewall', 1, over);
  const fw2 = b.dev(n('FW-2'), 'firewall', 1, over);
  b.pair(fw1, fw2);
  if (internet) {
    const net = b.dev(n('INTERNET'), 'internet', 0, over);
    b.link(net, fw1);
    b.link(net, fw2);
  }
  b.link(fw1, fw2);
  const c1 = b.dev(n('CORE-1'), 'core-switch', 2, over);
  const c2 = b.dev(n('CORE-2'), 'core-switch', 2, over);
  b.pair(c1, c2);
  b.link(c1, c2);
  for (const fw of [fw1, fw2]) for (const c of [c1, c2]) b.link(fw, c);
  let accNo = 0;
  let apNo = 0;
  const access: string[] = [];
  for (let p = 0; p < distPairs; p++) {
    const letter = String.fromCharCode(65 + (p % 26)) + (p >= 26 ? String(Math.floor(p / 26)) : '');
    const d1 = b.dev(n(`DIST-${letter}1`), 'distribution-switch', 3, over);
    const d2 = b.dev(n(`DIST-${letter}2`), 'distribution-switch', 3, over);
    b.pair(d1, d2);
    b.link(d1, d2);
    for (const d of [d1, d2]) for (const c of [c1, c2]) b.link(c, d);
    for (let a = 0; a < accessPerPair; a++) {
      const acc = b.dev(n(`ACC-${String(++accNo).padStart(3, '0')}`), 'access-switch', 4, over);
      access.push(acc);
      b.link(d1, acc);
      b.link(d2, acc);
      for (let k = 0; k < apsPerAccess; k++) b.link(acc, b.dev(n(`AP-${String(++apNo).padStart(3, '0')}`), 'access-point', 5, over));
    }
  }
  // A few access points, spread over the access switches.
  for (let i = 0; i < aps; i++) {
    const on = access[Math.floor((i * access.length) / aps)]!;
    b.link(on, b.dev(n(`AP-${String(++apNo).padStart(3, '0')}`), 'access-point', 5, over));
  }
  for (let i = 0; i < servers; i++) {
    const s = b.dev(n(`SRV-${i + 1}`), 'server', 3, over);
    b.link(c1, s);
    b.link(c2, s);
  }
  return { c1, c2, fw1, fw2 };
}

/** 2. A three-tier campus. */
export function campus(): LayoutFixture {
  const b = builder({ ports: true });
  campusInto(b);
  scatter(b.nodes);
  return pack('2-campus', 'Three-tier campus', b);
}

/** 3. A hub-and-spoke WAN: two hub routers, thirty branch routers each with
 *  one switch. */
export function hubSpoke(): LayoutFixture {
  const b = builder();
  const h1 = b.dev('HUB-1', 'router', 0);
  const h2 = b.dev('HUB-2', 'router', 0);
  b.pair(h1, h2);
  b.link(h1, h2);
  for (let i = 1; i <= 30; i++) {
    const no = String(i).padStart(2, '0');
    const br = b.dev(`BR-${no}`, 'router', 1);
    b.link(h1, br);
    b.link(h2, br);
    b.link(br, b.dev(`BR-${no}-SW`, 'access-switch', 2));
  }
  scatter(b.nodes);
  return pack('3-wan', 'Hub-and-spoke WAN', b);
}

/** 4. A spine-and-leaf fabric: 4 spines, 16 leaves fully meshed to the
 *  spines, 2 border leaves, 40 servers dual-homed to a pair of leaves. */
export function fabric(): LayoutFixture {
  const b = builder({ ports: true });
  const spines = [1, 2, 3, 4].map((i) => b.dev(`SPINE-${i}`, 'core-switch', 0));
  const leaves: string[] = [];
  for (let i = 1; i <= 16; i++) leaves.push(b.dev(`LEAF-${String(i).padStart(2, '0')}`, 'distribution-switch', 1));
  const borders = [1, 2].map((i) => b.dev(`BORDER-${i}`, 'distribution-switch', 1));
  b.pair(borders[0]!, borders[1]!);
  for (const l of [...leaves, ...borders]) for (const s of spines) b.link(s, l);
  for (let p = 0; p < 8; p++) {
    b.pair(leaves[2 * p]!, leaves[2 * p + 1]!);
    for (let k = 0; k < 5; k++) {
      const s = b.dev(`SRV-${String(p * 5 + k + 1).padStart(2, '0')}`, 'server', 2);
      b.link(leaves[2 * p]!, s);
      b.link(leaves[2 * p + 1]!, s);
    }
  }
  scatter(b.nodes);
  return pack('4-fabric', 'Spine-and-leaf fabric', b);
}

/** 5. A discovered site: 150 devices in a star, names of 30 to 45
 *  characters, a port name at both ends of every link. */
export function discoveredSite(): LayoutFixture {
  const cols = 15;
  const dx = 210;
  const dy = 200;
  const rows = 10;
  const wanted = 190;
  const slot = (c: number, r: number) => ({ x: c * dx, y: r * dy });
  const taken = new Set<string>();
  const take = (c: number, r: number) => { taken.add(`${c},${r}`); return slot(c, r); };
  const nodes: FixtureNode[] = [];
  const dev = (id: string, label: string, deviceType: DeviceType, position: { x: number; y: number }) => {
    const k = nodes.length;
    nodes.push({
      id, type: 'device', position, width: SIZE, height: SIZE,
      data: {
        label, deviceType, tags: [], locked: false, maintenance: false, showDetails: true,
        addresses: [{ id: `a-${id}`, label: 'Management', address: docAddress(k), isPrimary: true }],
        vendor: 'Fabrikam', model: `FX-${1000 + (k % 9) * 100}`, role: deviceType,
      },
    });
  };
  dev('s-core-a', 'XQ-HQ-DATAHALL-ROW04-CORE-SWITCH-A-PRIMARY', 'core-switch', take(6, 4));
  dev('s-core-b', 'XQ-HQ-DATAHALL-ROW04-CORE-SWITCH-B-SECONDARY', 'core-switch', take(8, 4));
  dev('s-fw-a', 'XQ-HQ-DATAHALL-ROW02-PERIMETER-FIREWALL-A', 'firewall', take(6, 5));
  dev('s-fw-b', 'XQ-HQ-DATAHALL-ROW02-PERIMETER-FIREWALL-B', 'firewall', take(8, 5));
  dev('s-rtr-a', 'XQ-HQ-DATAHALL-ROW01-WAN-EDGE-ROUTER-A', 'router', take(7, 5));
  dev('s-rtr-b', 'XQ-HQ-DATAHALL-ROW01-WAN-EDGE-ROUTER-B', 'router', take(7, 4));
  const dists: [number, number][] = [[2, 2], [12, 2], [2, 7], [12, 7]];
  dists.forEach(([c, r], i) => dev(`s-dist-${i}`, `XQ-HQ-BLDG0${i + 2}-MDF-DISTRIBUTION-STACK-0${i + 1}`, 'distribution-switch', take(c, r)));
  const free: [number, number][] = [];
  for (let r = 0; r < rows; r++) for (let c = 0; c < cols; c++) if (!taken.has(`${c},${r}`)) free.push([c, r]);
  const kinds: DeviceType[] = ['access-switch', 'access-switch', 'access-switch', 'l2-switch', 'access-point', 'wireless-controller'];
  const tails = ['ACCESS-STACK', 'ACCESS-SW', 'IDF-ACCESS-SWITCH', 'EDGE-L2-SWITCH', 'WIFI-AP', 'WLC'];
  for (let i = 0; i < 140; i++) {
    const [c, r] = free[i]!;
    const bldg = String((i % 12) + 1).padStart(2, '0');
    const label = `XQ-HQ-BLDG${bldg}-FLOOR${String((i % 5) + 1).padStart(2, '0')}-IDF${(i % 3) + 1}-${tails[i % 6]}-${String(i + 1).padStart(3, '0')}`;
    dev(`s-acc-${String(i).padStart(3, '0')}`, label, kinds[i % 6]!, slot(c, r));
  }

  const at = new Map(nodes.map((n) => [n.id, n.position]));
  const edges: FixtureEdge[] = [];
  const nextPort = new Map<string, number>();
  const port = (id: string, stem: string) => {
    const k = (nextPort.get(id) ?? 0) + 1;
    nextPort.set(id, k);
    return `${stem}${Math.floor((k - 1) / 48) + 1}/0/${((k - 1) % 48) + 1}`;
  };
  const link = (a: string, b: string, bundle: number | null = null) => {
    const k = edges.length;
    edges.push({
      id: `sl${k}`, source: a, target: b, type: 'live',
      data: {
        sourcePortLabel: bundle ? `Po${bundle}` : port(a, 'Te'), targetPortLabel: bundle ? `Po${bundle}` : port(b, 'Gi'),
        label: bundle ? `Po${bundle} 2x10G` : '', pathType: 'bezier', direction: 'none', width: 2, color: '#2fbf6b',
        enabled: true, maintenance: false, healthRule: { type: 'manual', manualStatus: 'unknown' },
      },
    });
  };
  link('s-core-a', 's-core-b', 1);
  link('s-core-a', 's-core-b', 2);
  for (const fw of ['s-fw-a', 's-fw-b']) for (const core of ['s-core-a', 's-core-b']) link(core, fw);
  for (const rtr of ['s-rtr-a', 's-rtr-b']) for (const fw of ['s-fw-a', 's-fw-b']) link(fw, rtr);
  for (let i = 0; i < 4; i++) for (const core of ['s-core-a', 's-core-b']) link(core, `s-dist-${i}`, 10 + i);
  // Twelve by each distribution stack: the twelve nearest it. The rest hang
  // off the middle, turn about; thirty-two have a second way in.
  const acc = nodes.filter((n) => n.id.startsWith('s-acc-')).map((n) => n.id);
  const under = new Map<string, string>();
  for (let d = 0; d < 4; d++) {
    const p = at.get(`s-dist-${d}`)!;
    const far = (id: string) => Math.hypot(at.get(id)!.x - p.x, at.get(id)!.y - p.y);
    const near = acc.filter((a) => !under.has(a)).sort((x, y) => far(x) - far(y)).slice(0, 12);
    for (const a of near) under.set(a, `s-dist-${d}`);
  }
  let turn = 0;
  for (const a of acc) link(under.get(a) ?? (turn++ % 2 === 0 ? 's-core-a' : 's-core-b'), a);
  let second = 0;
  for (let i = 0; i < acc.length && second < 32; i += 3) {
    if (under.has(acc[i]!)) continue;
    link(i % 2 === 0 ? 's-core-b' : 's-core-a', acc[i]!);
    second++;
  }
  for (let i = 1; edges.length < wanted; i += 5) link('s-core-a', acc[i % acc.length]!);

  const level: Record<string, number> = {};
  for (const n of nodes) {
    level[n.id] = n.id.startsWith('s-rtr') ? 0 : n.id.startsWith('s-fw') ? 1 : n.id.startsWith('s-core') ? 2 : n.id.startsWith('s-dist') ? 3 : 4;
  }
  return {
    key: '5-site', title: 'Discovered site (150 in a star)', nodes, edges,
    facts: { level, pairs: [['s-core-a', 's-core-b'], ['s-fw-a', 's-fw-b'], ['s-rtr-a', 's-rtr-b']], locked: [], section: null },
  };
}

/** 6. Three sites of the campus kind, a WAN between their cores, each
 *  device carrying its site's name. */
export function threeSites(): LayoutFixture {
  const b = builder({ ports: true });
  const cores = ['A', 'B', 'C'].map((s, i) => campusInto(b, {
    pre: `${s}-`, site: `SITE-${s}`, distPairs: 3, accessPerPair: 8, aps: 4, servers: 2, internet: i === 0,
  }));
  b.link(cores[0]!.c1, cores[1]!.c1);
  b.link(cores[1]!.c1, cores[2]!.c1);
  b.link(cores[0]!.c2, cores[2]!.c2);
  scatter(b.nodes);
  return pack('6-sites', 'Three sites and a WAN', b);
}

/** 7. A flat network: every device a switch of unknown role, in a ring
 *  with a few chords. */
export function flatRing(): LayoutFixture {
  const b = builder();
  const sw: string[] = [];
  for (let i = 1; i <= 24; i++) sw.push(b.dev(`SW-${String(i).padStart(2, '0')}`, 'core-switch', 0));
  for (let i = 0; i < 24; i++) b.link(sw[i]!, sw[(i + 1) % 24]!);
  for (const [x, y] of [[0, 12], [4, 16], [8, 20], [2, 7]] as const) b.link(sw[x]!, sw[y]!);
  scatter(b.nodes);
  // Nothing feeds anything here: no levels to hold a layout to.
  for (const id of Object.keys(b.level)) delete b.level[id];
  return pack('7-ring', 'Flat ring with chords', b);
}

/** 8. Two locked devices and a drawn section holding part of the devices. */
export function lockedAndSection(): LayoutFixture {
  const b = builder();
  const net = b.dev('INTERNET', 'internet', 0);
  const fw = b.dev('FW-1', 'firewall', 1, { locked: true });
  b.link(net, fw);
  const c1 = b.dev('CORE-1', 'core-switch', 2);
  const c2 = b.dev('CORE-2', 'core-switch', 2);
  b.pair(c1, c2);
  b.link(c1, c2);
  b.link(fw, c1);
  b.link(fw, c2);
  const d1 = b.dev('DIST-A1', 'distribution-switch', 3);
  const d2 = b.dev('DIST-A2', 'distribution-switch', 3);
  b.pair(d1, d2);
  b.link(d1, d2);
  for (const d of [d1, d2]) for (const c of [c1, c2]) b.link(c, d);
  const acc: string[] = [];
  for (let i = 1; i <= 8; i++) {
    const a = b.dev(`ACC-0${i}`, 'access-switch', 4, i === 5 ? { locked: true } : {});
    acc.push(a);
    b.link(d1, a);
    b.link(d2, a);
  }
  const ssw = b.dev('SRV-SW-1', 'access-switch', 3);
  b.link(c1, ssw);
  b.link(c2, ssw);
  const srv = [1, 2, 3, 4].map((i) => {
    const s = b.dev(`SRV-${i}`, 'server', 4);
    b.link(ssw, s);
    return s;
  });
  // Put down by hand, roughly: the network on the left, the server room on
  // the right inside its section.
  const at = (id: string, x: number, y: number) => { b.nodes.find((n) => n.id === id)!.position = { x, y }; };
  at(net, 420, -180);
  at(fw, 420, 0);
  at(c1, 260, 190);
  at(c2, 600, 190);
  at(d1, 180, 380);
  at(d2, 660, 380);
  acc.forEach((a, i) => at(a, 40 + (i % 4) * 250, 580 + Math.floor(i / 4) * 200));
  at(ssw, 1500, 260);
  srv.forEach((s, i) => at(s, 1260 + i * 170, 470));
  const section: FixtureNode = {
    id: 'zone-servers', type: 'device', position: { x: 1200, y: 190 }, width: 760, height: 460,
    data: { label: 'Server room', deviceType: 'zone', tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
  };
  b.nodes.unshift(section);
  return pack('8-locked', 'Two locked devices and a section', b, { locked: [fw, acc[4]!], section: { id: section.id, holds: [ssw, ...srv] } });
}

/** 9. About 1,000 devices of the campus kind. */
export function campus1000(): LayoutFixture {
  const b = builder({ ports: true });
  campusInto(b, { distPairs: 26, accessPerPair: 12, apsPerAccess: 2, aps: 0, servers: 7 });
  scatter(b.nodes);
  return pack('9-campus1000', 'Campus of 1,000 devices', b);
}

/** A campus of about `devices` devices, for timing. */
export function campusOf(devices: number): LayoutFixture {
  const b = builder();
  // Per distribution pair: the pair, twelve access switches, two access
  // points on each.
  const perPair = 2 + 12 * 3;
  campusInto(b, { distPairs: Math.max(1, Math.round((devices - 12) / perPair)), accessPerPair: 12, apsPerAccess: 2, aps: 0, servers: 7 });
  scatter(b.nodes);
  return pack(`campus-${devices}`, `Campus of about ${devices} devices`, b);
}

/** An estate of 1,000 devices: seven sites of the discovered kind, the last
 *  of a hundred, their cores cabled in a ring and each to the first's. */
export function estate(): LayoutFixture {
  const nodes: FixtureNode[] = [];
  const edges: FixtureEdge[] = [];
  const level: Record<string, number> = {};
  const pairs: [string, string][] = [];
  const sites = 7;
  for (let s = 0; s < sites; s++) {
    const one = discoveredSite();
    const short = (id: string) => s < sites - 1 || !id.startsWith('s-acc-') || Number(id.slice(6)) < 90;
    const own = (id: string) => `x${s}-${id.slice(2)}`;
    for (const n of one.nodes) {
      if (!short(n.id)) continue;
      nodes.push({ ...n, id: own(n.id), position: { x: n.position.x + (s % 3) * 3400, y: n.position.y + Math.floor(s / 3) * 2300 }, data: { ...n.data, label: n.data.label.replace('XQ-HQ', `XQ-S0${s + 1}`) } });
      level[own(n.id)] = one.facts.level[n.id]!;
    }
    for (const e of one.edges) if (short(e.source) && short(e.target)) edges.push({ ...e, id: `x${s}-${e.id}`, source: own(e.source), target: own(e.target) });
    for (const [a, b] of one.facts.pairs) pairs.push([own(a), own(b)]);
  }
  const trunk = (a: string, b: string) => edges.push({ ...edges[0]!, id: `trunk-${a}-${b}`, source: a, target: b });
  for (let s = 1; s < sites; s++) {
    trunk('x0-core-a', `x${s}-core-a`);
    if (s > 1) trunk(`x${s - 1}-core-b`, `x${s}-core-a`);
  }
  return { key: '10-estate', title: 'Estate of 1,000 devices', nodes, edges, facts: { level, pairs, locked: [], section: null } };
}

/** A hall of 640 devices, as a list of them is imported: two cores, sixteen
 *  distribution switches and some forty switches on each, one with no
 *  cable. */
export function hall(): LayoutFixture {
  const b = builder({ ports: true });
  const cores = [1, 2].map((i) => b.dev(`HALL-CORE-${i}`, 'core-switch', 0));
  const dist = Array.from({ length: 16 }, (_, i) => b.dev(`HALL-DIST-${String(i + 1).padStart(2, '0')}`, 'distribution-switch', 1));
  for (const d of dist) for (const c of cores) b.link(d, c);
  for (let i = 0; i < 622; i++) {
    const a = b.dev(`HALL-ACC-${String(i + 1).padStart(3, '0')}`, 'access-switch', 2);
    if (i > 0) b.link(a, dist[i % 16]!);
  }
  scatter(b.nodes);
  return pack('11-hall', 'Hall of 640 devices', b);
}

/** An office of 31 devices as a person keeps it: two sections with devices of
 *  their own, three notes and a line of text beside the drawing, a port name
 *  at both ends of every link. */
export function headOffice(): LayoutFixture {
  const devices: [string, DeviceType, number, number][] = [
    ['ISP-A', 'internet', 808, 80], ['ISP-B', 'internet', 980, 80], ['EDGE-R1', 'router', 722, 316],
    ['EDGE-R2', 'router', 894, 316], ['FW-1', 'firewall', 722, 552], ['FW-2', 'firewall', 894, 552],
    ['CORE-1', 'core-switch', 722, 788], ['CORE-2', 'core-switch', 894, 788], ['DIST-1', 'distribution-switch', 497, 1228],
    ['DIST-2', 'distribution-switch', 1537, 1228], ['ACC-1', 'access-switch', 234, 1464], ['ACC-2', 'access-switch', 340, 1464],
    ['ACC-3', 'access-switch', 446, 1464], ['ACC-4', 'access-switch', 1067, 1228], ['ACC-5', 'access-switch', 1226, 1228],
    ['ACC-6', 'access-switch', 1380, 1464], ['ACC-7', 'access-switch', 1486, 1464], ['WLC-1', 'wireless-controller', 860, 1228],
    ['LB-1', 'load-balancer', 80, 1228], ['SRV-1', 'server', 600, 1464], ['SRV-2', 'server', 706, 1464],
    ['ESX-1', 'vm-host', 1640, 1464], ['AP-1', 'access-point', 234, 1598], ['AP-2', 'access-point', 340, 1598],
    ['AP-3', 'access-point', 446, 1598], ['PHONE-1', 'ip-phone', 1120, 1362], ['PRN-1', 'printer', 1226, 1362],
    ['CAM-2', 'camera', 1380, 1598], ['PC-1', 'endpoint', 1486, 1598], ['CAM-1', 'camera', 1014, 1362],
    ['SAN-1', 'storage', 1640, 1598],
  ];
  const cables = [
    'ISP-A ge-0/0/1 EDGE-R1 Gi0/0/0', 'ISP-B ge-0/0/1 EDGE-R2 Gi0/0/0', 'EDGE-R1 Gi0/0/1 FW-1 port1',
    'EDGE-R2 Gi0/0/1 FW-2 port1', 'EDGE-R1 Gi0/0/2 EDGE-R2 Gi0/0/2', 'FW-1 ha1 FW-2 ha1',
    'FW-1 ha2 FW-2 ha2', 'FW-1 port3 CORE-1 Te1/0/1', 'FW-2 port3 CORE-2 Te1/0/1',
    'FW-1 port4 CORE-2 Te1/0/2', 'FW-2 port4 CORE-1 Te1/0/2', 'CORE-1 Te1/0/47 CORE-2 Te1/0/47',
    'CORE-1 Te1/0/48 CORE-2 Te1/0/48', 'CORE-1 Te1/0/3 DIST-1 Te1/1/1', 'CORE-2 Te1/0/3 DIST-1 Te1/1/2',
    'CORE-1 Te1/0/4 DIST-2 Te1/1/1', 'CORE-2 Te1/0/4 DIST-2 Te1/1/2', 'DIST-1 Gi1/0/1 ACC-1 Gi1/0/49',
    'DIST-1 Gi1/0/2 ACC-2 Gi1/0/49', 'DIST-1 Gi1/0/3 ACC-3 Gi1/0/49', 'CORE-1 Te1/0/5 ACC-4 Te1/1/1',
    'CORE-2 Te1/0/5 ACC-5 Te1/1/1', 'DIST-2 Gi1/0/1 ACC-6 Gi1/0/49', 'DIST-2 Gi1/0/2 ACC-7 Gi1/0/49',
    'ACC-1 Gi1/0/1 AP-1 eth0', 'ACC-2 Gi1/0/1 AP-2 eth0', 'ACC-3 Gi1/0/1 AP-3 eth0',
    'ACC-4 Gi1/0/1 PHONE-1 pc', 'ACC-5 Gi1/0/1 PRN-1 eth0', 'ACC-4 Gi1/0/2 CAM-1 eth0',
    'ACC-7 Gi1/0/1 PC-1 eth0', 'ACC-6 Gi1/0/1 CAM-2 eth0', 'SRV-1 eth0 DIST-1 Gi1/0/10',
    'SRV-2 eth0 DIST-1 Gi1/0/11', 'ESX-1 vmnic0 DIST-2 Te1/0/10', 'ESX-1 vmnic1 DIST-2 Te1/0/11',
    'ESX-1 vmnic2 SAN-1 fc0', 'LB-1 1.1 CORE-1 Te1/0/6', 'CORE-2 Te1/0/6 WLC-1 Te0/0/1',
  ];
  const b = builder();
  for (const [label, type, x, y] of devices) {
    b.dev(label, type, 0);
    b.nodes[b.nodes.length - 1]!.position = { x, y };
  }
  for (const c of cables) {
    const [from, fromPort, to, toPort] = c.split(' ') as [string, string, string, string];
    b.link(from.toLowerCase(), to.toLowerCase());
    Object.assign(b.edges[b.edges.length - 1]!.data, { sourcePortLabel: fromPort, targetPortLabel: toPort });
  }
  const drawn = (id: string, type: string, label: string, x: number, y: number, width: number, height: number): FixtureNode =>
    ({ id, type, position: { x, y }, width, height, data: { label, deviceType: type === 'note' ? undefined : type, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } }) as unknown as FixtureNode;
  const about = [
    drawn('users-west', 'zone', 'Users west', 178, 1372, 420, 300),
    drawn('wireless', 'zone', 'Section', 761, 1220, 420, 300),
    drawn('change-note', 'note', '', 1546, 434, 260, 250),
    drawn('sticky-note', 'note', '', 1875, 561, 260, 160),
    drawn('note', 'note', '', 1546, 814, 260, 160),
    drawn('heading', 'text', 'Cutover on Saturday', 1935, 379, 140, 30),
  ].map((n) => ({ ...n, type: (n.type as string) === 'note' ? 'note' : 'device' }) as FixtureNode);
  b.nodes.push(...about);
  return pack('12-office', 'Head office with sections and notes', b);
}

export const LAYOUT_FIXTURES: readonly (() => LayoutFixture)[] = [
  smallOffice, campus, hubSpoke, fabric, discoveredSite, threeSites, flatRing, lockedAndSection, campus1000,
];
