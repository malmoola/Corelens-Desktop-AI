import { describe, expect, it } from 'vitest';

import type { CrawledDevice, Neighbor } from './ipc';
import { applyChanges, reconcile } from './reconcile';
import { reviewKind } from './reviewGroups';
import { buildTopology } from './topology';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

const nb = (name: string, local: string, remote: string, ip = ''): Neighbor => ({
  deviceId: name, shortName: name, addresses: ip ? [{ ip, interface: null, isManagement: true }] : [], localInterface: local,
  remoteInterface: remote, platform: null, serial: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp',
  chassisId: null, vendor: null,
});
const dev = (hostname: string, address: string, neighbors: Neighbor[] = [], over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address, class: 'switch',
  platform: null, serial: null, version: null, neighbors, hops: 0, reachedBy: 'ssh', attached: [], ...over,
});
/** The cable a switch that is gone was once reported on. */
const toGone = nb('GONE', 'Gi1/0/9', 'Gi0/1', '192.0.2.9');
const inside = (a: string) => a.startsWith('192.0.2.');
/** Each run of a test reads later than the one before. */
let clock = Date.now();
const run = (page: { nodes: TopoNode[]; edges: TopoEdge[] }, devices: CrawledDevice[], attached: { device: CrawledDevice['attached'][number]; host: string }[] = []) => {
  const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, attached, collectedAt: (clock += 1000) });
  return reconcile({ page, topo, devices, inScope: inside });
};
/** What a run offers beyond each device's new reading. A device the run
 *  read carries the run's time, so every run lists its devices as read
 *  again, beside the findings. */
const beyondReadings = (changes: ReturnType<typeof run>) => changes.filter((c) => c.aside !== 'reread');
const first = (devices: CrawledDevice[]) => {
  const topo = buildTopology({ devices, notVisited: [] }, 'p', { collectedAt: (clock += 1000) });
  return applyChanges({ nodes: [], edges: [] }, reconcile({ page: { nodes: [], edges: [] }, topo, devices, inScope: inside }));
};

