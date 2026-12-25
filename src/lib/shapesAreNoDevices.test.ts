/**
 * Every place that lists, counts, finds or names a device, given a page
 * with a section, a cloud and a line of text on it as well. A shape is kept
 * as a node of the device kind, so each of these took one for a device by
 * asking for that kind alone. One page, one table: a list added later is
 * added here.
 */
import { describe, expect, it } from 'vitest';

import { canvasPalette } from '../theme';
import { emptyDocument, type TopoEdge, type TopoNode } from '../state/store';
import { pageState } from '../state/pageWatch';
import { groupKeys, groupChoices } from './baselines';
import { selectionTargets } from './backupTargets';
import { describeSelection } from './bulkEdit';
import { holdersBelow } from './clusters';
import { nameForGroup } from './collapse';
import { nodesForBackupDevices } from './configSearch';
import { connectOffers } from './connectAddresses';
import { drawnAt } from './devicePort';
import { deviceNames } from './investigations';
import { lifecycleVerdicts } from './lifecycle';
import { findOnDiagram } from './onDiagram';
import { overviewColour } from './overview';
import { jumpCandidates } from './sshLaunch';
import { nodeIdsByName } from './diagnosisOverlay';
import { fillDrawnLinks } from './drawnLinks';
import { neighbourRows } from './deviceNeighbours';
import type { Neighbor } from './ipc';
import { groupBySubnet } from './subnetGroups';
import { legendFor } from './tinting';
import { buildTopology, identitiesOfNode, type TopologySource } from './topology';

const at = (address: string) => [{ id: address, label: '', address, isPrimary: true }];
const node = (id: string, label: string, deviceType: string, extra: Record<string, unknown> = {}): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType, tags: [], addresses: [], ...extra } }) as unknown as TopoNode;

const SW1 = node('sw1', 'SW1', 'access-switch', { site: 'HQ', role: 'access', vendor: 'Cisco', addresses: at('192.0.2.10'), tags: ['floor-2'] });
const RTR1 = node('rtr1', 'RTR1', 'router', { site: 'HQ', role: 'edge', vendor: 'Cisco', addresses: at('192.0.2.1'), tags: ['floor-2'] });
// Named and addressed as a device might be: a person may type anything.
const SHAPES = [
  node('zone', 'Server room', 'zone', { site: 'Annexe', role: 'room', vendor: 'Drawn' }),
  node('cloud', 'Provider', 'cloud', { site: 'Annexe', role: 'wan', vendor: 'Drawn', addresses: at('203.0.113.9') }),
  node('text', 'Floor 2', 'text'),
];
const nodes = [...SHAPES, SW1, RTR1];
const edge = (id: string, source: string, target: string): TopoEdge => ({ id, source, target, data: {} }) as unknown as TopoEdge;
const edges = [edge('e1', 'rtr1', 'sw1'), edge('e2', 'rtr1', 'cloud')];
const doc = { ...emptyDocument(), activePageId: 'p1', pages: [{ ...emptyDocument().pages[0]!, id: 'p1', name: 'Core', nodes, edges }] };

const LISTS: Record<string, () => unknown[]> = {
  'the lifecycle table': () => lifecycleVerdicts(doc, [], '2026-01-01').map((v) => v.label).sort(),
  'the names an investigation offers': () => deviceNames(doc.pages).sort(),
  'the addresses the Connect form offers': () => connectOffers(nodes, [], 'recent').map((o) => o.label).sort(),
  'a selection handed to Backups': () => selectionTargets(nodes).map((x) => x.name).sort(),
};

