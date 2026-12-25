import { describe, expect, it } from 'vitest';

import { crawlChangesOn } from './crawlApply';
import { crawlFindings } from './crawlFindings';
import { resultRows } from './crawlRun';
import type { CrawledDevice, Neighbor } from './ipc';
import { isWayOut } from './neighbourKinds';
import { applyChanges, reconcile, type Change } from './reconcile';
import { keptIdentities, reviewable } from './reviewFilter';
import { readText } from './sourceText.fixture';
import { buildTopology } from './topology';
import { emptyDocument, type ProjectDocument } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

/**
 * What a run did not read is not evidence.
 *
 * One campus, drawn from a run that read all of it, and then read again by
 * runs that did not: stopped at three points, pointed at two switches of
 * seven, and by the other engine, which words the same facts differently.
 * None of them may offer anything that is not so, and the diagram ends as
 * it began. And begun from any of them, the full run after it ends on the
 * diagram the full run draws.
 *
 * The files are what the real builders hand the page, written by the
 * simulator's own tests: `collected-networks.json` by a whole run,
 * `campus-read-in-part.json` by runs that had read less of the same
 * network, `campus-classic-crawl.json` by the classic crawler over it, and
 * `multivendor-classic-crawl.json` by the same over a network of switches it
 * reads no neighbours of, which `collected-networks.json` holds as well.
 */
type Result = { devices: CrawledDevice[]; notVisited: Neighbor[]; cancelled?: boolean };
const file = (name: string): unknown => JSON.parse(readText(new URL(`./fixtures/${name}`, import.meta.url)));
const campus = (file('collected-networks.json') as Record<string, CrawledDevice[]>).campus!;
// The maker of a collected device's platform is named by the application,
// from its catalog, after the builder has built the view.
const named = (devices: CrawledDevice[]) => devices.map((d) => (d.reachedBy === 'reported' ? d : { ...d, vendor: d.vendor ?? 'Cisco' }));
// That file lists the devices alone; the two ways out are listed by a run
// as addresses it did not visit.
const whole: Result = { devices: named(campus), notVisited: campus.flatMap((d) => d.neighbors.filter(isWayOut)) };
/** Each file keeps one route of each protocol a device has, to be small,
 *  and not always the same one: a device whose routes were read is given
 *  those of the first. */
const sameRoutes = (r: Result): Result => ({
  ...r,
  devices: named(r.devices).map((d) => (d.routes?.length ? { ...d, routes: campus.find((x) => x.hostname === d.hostname)!.routes } : d)),
});
const part = Object.fromEntries(Object.entries(file('campus-read-in-part.json') as Record<string, Result>).map(([name, r]) => [name, sameRoutes(r)]));
const classic = sameRoutes(file('campus-classic-crawl.json') as Result);

/** The full run as SNMP has it of some devices: what it says of itself and
 *  whom it names, with no port-channels, spanning tree or port modes. */
const overSnmp = (names: string[] | 'all', from: Result = whole): Result => ({
  ...from,
  devices: from.devices.map((d) =>
    names === 'all' || names.includes(d.hostname) ? { ...d, reachedBy: 'snmp' as const, portChannels: [], spanningTree: [], portVlans: [], vlans: [], incomplete: null } : d,
  ),
});

const MANAGEMENT = (address: string) => address.startsWith('127.31.1.');
const TWO = (address: string) => /^127\.31\.1\.2[0-3]$/.test(address);
let clock = 1_767_225_600_000;

/** A result compared with the document's page as the panel compares it,
 *  every row ticked: what the review lists. */
function review(doc: ProjectDocument, result: Result, inScope: ((a: string) => boolean) | null = MANAGEMENT): Change[] {
  const page = doc.pages[0]!;
  const layer = (name: string) => (page.canvas.layers ?? []).find((l) => l.name.toLowerCase() === name)?.id;
  const topo = buildTopology(result, 'p', {
    existingNodes: page.nodes,
    existingEdges: page.edges,
    collectedAt: (clock += 60_000),
    checks: doc.probes,
    views: { physical: layer('physical'), logical: layer('logical') },
  });
  const changes = reconcile({ page, topo, devices: result.devices, cancelled: result.cancelled, inScope, tellNotFound: true });
  // Nothing is told above the review that the review does not offer.
  expect(changes.filter((c) => c.reportOnly)).toEqual([]);
  const rows = resultRows(result, new Set());
  return reviewable(changes, page, topo, keptIdentities(rows));
}

const take = (doc: ProjectDocument, changes: Change[]): ProjectDocument => crawlChangesOn(doc, doc.pages[0]!.id, changes.filter((c) => c.accept)).doc;