describe('reconciling a crawl with the diagram', () => {
  it('offers new devices and their links, ticked', () => {
    const devices = [dev('CORE', '192.0.2.1', [nb('ACC', 'Gi1/0/1', 'Gi0/1', '192.0.2.2')]), dev('ACC', '192.0.2.2', [], { hops: 1 })];
    const changes = reconcile({ page: { nodes: [], edges: [] }, topo: buildTopology({ devices, notVisited: [] }, 'p'), devices, inScope: inside });
    expect(changes.map((c) => [c.kind, c.subject, c.title, c.accept])).toEqual([
      ['added', 'device', 'CORE', true],
      ['added', 'device', 'ACC', true],
    ]);
    const applied = applyChanges({ nodes: [], edges: [] }, changes);
    expect(applied.nodes).toHaveLength(2);
    expect(applied.edges).toHaveLength(1);
  });

  it('counts every link of a new device, whichever of the two ends brings it', () => {
    const devices = [
      dev('CORE', '192.0.2.1', [nb('ACC-1', 'Gi1/0/1', 'Gi0/1', '192.0.2.2'), nb('ACC-2', 'Gi1/0/2', 'Gi0/1', '192.0.2.3')]),
      dev('ACC-1', '192.0.2.2', [], { hops: 1 }),
      dev('ACC-2', '192.0.2.3', [nb('ACC-1', 'Gi0/2', 'Gi0/2', '192.0.2.2')], { hops: 1 }),
      dev('ALONE', '192.0.2.9'),
    ];
    const changes = reconcile({ page: { nodes: [], edges: [] }, topo: buildTopology({ devices, notVisited: [] }, 'p'), devices, inScope: inside });
    const links = Object.fromEntries(changes.map((c) => [c.title, c.details.find((d) => /link/.test(d)) ?? null]));
    expect(links).toEqual({ CORE: 'with 2 links', 'ACC-1': 'with 2 links', 'ACC-2': 'with 2 links', ALONE: null });
    // And each link is still added once.
    expect(applyChanges({ nodes: [], edges: [] }, changes).edges).toHaveLength(3);
  });

  it('describes only what changed on a device already drawn', () => {
    const page = first([dev('CORE', '192.0.2.1', [], { platform: 'C9300-24T' })]);
    const changes = run(page, [dev('CORE', '192.0.2.1', [], { platform: 'C9300-48P', uptimeSeconds: 60 })]);
    expect(changes.map((c) => [c.kind, c.title])).toEqual([['changed', 'CORE']]);
    // The reading brought how long it has been up and no table: it says so, and claims no table.
    expect(changes[0]!.details).toEqual(['Model: C9300-24T → C9300-48P', 'Uptime read again']);
    const again = run(page, [dev('CORE', '192.0.2.1', [], { platform: 'C9300-24T' })]);
    expect(beyondReadings(again)).toEqual([]);
    expect(again.map((c) => c.details)).toEqual([['Read again; no table came back']]);
  });

  it('says of a device read in part that it was, and keeps what an earlier run read where this one came back with less', () => {
    const port = (p: string) => ({ port: p, description: '', status: 'connected', vlan: '1', duplex: '', speed: '', media: '' });
    const cut = { reason: 'stopped' as const, notRead: ['ports', 'VLANs'] };
    // New to the page: listed with the note.
    const fresh = run({ nodes: [], edges: [] }, [dev('CORE', '192.0.2.1', [], { incomplete: cut })]);
    expect(fresh.map((c) => [c.kind, c.title])).toEqual([['added', 'CORE']]);
    expect(fresh[0]!.details).toContain('Read in part: the run was stopped. Not read: ports, VLANs.');
    // Drawn with its ports by an earlier run, cut before its ports this time.
    const page = first([dev('CORE', '192.0.2.1', [], { ports: [port('Gi0/1'), port('Gi0/2')], uptimeSeconds: 60 })]);
    const changes = run(page, [dev('CORE', '192.0.2.1', [], { incomplete: cut, uptimeSeconds: 90 })]);
    expect(changes.map((c) => [c.kind, c.title])).toEqual([['changed', 'CORE']]);
    expect(changes[0]!.details).toEqual(['Read in part: the run was stopped. Not read: ports, VLANs. What an earlier run read from it is kept and shown.']);
    const after = applyChanges(page, changes);
    const data = after.nodes[0]!.data as DeviceNodeData;
    expect(data.inventory?.ports.map((p) => p.port)).toEqual(['Gi0/1', 'Gi0/2']);
    expect(data.readInPart).toEqual({ ...cut, keptEarlier: true });
    // Asked again with nothing new to say: nothing to review.
    const asked = run(after, [dev('CORE', '192.0.2.1', [], { incomplete: cut, uptimeSeconds: 90 })]);
    expect(beyondReadings(asked)).toEqual([]);
    // Its time is kept beside the earlier tables, which stay.
    expect(asked.map((c) => c.details)).toEqual([['Read again; the tables an earlier run read are kept']]);
    expect(asked[0]!.patch?.data.inventory?.ports.map((p) => p.port)).toEqual(['Gi0/1', 'Gi0/2']);
    // Read in full again: the note goes, and the review says why.
    const whole = run(after, [dev('CORE', '192.0.2.1', [], { ports: [port('Gi0/1')], uptimeSeconds: 120 })]);
    expect(whole[0]!.details).toEqual(['Port Gi0/2: gone', 'Read in full this time']);
    expect((applyChanges(after, whole).nodes[0]!.data as DeviceNodeData).readInPart).toBeUndefined();
  });

  it('tells devices a run was stopped on apart from the ones that changed, and what none was read for once', () => {
    const port = (p: string) => ({ port: p, description: '', status: 'connected', vlan: '1', duplex: '', speed: '', media: '' });
    const page = first(['1', '2', '3'].map((n) => dev(`SW-${n}`, `192.0.2.${n}`, [], { platform: 'C9300-24T', ports: [port('Gi0/1')] })));
    const cut = (...own: string[]) => ({ reason: 'stopped' as const, notRead: ['ports', 'routes', ...own] });
    const changes = run(page, [
      dev('SW-1', '192.0.2.1', [], { platform: 'C9300-24T', incomplete: cut() }),
      dev('SW-2', '192.0.2.2', [], { platform: 'C9300-24T', incomplete: cut('VRFs') }),
      // Cut short too, and what it did say is another model.
      dev('SW-3', '192.0.2.3', [], { platform: 'C9300-48P', incomplete: cut() }),
    ]);
    expect(changes.map((c) => [c.title, reviewKind(c), c.details])).toEqual([
      ['SW-1', 'part', ['Read in part: the run was stopped.']],
      ['SW-2', 'part', ['Read in part: the run was stopped. Also not read: VRFs.']],
      ['SW-3', 'changed', ['Model: C9300-24T → C9300-48P', 'Read in part: the run was stopped.']],
    ]);
    expect(new Set(changes.map((c) => c.partCommon))).toEqual(new Set(['Not read on any of the 3 devices read in part: ports, routes. What an earlier run read from them is kept and shown.']));
  });

  it('does not offer to remove a link because a device read in part did not report it', () => {
    const devices = (over: Partial<CrawledDevice> = {}) => [
      dev('CORE', '192.0.2.1', [nb('ACC', 'Gi1/0/1', 'Gi0/1', '192.0.2.2')], { uptimeSeconds: 60, ...over }),
      dev('ACC', '192.0.2.2', [nb('CORE', 'Gi0/1', 'Gi1/0/1', '192.0.2.1')], { hops: 1, uptimeSeconds: 60 }),
    ];
    const page = first(devices());
    const silent = (over: Partial<CrawledDevice>) => [
      dev('CORE', '192.0.2.1', [], { uptimeSeconds: 61, ...over }),
      dev('ACC', '192.0.2.2', [], { hops: 1, uptimeSeconds: 61 }),
    ];
    expect(run(page, silent({})).filter((c) => c.kind === 'removed' && c.subject === 'link')).toHaveLength(1);
    expect(run(page, silent({ incomplete: { reason: 'time-limit', notRead: ['neighbours'] } })).filter((c) => c.kind === 'removed')).toEqual([]);
  });

  it('proposes, unticked, removing a crawled device inside the run’s subnets that was not found', () => {
    const page = first([dev('CORE', '192.0.2.1', [nb('GONE', 'Gi1/0/9', 'Gi0/1', '192.0.2.9'), nb('FAR', 'Gi1/0/8', 'Gi0/1', '198.51.100.9')]), dev('GONE', '192.0.2.9'), dev('FAR', '198.51.100.9')]);
    const changes = run(page, [dev('CORE', '192.0.2.1')]);
    const removals = changes.filter((c) => c.kind === 'removed');
    expect(removals.map((c) => [c.title, c.accept])).toEqual([['GONE was not found', false]]);
    // Nothing is removed unless it is accepted.
    expect(applyChanges(page, changes.filter((c) => c.accept)).nodes).toHaveLength(3);
    expect(applyChanges(page, removals).nodes).toHaveLength(2);
    // With no subnet limit, nothing is offered for removal at all.
    const topo = buildTopology({ devices: [dev('CORE', '192.0.2.1')], notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges });
    expect(reconcile({ page, topo, devices: [dev('CORE', '192.0.2.1')], inScope: null }).filter((c) => c.kind === 'removed')).toEqual([]);
  });

  it('proposes, unticked, removing a discovered link both ends stopped reporting', () => {
    const page = first([dev('CORE', '192.0.2.1', [nb('ACC', 'Gi1/0/1', 'Gi0/1', '192.0.2.2')]), dev('ACC', '192.0.2.2', [], { hops: 1 })]);
    expect(page.edges).toHaveLength(1);
    const changes = run(page, [dev('CORE', '192.0.2.1', [], { uptimeSeconds: 1 }), dev('ACC', '192.0.2.2', [], { uptimeSeconds: 1 })]);
    const gone = changes.filter((c) => c.kind === 'removed' && c.subject === 'link');
    expect(gone.map((c) => [c.title, c.accept])).toEqual([['CORE Gi1/0/1 – ACC Gi0/1', false]]);
    // Still reported: nothing offered.
    expect(run(page, [dev('CORE', '192.0.2.1', [nb('ACC', 'Gi1/0/1', 'Gi0/1', '192.0.2.2')], { uptimeSeconds: 1 }), dev('ACC', '192.0.2.2', [], { uptimeSeconds: 1 })])
      .filter((c) => c.kind === 'removed')).toEqual([]);
  });

  it('proposes, unticked, re-cabling a host seen on a different port', () => {
    const host = (port: string) => ({ mac: '0000.5e00.5301', port, address: '192.0.2.50', vendor: null, hostname: 'DESK-12', class: null, portPopulation: 1 });
    const sw = dev('ACC', '192.0.2.2', [], { attached: [host('Gi0/3')] });
    const topo = buildTopology({ devices: [sw], notVisited: [] }, 'p', { attached: [{ device: host('Gi0/3'), host: 'ACC' }] });
    const page = applyChanges({ nodes: [], edges: [] }, reconcile({ page: { nodes: [], edges: [] }, topo, devices: [sw], inScope: inside }));
    expect(page.edges).toHaveLength(1);

    const moved = dev('ACC', '192.0.2.2', [], { attached: [host('Gi0/7')] });
    const changes = run(page, [moved], [{ device: host('Gi0/7'), host: 'ACC' }]);
    const move = changes.find((c) => c.kind === 'moved')!;
    expect([move.title, move.accept]).toEqual(['DESK-12 moved from ACC Gi0/3 to ACC Gi0/7', false]);
    expect(changes.some((c) => c.kind === 'added' && c.subject === 'link')).toBe(false);
    const after = applyChanges(page, [move]);
    expect(after.edges).toHaveLength(1);
    expect((after.nodes.find((n) => (n.data as DeviceNodeData).label === 'DESK-12')!.data as DeviceNodeData).switchPort).toBe('ACC Gi0/7');
  });
});

