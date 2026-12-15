import { describe, expect, it } from 'vitest';

import type { CrawledDevice, Neighbor } from './ipc';
import { applyChanges, reconcile } from './reconcile';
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
const inside = (a: string) => a.startsWith('192.0.2.');
const run = (page: { nodes: TopoNode[]; edges: TopoEdge[] }, devices: CrawledDevice[], attached: { device: CrawledDevice['attached'][number]; host: string }[] = []) => {
  const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, attached });
  return reconcile({ page, topo, devices, inScope: inside });
};
const first = (devices: CrawledDevice[]) => {
  const topo = buildTopology({ devices, notVisited: [] }, 'p');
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

  it('describes only what changed on a device already drawn', () => {
    const page = first([dev('CORE', '192.0.2.1', [], { platform: 'C9300-24T' })]);
    const changes = run(page, [dev('CORE', '192.0.2.1', [], { platform: 'C9300-48P', uptimeSeconds: 60 })]);
    expect(changes.map((c) => [c.kind, c.title])).toEqual([['changed', 'CORE']]);
    expect(changes[0]!.details).toEqual(['Model: C9300-24T → C9300-48P', 'Ports, VLANs, routes and spanning tree read again']);
    expect(run(page, [dev('CORE', '192.0.2.1', [], { platform: 'C9300-24T' })])).toEqual([]);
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
    expect(run(after, [dev('CORE', '192.0.2.1', [], { incomplete: cut, uptimeSeconds: 90 })])).toEqual([]);
    // Read in full again: the note goes, and the review says why.
    const whole = run(after, [dev('CORE', '192.0.2.1', [], { ports: [port('Gi0/1')], uptimeSeconds: 120 })]);
    expect(whole[0]!.details).toEqual(['Ports, VLANs, routes and spanning tree read again', 'Read in full this time']);
    expect((applyChanges(after, whole).nodes[0]!.data as DeviceNodeData).readInPart).toBeUndefined();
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
    const page = first([dev('CORE', '192.0.2.1'), dev('GONE', '192.0.2.9'), dev('FAR', '198.51.100.9')]);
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
    // Unchanged, nothing is offered.
    expect(run(page, [dev('FW1', '192.0.2.1', [], { class: 'firewall', managed: [managed] }), dev('FSW-1', '192.0.2.8', [], { hops: 1 })])).toEqual([]);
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