/** What a diagram says, whatever order and place it was drawn in. */
function said(doc: ProjectDocument, main = true) {
  const { nodes, edges } = doc.pages[0]!;
  const name = new Map(nodes.map((n) => [n.id, (n.data as DeviceNodeData).label]));
  return {
    devices: nodes
      .map((n) => n.data as DeviceNodeData)
      .map((d) => [d.label, d.role, d.deviceType, d.model, d.serial, main ? d.addresses?.find((a) => a.isPrimary)?.address : '', d.judgedOn?.reading ?? 'settled'].join(' | '))
      .sort(),
    links: edges
      .map((e) => {
        const d = e.data as LinkData;
        const ends = [`${name.get(e.source)} ${d.sourcePortLabel}`.trim(), `${name.get(e.target)} ${d.targetPortLabel}`.trim()].sort();
        return `${ends.join(' - ')}${d.layer3 ? ' (layer 3)' : d.relation ? ` (${d.relation})` : ''}`;
      })
      .sort(),
  };
}

const drawnWhole = () => {
  const empty = emptyDocument();
  return take(empty, review(empty, whole));
};

/** The lines a device only read again is listed with. */
const READ_AGAIN = /^((Ports|VLANs|Routes|Uptime|Spanning tree)[^;]* read again(; .* kept as an earlier run read them)?|Read again; .*|Read in full this time|Read in part: .*)$/;

describe('a network already drawn, read again by runs that read less of it', () => {
  it('is offered nothing that is not so, and ends as it began', () => {
    let doc = drawnWhole();
    const began = said(doc);
    expect(began.devices).toHaveLength(9);
    expect(began.links.filter((l) => !l.endsWith('(layer 3)'))).toHaveLength(17);
    const steps: [string, Result, ((a: string) => boolean)?][] = [
      ['stopped once one switch had been recognised', part['stopped-at-once']!],
      ['stopped before any port-channel was read', part['stopped-before-its-bundles']!],
      ['stopped on the last switch', part['stopped-near-its-end']!],
      ['pointed at two access switches', part['two-access-switches']!, TWO],
      ['over SNMP alone', overSnmp('all')],
      ['over SNMP at the switches at one end, stopped before the bundles of the others', overSnmp(['ACC-1', 'ACC-2', 'ACC-3'], part['stopped-before-its-bundles']!)],
      ['by the classic crawler', classic],
      ['in full', whole],
    ];
    for (const [step, result, scope] of steps) {
      const changes = review(doc, result, scope);
      expect(changes.filter((c) => c.kind !== 'changed').map((c) => c.title), step).toEqual([]);
      expect(changes.filter((c) => c.subject === 'link').map((c) => [c.title, c.details]), step).toEqual([]);
      const ticked = changes.filter((c) => c.accept);
      expect(ticked.flatMap((c) => c.details.map((d) => `${c.title}: ${d}`)).filter((l) => !READ_AGAIN.test(l.replace(/^[^:]*: /, ''))), step).toEqual([]);
      // Offered and not ticked: the address the other engine would use.
      const asked = changes.filter((c) => !c.accept);
      expect(asked.map((c) => c.aside), step).toEqual(result === classic ? Array(4).fill('mainAddress') : []);
      doc = take(doc, changes);
      expect(said(doc), step).toEqual(began);
    }
  });

  it('is offered no removal by a run that failed on a device, and one where all that was cabled to it was read and is silent', () => {
    const doc = drawnWhole();
    const without = (name: string): Result => ({
      devices: whole.devices
        .filter((d) => d.hostname !== name)
        .map((d) => ({ ...d, neighbors: d.neighbors.filter((n) => n.shortName !== name) })),
      notVisited: [],
    });
    const gone = (result: Result, over: { failed?: string[] } = {}) => {
      const page = doc.pages[0]!;
      const topo = buildTopology(result, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt: (clock += 60_000) });
      return reconcile({ page, topo, devices: result.devices, cancelled: result.cancelled, inScope: MANAGEMENT, ...over })
        .filter((c) => c.kind === 'removed' && c.subject === 'device')
        .map((c) => [c.title, c.accept]);
    };
    // Both distribution switches were read, and neither has it any more.
    expect(gone(without('ACC-3'))).toEqual([['ACC-3 was not found', false]]);
    // Said to be there by a refused login, or not known because one of the
    // two was cut short or not read at all, or the run was stopped.
    expect(gone(without('ACC-3'), { failed: ['127.31.1.23'] })).toEqual([]);
    const cut = without('ACC-3');
    const dist2 = cut.devices.findIndex((d) => d.hostname === 'DIST-2');
    cut.devices[dist2] = { ...cut.devices[dist2]!, incomplete: { reason: 'failed', notRead: ['neighbours'] } };
    expect(gone(cut)).toEqual([]);
    expect(gone({ ...without('ACC-3'), cancelled: true })).toEqual([]);
    const unread = without('ACC-3');
    unread.devices = unread.devices.filter((d) => d.hostname !== 'DIST-2');
    expect(gone(unread)).toEqual([]);
  });
});