describe('what a run read of a device and what it did not', () => {
  const dataOf = (page: { nodes: TopoNode[] }, label: string) => page.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.data as DeviceNodeData;

  it('a host is not moved by a run that did not read the switch it is drawn on', () => {
    const host = (port: string) => ({ mac: '0000.5e00.5301', port, address: '192.0.2.50', vendor: null, hostname: 'DESK-12', class: null, portPopulation: 1 });
    const cable = (over: Partial<CrawledDevice>, core: Partial<CrawledDevice> = {}) => [
      dev('ACC', '192.0.2.2', [nb('CORE', 'Gi0/24', 'Gi1/0/1', '192.0.2.1')], over),
      dev('CORE', '192.0.2.1', [nb('ACC', 'Gi1/0/1', 'Gi0/24', '192.0.2.2')], core),
    ];
    const drawn = cable({ attached: [host('Gi0/3')] });
    const topo = buildTopology({ devices: drawn, notVisited: [] }, 'p', { attached: [{ device: host('Gi0/3'), host: 'ACC' }] });
    const page = applyChanges({ nodes: [], edges: [] }, reconcile({ page: { nodes: [], edges: [] }, topo, devices: drawn, inScope: inside }));
    // Seen alone on another switch's port by a run that got no further.
    const elsewhere = [{ device: host('Gi1/0/7'), host: 'CORE' }];
    const cut = run(page, cable({ incomplete: { reason: 'stopped', notRead: ['MAC table'] } }, { attached: [host('Gi1/0/7')] }), elsewhere);
    expect(cut.filter((c) => c.kind === 'moved' || c.kind === 'added')).toEqual([]);
    expect(dataOf(applyChanges(page, cut.filter((c) => c.accept)), 'DESK-12').switchPort).toBe('ACC Gi0/3');
    // Its switch read in full and no longer holding it: it has moved.
    const read = run(page, cable({}, { attached: [host('Gi1/0/7')] }), elsewhere);
    expect(read.filter((c) => c.kind === 'moved').map((c) => c.title)).toEqual(['DESK-12 moved from ACC Gi0/3 to CORE Gi1/0/7']);
  });

  it('what a login read is not replaced by what a neighbour says, and what was only said is by a login', () => {
    const words = (over: Partial<Neighbor>) => ({ ...nb('ACC', 'Gi1/0/1', 'Gi0/1', '192.0.2.77'), platform: 'vendor MODEL-1', serial: null, ...over });
    const page = first([dev('CORE', '192.0.2.1', [words({ addresses: [{ ip: '192.0.2.2', interface: null, isManagement: true }] })]), dev('ACC', '192.0.2.2', [], { platform: 'MODEL-1', version: '1.0' })]);
    const before = dataOf(page, 'ACC');
    const seen = run(page, [dev('CORE', '192.0.2.1', [words({})])]);
    expect(seen.filter((c) => c.title === 'ACC')).toEqual([]);
    const after = dataOf(applyChanges(page, seen.filter((c) => c.accept)), 'ACC');
    expect([after.model, after.addresses, after.discoveredVia, after.evidence]).toEqual([before.model, before.addresses, 'Logged in', before.evidence]);
    // Known only by a neighbour's words, it is corrected by a login.
    const heard = first([dev('CORE', '192.0.2.1', [words({ addresses: [{ ip: '192.0.2.2', interface: null, isManagement: true }] })])]);
    const all = applyChanges(heard, run(heard, [dev('CORE', '192.0.2.1'), dev('ACC', '192.0.2.2', [], { platform: 'MODEL-1' })]));
    expect(dataOf(all, 'ACC').model).toBe('MODEL-1');
  });

  it('the main address of a drawn device does not change without a line that says so', () => {
    const at = (address: string, ips: string[]) => dev('CORE', address, [], { addresses: ips.map((ip) => ({ ip, interface: null, isManagement: ip === address })) });
    const page = first([at('192.0.2.1', ['192.0.2.1', '198.51.100.1'])]);
    const main = (p: { nodes: TopoNode[] }) => dataOf(p, 'CORE').addresses!.filter((a) => a.isPrimary).map((a) => a.address);
    // The run would use another of its own addresses: offered, unticked.
    const other = run(page, [at('198.51.100.1', ['198.51.100.1', '192.0.2.1'])]);
    const offer = other.find((c) => c.aside === 'mainAddress')!;
    expect([offer.title, offer.accept, offer.at]).toEqual(['CORE: 198.51.100.1 as its main address', false, { nodeId: page.nodes[0]!.id }]);
    expect(main(applyChanges(page, other.filter((c) => c.accept)))).toEqual(['192.0.2.1']);
    expect(main(applyChanges(page, other))).toEqual(['198.51.100.1']);
    // Renumbered: the old one is not on it any more, and its line says so.
    const moved = run(page, [at('192.0.2.30', ['192.0.2.30'])]);
    expect(moved.find((c) => c.title === 'CORE')!.details).toContain('Main address, which checks and logins use: 192.0.2.1 → 192.0.2.30. The old one is not among the addresses this run read on it');
    expect(main(applyChanges(page, moved))).toEqual(['192.0.2.30']);
    // Cut before its addresses were read: nothing says the old one is gone.
    const cut = run(page, [{ ...at('198.51.100.1', ['198.51.100.1']), incomplete: { reason: 'stopped', notRead: ['addresses'] } }]);
    expect(main(applyChanges(page, cut.filter((c) => c.accept)))).toEqual(['192.0.2.1']);
  });

  it('a device that refused the login keeps what an earlier run read of it, and a new one is drawn as not read', () => {
    const refused = { reachedBy: 'reported' as const, refused: 'enable' as const, class: 'unknown' as const };
    const page = first([dev('FW', '192.0.2.9', [], { class: 'firewall', platform: 'MODEL-F', uptimeSeconds: 60 })]);
    expect(run(page, [dev('FW', '192.0.2.9', [], refused)])).toEqual([]);
    const fresh = first([dev('FW', '192.0.2.9', [], { ...refused, vendor: 'Example' })]);
    const d = dataOf(fresh, 'FW');
    expect([d.model, d.vendor, d.inventory, d.discoveredVia]).toEqual([undefined, undefined, undefined, 'Answered, and refused the enable password']);
  });
});