describe('a section, a cloud and a line of text are no devices', () => {
  for (const [what, list] of Object.entries(LISTS)) {
    it(`in ${what}`, () => expect(list()).toEqual(['RTR1', 'SW1']));
  }

  it('in the groups a baseline is made for, or the names a backup is matched by', () => {
    expect(groupChoices(nodes, 'site')).toEqual(['HQ']);
    expect(Object.keys(groupKeys(nodes, ''))).not.toContain('provider');
    expect(nodesForBackupDevices(doc as never, [{ device: 'Provider', address: '203.0.113.9' }])).toEqual({ pageId: null, ids: [], found: 0 });
  });

  it('in the counts: the page watched, what is folded away, what a subnet group leaves out', () => {
    expect(pageState({ doc, session: { state: 'stopped' }, jobs: [], sshSessions: [] } as never).devices).toBe(2);
    expect([...(holdersBelow([...nodes], [edge('a', 'rtr1', 'sw1'), edge('b', 'rtr1', 'cloud'), edge('c', 'sw1', 'text')], 1).get('rtr1') ?? [])]).toEqual(['sw1']);
    expect(groupBySubnet(nodes).ungrouped).toBe(0);
    const sel = describeSelection(nodes);
    expect([sel.deviceCount, sel.shapeCount]).toEqual([2, 3]);
  });

  it('where one is looked for by name or address', () => {
    expect(findOnDiagram(doc.pages, 'p1', { name: 'Provider' })).toBeNull();
    expect(findOnDiagram(doc.pages, 'p1', { address: '203.0.113.9' })).toBeNull();
    expect(findOnDiagram(doc.pages, 'p1', { name: 'SW1' })?.nodeId).toBe('sw1');
    expect(drawnAt(nodes, '203.0.113.9')).toEqual([]);
    expect(jumpCandidates('rtr1', nodes, edges).map((j) => j.label)).toEqual(['SW1']);
  });

  it('where a discovery looks for a device already drawn: a line of text called SW1 is not SW1', () => {
    expect(identitiesOfNode(node('t', 'SW1', 'text'))).toEqual([]);
    expect(identitiesOfNode(SHAPES[1]!)).toEqual([]);
    expect(identitiesOfNode(SW1).length).toBeGreaterThan(0);
  });

  it('where a path or a finding is marked: the switch, not the text or the section of its name drawn before it', () => {
    const text = node('t', 'SW1', 'text');
    const area = node('z', 'SW1', 'zone', { addresses: at('192.0.2.10') });
    expect(nodeIdsByName([text, area, SW1])('SW1')).toEqual(['sw1']);
    expect(nodeIdsByName([text, area, SW1])('192.0.2.10')).toEqual(['sw1']);
    expect(nodeIdsByName([text, area])('SW1')).toEqual([]);
    // A path drawn through a cloud names it as a hop: found, after any device.
    const cloud = node('c', 'SW1', 'cloud');
    expect(nodeIdsByName([cloud])('SW1')).toEqual(['c']);
    expect(nodeIdsByName([cloud, node('d', 'sw1.example.test', 'router')])('SW1')).toEqual(['d']);
  });

  it('where drawn links are filled in: a line of text over a switch does not make its name two devices', () => {
    const heard = { deviceId: 'SW1', shortName: 'SW1', serial: null, addresses: [], localInterface: 'Gi1/0/48', remoteInterface: 'Gi1/0/1', platform: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null } as unknown as Neighbor;
    const got = fillDrawnLinks([node('t', 'SW1', 'text'), SW1, RTR1], [edge('e1', 'rtr1', 'sw1')], [{ nodeId: 'rtr1', neighbors: [heard], ports: [] }], () => 'new');
    expect(got).toMatchObject({ met: 1, unmet: 0, strangers: 0, added: 0 });
    expect(got.edges[0]!.data).toMatchObject({ sourcePortLabel: 'Gi1/0/48', targetPortLabel: 'Gi1/0/1' });
  });

  it('in the colour legend, whose groups are devices', () => {
    expect(legendFor(nodes, 'site', 'light').map((g) => [g.key, g.count])).toEqual([['HQ', 2]]);
    expect(legendFor(nodes, 'role', 'light').map((g) => g.key)).toEqual(['access-switch', 'router']);
  });

  it('in the name of a folded group: the tag its devices share is not lost to a box beside them', () => {
    expect(nameForGroup(nodes)).toBe('floor-2');
  });

  it('in the overview: a section is an outline round its devices, not a block over them', () => {
    const palette = canvasPalette('light');
    expect(overviewColour(SHAPES[0]!, 'unknown', 'light')).toBe('transparent');
    expect(overviewColour(SW1, 'unknown', 'light')).toBe(palette.minimapNode);
  });
});

/**
 * The other way round: a device a discovery drew, whose Device type
 * somebody set to Cloud, as a provider's router is drawn. It holds what was
 * read from it, and is found again rather than drawn a second time.
 */
describe('a discovered device drawn as a shape is still found', () => {
  const crawled = (hostname: string, address: string, neighbors: unknown[] = []) =>
    ({ hostname, address, addresses: [{ ip: address, interface: null }], class: 'router', platform: null, serial: `${hostname}-0001`, version: null, neighbors, hops: 0, reachedBy: 'ssh', attached: [], portChannels: [] }) as never;
  const heard = { deviceId: 'ISP-RTR', shortName: 'ISP-RTR', serial: null, addresses: [{ ip: '203.0.113.1' }], localInterface: 'Gi0/0', remoteInterface: 'Gi0/1', platform: null, capabilities: [], version: null, class: 'router', discoveredBy: 'cdp', chassisId: null, vendor: null };
  const source: TopologySource = { devices: [crawled('EDGE-1', '192.0.2.1', [heard]), crawled('ISP-RTR', '203.0.113.1')], notVisited: [] };
  const first = buildTopology(source, 'p');
  const redrawn = first.nodes.map((n) => ((n.data as { label: string }).label === 'ISP-RTR' ? { ...n, data: { ...n.data, deviceType: 'cloud' } } : n)) as TopoNode[];
  const isp = redrawn.find((n) => (n.data as { deviceType: string }).deviceType === 'cloud')!;

  it('by the next run, which adds neither it nor its cable again', () => {
    expect(first.nodes).toHaveLength(2);
    const again = buildTopology(source, 'p', { existingNodes: redrawn, existingEdges: first.edges });
    expect([again.nodes.length, again.edges.length]).toEqual([0, 0]);
    expect(again.updated.map((u) => u.id)).toContain(isp.id);
  });

  it('by its neighbour, on the diagram and in a path', () => {
    const page = { ...emptyDocument().pages[0]!, id: 'p1', nodes: redrawn, edges: first.edges };
    const edge1 = redrawn.find((n) => n !== isp)!;
    const rows = neighbourRows({ ...emptyDocument(), activePageId: 'p1', pages: [page] }, 'p1', edge1.id, { neighbors: [heard as never], portChannels: [] });
    expect(rows.map((r) => [r.place, r.nodeId])).toEqual([['thisPage', isp.id]]);
    expect(findOnDiagram([page], 'p1', { name: 'ISP-RTR' })?.nodeId).toBe(isp.id);
    expect(nodeIdsByName(redrawn)('203.0.113.1')).toEqual([isp.id]);
  });
});