describe('a network drawn by the engine and crawled by the one that reads no neighbours on it', () => {
  const vendors = (file('collected-networks.json') as Record<string, CrawledDevice[]>)['multivendor-campus']!;
  const crawled = file('multivendor-classic-crawl.json') as Result;
  const everywhere = (address: string) => address.startsWith('127.62.1.');
  const empty = emptyDocument();
  const doc = take(empty, review(empty, { devices: vendors, notVisited: vendors.flatMap((d) => d.neighbors.filter(isWayOut)) }, everywhere));

  it('says on most of them that no neighbour table was read', () => {
    expect(crawled.devices.filter((d) => d.neighborTables?.length === 0).map((d) => d.hostname)).toEqual(['CW-ACC-1', 'CW-CORE-1', 'EXOS-ACC-1', 'HW-AGG-1', 'ICX-ACC-1', 'MC-1']);
  });

  it('is offered no link for removal, no cable between two VLANs, and no orphan', () => {
    const began = said(doc);
    expect(began.links.filter((l) => !l.endsWith('(layer 3)')).length).toBeGreaterThanOrEqual(7);
    expect(began.links.filter((l) => l.endsWith('(layer 3)')).length).toBeGreaterThan(0);
    const changes = review(doc, crawled, everywhere);
    expect(changes.filter((c) => c.kind !== 'changed').map((c) => [c.title, c.details])).toEqual([]);
    expect(crawlFindings(crawled).map((f) => f.message)).toEqual([]);
    expect(said(take(doc, changes)).links).toEqual(began.links);
  });

  it('is told of no route as changed that the two only write differently', () => {
    const lines = review(doc, crawled, everywhere).flatMap((c) => c.details);
    expect(lines.filter((l) => /^Routes? .*→/.test(l))).toEqual([]);
  });

  it('still offers a link one of them would have named, and a route its device no longer has', () => {
    // FSW-1 answered for its neighbours; without the core in its table the link is gone.
    const silent: Result = { ...crawled, devices: crawled.devices.map((d) => (d.hostname === 'FSW-1' ? { ...d, neighbors: [] } : d)) };
    expect(review(doc, silent, everywhere).filter((c) => c.kind === 'removed').map((c) => [c.title, c.accept])).toEqual([[expect.stringMatching(/^(CW-CORE-1|FSW-1) .* (FSW-1|CW-CORE-1) /), false]]);
  });
});

describe('two devices read in separate runs', () => {
  /** One device of the campus, alone in its run: what it says of itself and
   *  whom it names. */
  const alone = (name: string): Result => {
    const d = whole.devices.find((x) => x.hostname === name)!;
    return { devices: [d], notVisited: d.neighbors.filter((n) => !isWayOut(n)) };
  };
  it.each([['ACC-1', 'DIST-1'], ['DIST-1', 'ACC-1']])('%s and then %s: their port-channel is one link, with a name at each end', (first, second) => {
    const empty = emptyDocument();
    let doc = take(empty, review(empty, alone(first)));
    const between = (d: ProjectDocument) => said(d).links.filter((l) => l.includes('ACC-1') && l.includes('DIST-1') && !l.endsWith('(layer 3)'));
    expect(between(doc)).toHaveLength(1);
    const changes = review(doc, alone(second)).filter((c) => c.subject === 'link' && c.title.includes('ACC-1') && c.title.includes('DIST-1'));
    expect(changes.map((c) => [c.kind, c.accept, c.addEdges?.length])).toEqual([['changed', true, 1]]);
    doc = take(doc, changes);
    expect(between(doc)).toEqual(['ACC-1 Po1 - DIST-1 Po11']);
    const link = doc.pages[0]!.edges.find((e) => (e.data as LinkData).sourcePortLabel === 'Po1' || (e.data as LinkData).targetPortLabel === 'Po1')!.data as LinkData;
    expect([link.bundle?.source.length, link.bundle?.target.length]).toEqual([2, 2]);
    expect(link.notes).toContain('Po1');
    expect(link.notes).toContain('Po11');
  });
});