describe('the location a device reports', () => {
  const rackOf = (page: { nodes: TopoNode[] }, label: string) => (page.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.data as DeviceNodeData).rack;

  it('is offered, unticked, as the rack of a new device, and set only when ticked', () => {
    const devices = [dev('CORE', '192.0.2.1', [], { reachedBy: 'snmp', location: ' Lab row 2 rack B ' }), dev('EDGE', '192.0.2.3', [], { hops: 1 })];
    const topo = buildTopology({ devices, notVisited: [] }, 'p');
    const changes = reconcile({ page: { nodes: [], edges: [] }, topo, devices, inScope: inside });
    const offered = changes.filter((c) => c.id.startsWith('location:'));
    expect(offered.map((c) => [c.kind, c.title, c.accept])).toEqual([['changed', 'CORE: its location as its rack', false]]);
    expect(offered[0]!.details).toEqual(['The device says it is at “Lab row 2 rack B” (SNMP sysLocation, as typed on it). Ticked, that becomes its rack, which Build racks from devices builds racks from.']);
    // The device is drawn either way; its rack is set only where the row is ticked.
    const asOffered = applyChanges({ nodes: [], edges: [] }, changes.filter((c) => c.accept));
    expect(asOffered.nodes).toHaveLength(2);
    expect(rackOf(asOffered, 'CORE')).toBeUndefined();
    const ticked = applyChanges({ nodes: [], edges: [] }, changes);
    expect(rackOf(ticked, 'CORE')).toBe('Lab row 2 rack B');
    expect(rackOf(ticked, 'EDGE')).toBeUndefined();
  });

  it('is offered for a device already drawn, beside its other changes, and not again once its rack says the same', () => {
    const page = first([dev('CORE', '192.0.2.1', [], { platform: 'C9300-24T' })]);
    const again = [dev('CORE', '192.0.2.1', [], { platform: 'C9300-48P', location: 'Lab row 2 rack B' })];
    const changes = run(page, again);
    expect(changes.map((c) => [c.id.split(':')[0], c.accept])).toEqual([['change', true], ['location', false]]);
    // Both ticked, both land: one patch does not replace the other.
    const both = applyChanges(page, changes);
    const data = both.nodes[0]!.data as DeviceNodeData;
    expect([data.model, data.rack]).toEqual(['C9300-48P', 'Lab row 2 rack B']);
    // Its rack already says so: nothing to offer.
    expect(run(both, again).filter((c) => c.id.startsWith('location:'))).toEqual([]);
    // A rack someone typed is shown as what it would replace.
    const typed = { ...both, nodes: both.nodes.map((n) => ({ ...n, data: { ...n.data, rack: 'R12' } }) as TopoNode) };
    const replacing = run(typed, again).find((c) => c.id.startsWith('location:'))!;
    expect([replacing.accept, replacing.details[1]]).toEqual([false, 'Rack: R12 → Lab row 2 rack B']);
    // Racks are named without regard to case: the same name in other
    // capitals is the same rack, and nothing is offered.
    const lower = { ...both, nodes: both.nodes.map((n) => ({ ...n, data: { ...n.data, rack: 'lab ROW 2 rack b' } }) as TopoNode) };
    expect(run(lower, again).filter((c) => c.id.startsWith('location:'))).toEqual([]);
    // A device that says nothing about where it is is offered nothing.
    expect(run(page, [dev('CORE', '192.0.2.1', [], { platform: 'C9300-48P' })]).filter((c) => c.id.startsWith('location:'))).toEqual([]);
  });

  it('is offered once for a device two crawled entries resolve to', () => {
    const page = first([dev('CORE', '192.0.2.1', [])]);
    const devices = [dev('CORE', '192.0.2.1', [], { location: 'Lab rack 1' })];
    const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges });
    const twice = { ...topo, locations: [...topo.locations, ...topo.locations] };
    const offered = reconcile({ page, topo: twice, devices, inScope: inside }).filter((c) => c.id.startsWith('location:'));
    expect(offered.map((c) => c.id)).toEqual([`location:${page.nodes[0]!.id}`]);
  });
});

