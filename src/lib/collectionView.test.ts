import { describe, expect, it } from 'vitest';

import type { CrawledDevice, Neighbor, TopologyBuilt } from './ipc';
import { kindOf, strokeFor } from './linkStyle';
import { linkStyleDefaults } from './linkDefaults';
import type { TopoEdge } from '../state/store';
import { runDiagram } from './reportData';
import { resultRows } from './crawlRun';
import { readText } from './sourceText.fixture';
import { buildTopology } from './topology';
import type { DeviceNodeData, LinkData } from '../types/domain';

/**
 * One small network read by both engines: a firewall cabled to a switch
 * over LLDP, with a default route to a public next hop its ARP table has
 * on `wan1`, a switch it manages over FortiLink and an access point only
 * its controller lists, neither with a port named.
 */

// The collection's view of it, as the topology builder writes it for the
// review. Invented names, documentation addresses.
const collected = JSON.parse(readText(new URL('./fixtures/collection-view.json', import.meta.url))) as TopologyBuilt;

// The classic crawl's result for the same network, in the shapes the
// crawler gives: the way out with the address as its only name and the
// MAC as the ARP table wrote it, a managed switch known by the serial its
// controller lists and no address, the same access point.
const neighbor = (name: string, over: Partial<Neighbor>): Neighbor => ({
  deviceId: name, shortName: name, addresses: [], localInterface: null, remoteInterface: null, platform: null, serial: null,
  capabilities: [], version: null, class: 'switch', discoveredBy: 'lldp', chassisId: null, vendor: null, ...over,
});
const device = (hostname: string, address: string, over: Partial<CrawledDevice>): CrawledDevice => ({
  hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address, class: 'switch',
  platform: null, serial: null, version: null, neighbors: [], hops: 0, reachedBy: 'ssh', attached: [], ...over,
});
const wayOut = neighbor('203.0.113.1', {
  addresses: [{ ip: '203.0.113.1', interface: null, isManagement: false }], localInterface: 'wan1', class: 'router',
  discoveredBy: 'defaultRoute', chassisId: '02:5e:00:00:99:01',
});
const fortiSwitch = neighbor('FSWFAKE0000001', { discoveredBy: 'fortiLink', platform: 'FortiSwitch' });
const accessPoint = neighbor('AP-EAST', {
  addresses: [{ ip: '192.0.2.51', interface: null, isManagement: true }], class: 'access-point', discoveredBy: 'controller', chassisId: '02:5e:00:00:c5:10',
});
const crawled = {
  devices: [
    device('FW-A', '192.0.2.1', {
      class: 'firewall', platform: 'FortiGate-40F', serial: 'FAKEFW000001', defaultNextHop: '203.0.113.1',
      neighbors: [neighbor('SW-C', { addresses: [{ ip: '192.0.2.7', interface: null, isManagement: true }], localInterface: 'lan2', remoteInterface: 'Gi0/1' }), wayOut],
      managed: [fortiSwitch, accessPoint],
    }),
    device('SW-C', '192.0.2.7', {
      hops: 1, serial: 'FAKE0000C01',
      neighbors: [neighbor('FW-A', { addresses: [{ ip: '192.0.2.1', interface: null, isManagement: true }], localInterface: 'Gi0/1', remoteInterface: 'lan2', class: 'firewall', platform: 'FortiGate-40F' })],
    }),
  ],
  notVisited: [accessPoint, fortiSwitch, { ...wayOut, localInterface: null }],
};

type Built = ReturnType<typeof buildTopology>;
const data = (n: Built['nodes'][number]) => n.data as DeviceNodeData;

/** How each device is drawn: what a person sees of it on the page. */
const nodeLook = (t: Pick<Built, 'nodes'>) =>
  Object.fromEntries(
    t.nodes.map((n) => {
      const d = data(n as Built['nodes'][number]);
      return [d.label, { type: n.type, glyph: d.deviceType, role: d.role ?? null, tags: d.tags, via: d.discoveredVia ?? null, managedBy: d.managedBy ?? null }];
    }),
  );