describe('a device that could not have named another', () => {
  const said = (result: Result, page: { nodes: ProjectDocument['pages'][number]['nodes']; edges: ProjectDocument['pages'][number]['edges'] }) => {
    const topo = buildTopology(result, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt: (clock += 60_000) });
    return reconcile({ page, topo, devices: result.devices, inScope: () => true });
  };
  const box = (hostname: string, address: string, over: Partial<CrawledDevice> = {}): CrawledDevice => ({ ...campus[0]!, hostname, address, probeTarget: address, addresses: [{ ip: address, interface: null, isManagement: true }], serial: null, neighbors: [], attached: [], portChannels: [], routes: [], defaultNextHop: null, defaultNextHops: [], ...over });
  const names = (name: string, address: string, port: string, remote: string, discoveredBy: Neighbor['discoveredBy'] = 'lldp'): Neighbor => ({ ...campus[0]!.neighbors.find((n) => !isWayOut(n))!, deviceId: name, shortName: name, addresses: [{ ip: address, interface: null, isManagement: true }], localInterface: port, remoteInterface: remote, serial: null, chassisId: null, discoveredBy });
  const removed = (changes: Change[]) => changes.filter((c) => c.kind === 'removed').map((c) => c.title);

  it('is no word that it is gone: one that speaks no neighbour protocol, or one joined to it by a shared subnet', () => {
    // A firewall and a router on a /30, which is a cable where both are read; and a switch that heard the firewall.
    const firewall = box('FW', '192.0.2.1', { class: 'firewall', neighbors: [names('RT', '192.0.2.2', 'port1', 'Gi0/1', 'subnet')], namesNoNeighbour: true });
    const router = box('RT', '192.0.2.2', { class: 'router', neighbors: [names('FW', '192.0.2.1', 'Gi0/1', 'port1', 'subnet')], namesNoNeighbour: true });
    const heard = box('SW', '192.0.2.3', { neighbors: [names('FW', '192.0.2.1', 'Gi0/2', 'port2')] });
    const all: Result = { devices: [{ ...firewall, neighbors: [...firewall.neighbors, names('SW', '192.0.2.3', 'port2', 'Gi0/2')] }, router, heard], notVisited: [] };
    const empty = { nodes: [], edges: [] };
    const page = applyChanges(empty, said(all, empty));
    expect(page.edges.map((e) => Boolean((e.data as LinkData).fromSubnet)).sort()).toEqual([false, true]);
    // The firewall alone: it names neither, and never did.
    expect(removed(said({ devices: [{ ...firewall, neighbors: [] }], notVisited: [] }, page))).toEqual([]);
    // The firewall and the switch: the switch would name the firewall, and nobody would name the router.
    expect(removed(said({ devices: [{ ...firewall, neighbors: [names('SW', '192.0.2.3', 'port2', 'Gi0/2')] }, heard], notVisited: [] }, page))).toEqual([]);
    // Were the router speaking to the switch, the switch's silence is word of it.
    const spoken = applyChanges(empty, said({ devices: [box('RT', '192.0.2.2'), box('SW', '192.0.2.3', { neighbors: [names('RT', '192.0.2.2', 'Gi0/2', 'Gi0/3')] })], notVisited: [] }, empty));
    expect(removed(said({ devices: [box('SW', '192.0.2.3')], notVisited: [] }, spoken))).toEqual(['RT was not found']);
  });
});