describe('what a link added by a crawl is said to be', () => {
  const managed: Neighbor = { ...nb('FSW-1', '', '', '192.0.2.8'), localInterface: null, remoteInterface: null, discoveredBy: 'fortiLink' };
  const wayOut: Neighbor = { ...nb('203.0.113.1', 'wan1', '', '203.0.113.1'), remoteInterface: null, class: 'router', discoveredBy: 'defaultRoute' };

  it('a cable only where it is one', () => {
    // Every device is on the page already, so each link is offered by itself.
    const bare = [dev('FW1', '192.0.2.1', [], { class: 'firewall' }), dev('FSW-1', '192.0.2.8'), dev('SW1', '192.0.2.7'), dev('203.0.113.1', '203.0.113.1')];
    const page = first(bare);
    const devices = [
      dev('FW1', '192.0.2.1', [nb('SW1', 'internal1', 'Gi0/1', '192.0.2.7'), wayOut], { class: 'firewall', managed: [managed] }),
      dev('FSW-1', '192.0.2.8', [], { hops: 1 }),
      dev('SW1', '192.0.2.7', [], { hops: 1 }),
    ];
    const links = run(page, devices).filter((c) => c.subject === 'link');
    expect(links.map((c) => [c.title, c.details])).toEqual([
      ['FW1 internal1 – SW1 Gi0/1', ['A cable']],
      ['FW1 wan1 – 203.0.113.1', ['The way out: the next hop of a default route, not a cable a protocol showed']],
      ['FW1 – FSW-1', ['Managed over the network; no cable between the two is known']],
    ]);
  });

  it('says who manages a device already drawn', () => {
    const page = first([dev('FW1', '192.0.2.1', [], { class: 'firewall' }), dev('FSW-1', '192.0.2.8')]);
    const changes = run(page, [dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }), dev('FSW-1', '192.0.2.8', [], { hops: 1 })]);
    const fsw = changes.find((c) => c.kind === 'changed' && c.title === 'FSW-1');
    expect(fsw?.details).toContain('Managed by: FW1');
  });

  it('offers a management line for removal once a cable between the two is known, and never a managed device as not found', () => {
    const page = first([dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }), dev('FSW-1', '192.0.2.8', [], { hops: 1 })]);
    expect(page.edges.map((e) => (e.data as { relation?: string }).relation)).toEqual(['managed']);
    // The switch now says which of its ports the firewall is on.
    const cabled = [
      dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }),
      dev('FSW-1', '192.0.2.8', [nb('FW1', 'port24', 'internal5', '192.0.2.1')], { hops: 1 }),
    ];
    const changes = run(page, cabled);
    const removal = changes.filter((c) => c.kind === 'removed');
    expect(removal.map((c) => [c.subject, c.title, c.accept, c.removeEdgeIds])).toEqual([['link', 'FW1 – FSW-1', false, [page.edges[0]!.id]]]);
    expect(removal[0]!.details).toEqual(['A cable to the managed device is known now, so the page shows how it joins the network; who manages it stays on its Status tab']);
    // Unchanged, nothing is offered but the two devices' new readings.
    expect(beyondReadings(run(page, [dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }), dev('FSW-1', '192.0.2.8', [], { hops: 1 })]))).toEqual([]);
  });

  it('offers a management line for removal once the managed device has a cable to anything', () => {
    const page = first([dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }), dev('FSW-1', '192.0.2.8', [], { hops: 1 }), dev('SW1', '192.0.2.7', [], { hops: 1 })]);
    expect(page.edges.map((e) => (e.data as { relation?: string }).relation)).toEqual(['managed']);
    // Another switch now hears the managed one on a port: the firewall still
    // names no port for it, and the page shows how it joins the network.
    const changes = run(page, [
      dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }),
      dev('FSW-1', '192.0.2.8', [], { hops: 1 }),
      dev('SW1', '192.0.2.7', [nb('FSW-1', 'Gi0/3', 'port23', '192.0.2.8')], { hops: 1 }),
    ]);
    const removal = changes.filter((c) => c.kind === 'removed');
    expect(removal.map((c) => [c.subject, c.title, c.accept, c.removeEdgeIds])).toEqual([['link', 'FW1 – FSW-1', false, [page.edges[0]!.id]]]);
    expect(removal[0]!.details).toEqual(['A cable to the managed device is known now, so the page shows how it joins the network; who manages it stays on its Status tab']);
  });
});