/** How each link is drawn, by the names at its ends. */
const linkLook = (t: Pick<Built, 'nodes' | 'edges'>) => {
  const label = new Map(t.nodes.map((n) => [n.id, data(n as Built['nodes'][number]).label]));
  return t.edges
    .map((e) => {
      const d = e.data as Partial<LinkData>;
      return {
        from: label.get(e.source), to: label.get(e.target), label: d.label ?? '', fromPort: d.sourcePortLabel ?? '', toPort: d.targetPortLabel ?? '',
        relation: d.relation ?? null, linkKind: d.linkKind ?? null, cableType: d.cableType ?? null, lineStyle: d.lineStyle ?? null,
        direction: d.direction ?? null, kind: kindOf(d), stroke: strokeFor(d, 'unknown'), notes: d.notes ?? '',
      };
    })
    .sort((a, b) => `${a.from}>${a.to}`.localeCompare(`${b.from}>${b.to}`));
};

describe('a collection handed to the review draws what a crawl of the same network draws', () => {
  const fromCollection = buildTopology({ devices: collected.devices, notVisited: collected.notVisited }, 'p');
  const fromCrawl = buildTopology(crawled, 'p');

  it('carries the way out and the managed devices as a crawl does', () => {
    const fw = collected.devices.find((d) => d.hostname === 'FW-A')!;
    expect(fw.neighbors.find((n) => n.discoveredBy === 'defaultRoute')).toMatchObject({ shortName: '203.0.113.1', localInterface: 'wan1', remoteInterface: null, class: 'router' });
    expect((fw.managed ?? []).map((n) => [n.shortName, n.discoveredBy, n.localInterface, n.remoteInterface])).toEqual([
      ['FSWFAKE0000001', 'fortiLink', null, null],
      ['AP-EAST', 'controller', null, null],
    ]);
  });

  it('draws the same devices with the same look', () => {
    expect(nodeLook(fromCollection)).toEqual(nodeLook(fromCrawl));
    // And that look is the way out's and a managed device's, not a router's on a cable.
    const look = nodeLook(fromCollection);
    expect(look['203.0.113.1']).toMatchObject({ glyph: 'internet', role: 'Way out', via: 'Named by a default route', managedBy: null });
    expect(look['FSWFAKE0000001']).toMatchObject({ type: 'device', managedBy: 'FW-A' });
    expect(look['AP-EAST']).toMatchObject({ glyph: 'access-point', managedBy: 'FW-A' });
  });

  it('draws the same links with the same look and the same labels', () => {
    expect(linkLook(fromCollection)).toEqual(linkLook(fromCrawl));
    const links = linkLook(fromCollection);
    expect(links.find((l) => l.to === '203.0.113.1')).toMatchObject({ from: 'FW-A', fromPort: 'wan1', toPort: '', relation: 'wayOut', cableType: 'wan', direction: 'forward', kind: 'transit' });
    for (const name of ['FSWFAKE0000001', 'AP-EAST']) {
      expect(links.find((l) => l.to === name || l.from === name)).toMatchObject({ label: 'Managed', relation: 'managed', linkKind: 'management', lineStyle: 'dashed', fromPort: '', toPort: '' });
    }
    // One cable, and it is the one LLDP named.
    expect(links.filter((l) => l.relation === null)).toHaveLength(1);
    expect(links.find((l) => l.relation === null)).toMatchObject({ from: 'SW-C', fromPort: 'Gi0/1', to: 'FW-A', toPort: 'lan2' });
  });

  it('puts the way out above the device whose route names it, under both engines', () => {
    for (const t of [fromCollection, fromCrawl]) {
      const y = (label: string) => t.nodes.find((n) => data(n).label === label)!.position.y;
      expect(y('203.0.113.1')).toBeLessThan(y('FW-A'));
    }
  });

  it('lists the same rows for review, the way out named as one and nothing but the collected devices ticked', () => {
    const rows = (r: { devices: CrawledDevice[]; notVisited: Neighbor[] }) =>
      resultRows(r, new Set()).map((x) => [x.name, x.klass, x.via, x.picked]).sort();
    expect(rows(collected)).toEqual(rows(crawled));
    expect(rows(collected)).toContainEqual(['203.0.113.1', 'router', 'route', false]);
  });

  it('draws an as-built diagram of the run the same way', () => {
    const diagram = runDiagram(collected, 'p');
    expect(nodeLook(diagram)).toEqual(nodeLook(fromCrawl));
    // Its links in the look of a new page, which the review gives them when
    // it puts them there.
    const drawn = { ...fromCrawl, edges: fromCrawl.edges.map((e) => ({ ...e, data: { ...linkStyleDefaults(undefined), ...e.data } }) as TopoEdge) };
    expect(linkLook(diagram as Pick<Built, 'nodes' | 'edges'>)).toEqual(linkLook(drawn));
  });
});