describe('a network first drawn by a run that read less of it', () => {
  const full = said(drawnWhole());
  const first: [string, Result][] = [...Object.entries(part), ['classic', classic]];

  it.each(first)('%s, and then in full, is the diagram a full run draws', (name, result) => {
    const empty = emptyDocument();
    const doc = take(empty, review(empty, result));
    const changes = review(doc, whole);
    expect(changes.filter((c) => c.kind === 'removed' || c.kind === 'moved')).toEqual([]);
    // The classic crawler's choice of address stays, and is the only thing asked.
    expect(changes.filter((c) => !c.accept).map((c) => c.aside)).toEqual(name === 'classic' ? Array(4).fill('mainAddress') : []);
    const after = take(doc, changes);
    expect(said(after, name !== 'classic')).toEqual(name === 'classic' ? { ...full, devices: said(drawnWhole(), false).devices } : full);
  });

  it('says of a role judged from a switch read in part that it is, and corrects it in the open', () => {
    const empty = emptyDocument();
    const offered = review(empty, part['stopped-near-its-end']!);
    const core2 = offered.find((c) => c.title === 'CORE-2')!;
    const role = (core2.addNodes![0]!.data as DeviceNodeData).role;
    expect(core2.details.some((d) => d.startsWith(`Role ${role} is judged from a device not read in full`))).toBe(true);
    let doc = take(empty, offered);
    // Cut short again, it is left as it is.
    doc = take(doc, review(doc, part['stopped-near-its-end']!));
    const of = (d: ProjectDocument) => d.pages[0]!.nodes.map((n) => n.data as DeviceNodeData).find((x) => x.label === 'CORE-2')!;
    expect(of(doc).role).toBe(role);
    const corrected = review(doc, whole).find((c) => c.title === 'CORE-2')!;
    expect(corrected.details).toContain(`Role: ${role} → Core`);
    const after = of(take(doc, [corrected]));
    expect([after.role, after.deviceType, after.judgedOn]).toEqual(['Core', 'core-switch', undefined]);
    // A role a person wrote since is theirs, and so is a shape they chose.
    const page = doc.pages[0]!;
    const typed: ProjectDocument = { ...doc, pages: [{ ...page, nodes: page.nodes.map((n) => ((n.data as DeviceNodeData).label === 'CORE-2' ? { ...n, data: { ...n.data, role: 'Lab core', deviceType: 'l3-switch' } } : n)) as typeof page.nodes }] };
    const kept = of(take(typed, review(typed, whole)));
    expect([kept.role, kept.deviceType, kept.judgedOn]).toEqual(['Lab core', 'l3-switch', undefined]);
  });

  it('takes no role back over SNMP, and still corrects it at the next login', () => {
    const of = (d: ProjectDocument) => d.pages[0]!.nodes.map((n) => n.data as DeviceNodeData).find((x) => x.label === 'CORE-2')!;
    const drawnBy = (r: Result) => take(emptyDocument(), review(emptyDocument(), r));
    let doc = drawnBy(part['stopped-near-its-end']!);
    const was = [of(doc).role, of(doc).deviceType];
    for (const less of [overSnmp('all'), overSnmp(['CORE-2']), overSnmp('all', { ...whole, devices: whole.devices.map((d) => ({ ...d, class: 'unknown' as const })) })]) {
      doc = take(doc, review(doc, less));
      expect([of(doc).role, of(doc).deviceType, of(doc).judgedOn?.reading]).toEqual([...was, 'part']);
    }
    doc = take(doc, review(doc, whole));
    expect([of(doc).role, of(doc).deviceType, of(doc).judgedOn]).toEqual(['Core', 'core-switch', undefined]);
    // Drawn over SNMP first, what it was taken for is settled by a login too.
    const first = drawnBy(overSnmp('all'));
    expect(of(first).judgedOn?.reading).toBe('snmp');
    expect(said(take(first, review(first, whole)))).toEqual(full);
  });

  it('folds the member cables an earlier stopped run drew beside the port-channel into it', () => {
    // As a page was left by a version that took them for new cables.
    const doc = drawnWhole();
    const page = doc.pages[0]!;
    const id = (name: string) => page.nodes.find((n) => (n.data as DeviceNodeData).label === name)!.id;
    const po = page.edges.find((e) => [e.source, e.target].sort().join() === [id('DIST-1'), id('ACC-1')].sort().join() && !(e.data as LinkData).layer3)!;
    const stray = [['Twe1/0/1', 'Te1/1/1'], ['Twe1/0/2', 'Te1/1/2']].map(([a, b], i) => ({
      id: `stray-${i}`, source: id('DIST-1'), target: id('ACC-1'), type: 'live',
      data: { ...po.data, bundle: undefined, sourcePortLabel: a, targetPortLabel: b, notes: `Discovered: ${a} ↔ ${b}` },
    }));
    const left = (checked: string[] = []): ProjectDocument => ({
      ...doc,
      pages: [{ ...page, edges: [...page.edges, ...stray] as typeof page.edges }],
      probes: checked.map((objectId) => ({ id: `c-${objectId}`, objectKind: 'edge', objectId, target: '127.31.1.21' })) as unknown as ProjectDocument['probes'],
    });
    const links = (d: ProjectDocument) => review(d, whole).filter((c) => c.subject === 'link');
    const [fold, ...rest] = links(left());
    expect(rest).toEqual([]);
    expect([fold!.kind, fold!.accept, fold!.at, fold!.removeEdgeIds]).toEqual(['changed', true, { edgeId: po.id }, ['stray-0', 'stray-1']]);
    expect(fold!.details).toEqual(['One port-channel: 2 drawn links that are cables of it go into this one (Twe1/0/1 – Te1/1/1, Twe1/0/2 – Te1/1/2)']);
    expect(said(take(left(), review(left(), whole)))).toEqual(full);
    // One with a check on it goes only when a person says so.
    expect(links(left(['stray-1'])).map((c) => c.accept)).toEqual([false]);
  });
});