describe('what the report above the review is told by the same comparison', () => {
  const idOf = (page: { nodes: TopoNode[] }, label: string) => page.nodes.find((n) => (n.data as DeviceNodeData).label === label)!.id;

  it('names the drawn device a change is about, and marks one whose tables were only read again', () => {
    const page = first([dev('CORE', '192.0.2.1', [], { platform: 'C9300-24T' })]);
    const core = idOf(page, 'CORE');
    const differs = run(page, [dev('CORE', '192.0.2.1', [], { platform: 'C9300-48P', uptimeSeconds: 60 })]);
    expect(differs.map((c) => [c.kind, c.aside, c.at])).toEqual([['changed', undefined, { nodeId: core }]]);
    // Read again and nothing else: still a row of the review, ticked, and no finding.
    const again = run(page, [dev('CORE', '192.0.2.1', [], { platform: 'C9300-24T', uptimeSeconds: 60 })]);
    expect(again.map((c) => [c.kind, c.details, c.aside, c.accept, c.at])).toEqual([
      ['changed', ['Uptime read again'], 'reread', true, { nodeId: core }],
    ]);
  });

  it('does not offer a device the tables it already holds from this same reading', () => {
    const route = { family: 4 as const, prefix: '198.51.100.0/24', protocol: 'S', nextHops: ['192.0.2.254'] };
    const devices = [dev('CORE', '192.0.2.1', [], { routes: [route] as CrawledDevice['routes'] })];
    // One result was read at one time, however often it is compared with the page.
    const compare = (page: { nodes: TopoNode[]; edges: TopoEdge[] }, at: number) =>
      reconcile({ page, topo: buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt: at }), devices, inScope: inside });
    const read = 1_767_225_600_000;
    const page = applyChanges({ nodes: [], edges: [] }, compare({ nodes: [], edges: [] }, read));
    // Applied, the same result has nothing left to offer: not its own tables again.
    expect(compare(page, read)).toEqual([]);
    // A later reading of the same tables is a newer one, and is offered.
    expect(compare(page, read + 60_000).map((c) => [c.kind, c.aside, c.details])).toEqual([['changed', 'reread', ['Routes read again']]]);
  });

  it('says which tables were read again, and claims none the run did not bring', () => {
    const page = first([dev('CORE', '192.0.2.1')]);
    const port = { port: 'Gi0/1', description: '', status: 'connected', vlan: '1', duplex: '', speed: '', media: '' };
    const route = { family: 4 as const, prefix: '198.51.100.0/24', protocol: 'S', nextHops: ['192.0.2.254'] };
    const stp = { instance: 'VLAN0001', protocol: 'rstp', vlan: 1, rootBridge: '', rootPriority: 32769, bridgeAddress: '0000.0000.0001', isRoot: true, rootPort: '', ports: [] };
    const said = (over: Partial<CrawledDevice>) => run(page, [dev('CORE', '192.0.2.1', [], over)]).flatMap((c) => c.details);
    expect(said({ routes: [route] as CrawledDevice['routes'] })).toEqual(['Routes read again']);
    expect(said({ ports: [port] as CrawledDevice['ports'], vlans: [{ id: 10, name: 'users' }] as CrawledDevice['vlans'] })).toEqual(['Ports and VLANs read again']);
    expect(said({ uptimeSeconds: 60 })).toEqual(['Uptime read again']);
    expect(said({
      ports: [port] as CrawledDevice['ports'], vlans: [{ id: 10, name: 'users' }] as CrawledDevice['vlans'],
      routes: [route] as CrawledDevice['routes'], spanningTree: [stp] as CrawledDevice['spanningTree'],
    })).toEqual(['Ports, VLANs, routes and spanning tree read again']);
  });

  it('says which tables a reading left as an earlier run read them, in the one line of a device only read again', () => {
    const port = { port: 'Gi0/1', description: '', status: 'connected', vlan: '1', duplex: '', speed: '', media: '' };
    const route = { family: 4 as const, prefix: '198.51.100.0/24', protocol: 'S', nextHops: ['192.0.2.254'] };
    const page = first([dev('CORE', '192.0.2.1', [], { ports: [port] as CrawledDevice['ports'], vlans: [{ id: 10, name: 'users' }] as CrawledDevice['vlans'] })]);
    // A whole reading that holds only routes: the ports and VLANs are not
    // said to have been read again, and are not taken off the device.
    const changes = run(page, [dev('CORE', '192.0.2.1', [], { routes: [route] as CrawledDevice['routes'] })]);
    expect(changes.map((c) => [c.kind, c.aside, c.details])).toEqual([
      ['changed', 'reread', ['Routes read again; ports and VLANs kept as an earlier run read them']],
    ]);
    const after = applyChanges(page, changes).nodes[0]!.data as DeviceNodeData;
    expect(after.inventory?.ports).toHaveLength(1);
    expect(after.inventory?.vlans).toHaveLength(1);
    expect(after.inventory?.routes).toHaveLength(1);
  });

  it('names nothing drawn for a device the crawl would add', () => {
    const devices = [dev('CORE', '192.0.2.1')];
    const changes = reconcile({ page: { nodes: [], edges: [] }, topo: buildTopology({ devices, notVisited: [] }, 'p'), devices, inScope: inside });
    expect(changes.map((c) => [c.kind, c.at, c.aside, c.reportOnly])).toEqual([['added', undefined, undefined, undefined]]);
  });

  it('names the device a removal is about', () => {
    const page = first([dev('CORE', '192.0.2.1', [toGone]), dev('GONE', '192.0.2.9')]);
    const removal = run(page, [dev('CORE', '192.0.2.1')]).filter((c) => c.kind === 'removed');
    expect(removal.map((c) => [c.at, c.aside, c.reportOnly])).toEqual([[{ nodeId: idOf(page, 'GONE') }, undefined, undefined]]);
  });

  it('marks where a device says it is as an offer, and names the device only where it is drawn', () => {
    const fresh = [dev('CORE', '192.0.2.1', [], { reachedBy: 'snmp', location: 'Lab row 2 rack B' })];
    const offered = reconcile({ page: { nodes: [], edges: [] }, topo: buildTopology({ devices: fresh, notVisited: [] }, 'p'), devices: fresh, inScope: inside })
      .filter((c) => c.id.startsWith('location:'));
    expect(offered.map((c) => [c.aside, c.at])).toEqual([['location', undefined]]);
    const page = first([dev('CORE', '192.0.2.1')]);
    const drawn = run(page, [dev('CORE', '192.0.2.1', [], { location: 'Lab row 2 rack B' })]).filter((c) => c.id.startsWith('location:'));
    expect(drawn.map((c) => [c.aside, c.at])).toEqual([['location', { nodeId: idOf(page, 'CORE') }]]);
  });

  it('marks a management line offered for removal as an offer, about that line', () => {
    const managed: Neighbor = { ...nb('FSW-1', '', '', '192.0.2.8'), localInterface: null, remoteInterface: null, discoveredBy: 'fortiLink' };
    const page = first([dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }), dev('FSW-1', '192.0.2.8', [], { hops: 1 })]);
    const removal = run(page, [
      dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }),
      dev('FSW-1', '192.0.2.8', [nb('FW1', 'port24', 'internal5', '192.0.2.1')], { hops: 1 }),
    ]).filter((c) => c.kind === 'removed');
    expect(removal.map((c) => [c.aside, c.at])).toEqual([['managedLine', { edgeId: page.edges[0]!.id }]]);
  });

  it('with no subnet limit tells of a crawled device not found only where it is asked to, and proposes nothing', () => {
    const page = first([dev('CORE', '192.0.2.1', [toGone]), dev('GONE', '192.0.2.9')]);
    const gone = idOf(page, 'GONE');
    const devices = [dev('CORE', '192.0.2.1')];
    const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt: (clock += 1000) });
    expect(reconcile({ page, topo, devices, inScope: null }).filter((c) => c.kind === 'removed')).toEqual([]);
    const told = reconcile({ page, topo, devices, inScope: null, tellNotFound: true }).filter((c) => c.kind === 'removed');
    expect(told.map((c) => [c.subject, c.title, c.accept, c.reportOnly, c.at, c.removeNodeIds, c.removeEdgeIds])).toEqual([
      ['device', 'GONE was not found', false, true, { nodeId: gone }, undefined, undefined],
    ]);
    expect(told[0]!.details).toEqual(['Nothing reported 192.0.2.9. The run had no subnet limit, so there is no telling whether it was meant to reach it, and the review does not offer to remove it']);
    // Applied by mistake, it takes nothing away.
    expect(applyChanges(page, told).nodes).toHaveLength(2);
    // Inside a limit the same device is a proposal, whether or not the report asks.
    const offered = reconcile({ page, topo, devices, inScope: inside, tellNotFound: true }).filter((c) => c.kind === 'removed');
    expect(offered.map((c) => [c.id, c.reportOnly, c.removeNodeIds])).toEqual([[`remove:${gone}`, undefined, [gone]]]);
  });

  it('with no subnet limit tells of a discovered link both ends stopped reporting, and does not offer to remove it', () => {
    const page = first([dev('CORE', '192.0.2.1', [nb('ACC', 'Gi1/0/1', 'Gi0/1', '192.0.2.2')]), dev('ACC', '192.0.2.2', [], { hops: 1 })]);
    const devices = [dev('CORE', '192.0.2.1', [], { uptimeSeconds: 1 }), dev('ACC', '192.0.2.2', [], { uptimeSeconds: 1 })];
    const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt: (clock += 1000) });
    expect(reconcile({ page, topo, devices, inScope: null }).filter((c) => c.kind === 'removed')).toEqual([]);
    const told = reconcile({ page, topo, devices, inScope: null, tellNotFound: true }).filter((c) => c.kind === 'removed');
    expect(told.map((c) => [c.subject, c.title, c.accept, c.reportOnly, c.at, c.removeEdgeIds])).toEqual([
      ['link', 'CORE Gi1/0/1 – ACC Gi0/1', false, true, { edgeId: page.edges[0]!.id }, undefined],
    ]);
    expect(applyChanges(page, told).edges).toHaveLength(1);
    // Inside a limit it is the proposal it always was, about the same link.
    const offered = reconcile({ page, topo, devices, inScope: inside, tellNotFound: true }).filter((c) => c.kind === 'removed');
    expect(offered.map((c) => [c.reportOnly, c.at, c.removeEdgeIds])).toEqual([[undefined, { edgeId: page.edges[0]!.id }, [page.edges[0]!.id]]]);
  });
});

describe('a host that moved between devices nobody logs in to', () => {
  const ap = (name: string, address: string): Neighbor => ({ ...nb(name, '', '', address), localInterface: null, remoteInterface: null, class: 'access-point', discoveredBy: 'controller' });
  const managed = [ap('AP-1', '192.0.2.31'), ap('AP-2', '192.0.2.32')];
  const client = (accessPoint: string) => ({ mac: '025e.0000.6005', port: 'staff', address: '192.0.2.150', vendor: null, hostname: 'laptop-1', class: null, portPopulation: 0, portKind: 'ssid' as const, accessPoint });
  const controller = (accessPoint: string, over: Partial<CrawledDevice> = {}) => dev('WLC', '192.0.2.5', [], { class: 'wireless-controller', managed, attached: [client(accessPoint)], ...over });
  const compare = (page: { nodes: TopoNode[]; edges: TopoEdge[] }, wlc: CrawledDevice, accessPoint: string) => run(page, [wlc], [{ device: client(accessPoint), host: 'WLC' }]);
  const empty = { nodes: [], edges: [] };
  const page = applyChanges(empty, compare(empty, controller('AP-1'), 'AP-1'));

  it('is offered as moved on the word of the controller that lists it', () => {
    const drawn = page.nodes.map((n) => n.data as DeviceNodeData).find((d) => d.label === 'laptop-1')!;
    expect(drawn.switchPort).toBe('AP-1');
    const moves = compare(page, controller('AP-2'), 'AP-2').filter((c) => c.kind === 'moved');
    expect(moves.map((c) => [c.title, c.accept])).toEqual([['laptop-1 moved from AP-1 to AP-2', false]]);
    // The controller cut short may not have listed all of its clients.
    const cut = compare(page, controller('AP-2', { incomplete: { reason: 'failed', notRead: ['clients'] } }), 'AP-2');
    expect(cut.filter((c) => c.kind === 'moved')).toEqual([]);
  });
});

describe('what the Dashboard says of a device it manages', () => {
  const said = { source: 'meraki:dashboard', at: 1 } as unknown as NonNullable<CrawledDevice['evidence']>[string];
  const listed = (over: Partial<CrawledDevice>) => dev('MS-1', '192.0.2.5', [], { reachedBy: 'reported', evidence: { hostname: said, platform: said, addresses: said }, ...over });
  const drawn = first([dev('MS-1', '192.0.2.5', [], { reachedBy: 'snmp', version: 'MS 14.1', platform: 'MS120', uptimeSeconds: 60 })]);
  const of = (page: { nodes: TopoNode[] }) => page.nodes[0]!.data as DeviceNodeData;

  it('is current, whatever once read the device: its firmware, its model and the address it is managed on', () => {
    const again = listed({ address: '192.0.2.9', probeTarget: '192.0.2.9', addresses: [{ ip: '192.0.2.9', interface: null, isManagement: true }], version: 'MS 15.2', platform: 'MS120-24' });
    const after = of(applyChanges(drawn, run(drawn, [again]).filter((c) => c.accept)));
    expect([after.osVersion, after.model, after.addresses?.find((a) => a.isPrimary)?.address, after.discoveredVia]).toEqual(['MS 15.2', 'MS120-24', '192.0.2.9', 'SNMP']);
  });

  it('is told from what a neighbour or another controller says, which fills only what is blank', () => {
    const hearsay = dev('MS-1', '192.0.2.5', [], { reachedBy: 'reported', version: 'other', platform: 'a switch' });
    expect(run(drawn, [hearsay]).flatMap((c) => c.details)).toEqual([]);
  });
});

describe('a run opened again after a later one', () => {
  const vlans = (...ids: number[]) => ids.map((id) => ({ id, name: `V${id}`, status: 'active', ports: [] })) as unknown as CrawledDevice['vlans'];
  const at = (page: { nodes: TopoNode[]; edges: TopoEdge[] }, devices: CrawledDevice[], collectedAt: number) =>
    reconcile({ page, topo: buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt }), devices, inScope: inside });
  const [earlier, later] = [1_767_225_600_000, 1_767_312_000_000];

  it('says how a device was, unticked and with both dates, and nothing of what changed', () => {
    const empty = { nodes: [], edges: [] };
    const page = applyChanges(empty, at(empty, [dev('SW', '192.0.2.1', [], { vlans: vlans(10), version: '17.9' })], later));
    const past = at(page, [dev('SW', '192.0.2.1', [], { vlans: vlans(10, 30), version: '17.6' })], earlier);
    expect(past.map((c) => [c.accept, c.aside])).toEqual([[false, 'older']]);
    expect(past[0]!.details[0]).toMatch(/^An earlier reading, of .+: the diagram holds one of .+\. Ticked, the earlier one replaces it$/);
    expect(past[0]!.details.join(' ')).not.toMatch(/VLAN new|VLAN gone/);
    // The very run it was drawn from, opened again, has nothing to say.
    expect(at(page, [dev('SW', '192.0.2.1', [], { vlans: vlans(10), version: '17.9' })], later)).toEqual([]);
    // Nor is anything gone, moved or new on its word: SW-9 was added since, and the cable to SW-5 pulled.
    const now = applyChanges(empty, at(empty, [dev('SW', '192.0.2.1', [toGone]), dev('GONE', '192.0.2.9'), dev('SW-5', '192.0.2.5')], later));
    const then = at(now, [dev('SW', '192.0.2.1', [nb('SW-5', 'Gi1/0/5', 'Gi0/1', '192.0.2.5')]), dev('SW-5', '192.0.2.5')], earlier);
    expect(then.filter((c) => c.kind === 'removed')).toEqual([]);
    expect(then.filter((c) => c.subject === 'link').map((c) => [c.title, c.accept, c.aside])).toEqual([['SW Gi1/0/5 – SW-5 Gi0/1', false, 'older']]);
    // Read in part by the earlier run, it is not marked so for the later one's reading.
    const cut = at(page, [dev('SW', '192.0.2.1', [], { incomplete: { reason: 'stopped', notRead: ['VLANs'] } })], earlier);
    expect(cut.filter((c) => c.accept)).toEqual([]);
  });
});
