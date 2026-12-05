import { describe, expect, it } from 'vitest';

import type { ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { DeviceType } from '../types/domain';
import { holdersBelow, lowestHolders } from './clusters';
import { hiddenByAll } from './collapseBranch';
import { badgeHops, findingMarks, foldsFor, hopEvidence, hopNodeOnPage, hopState, legsOf, nodeIdsByName, overlayColours, overlaySvg, pagesFor, pathOnPage, pathOverlay, reportLegs, type DiagnosisLeg, type PathStep } from './diagnosisOverlay';

const device = (id: string, over: Record<string, unknown> = {}, deviceType: DeviceType = 'router'): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x: 0, y: 0 },
    data: { label: id, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...over },
  }) as TopoNode;
const note = (id: string): TopoNode =>
  ({ id, type: 'note', position: { x: 0, y: 0 }, data: { title: id, label: id, body: '', variant: 'plain', fontSize: 14, locked: false } }) as TopoNode;
const link = (id: string, source: string, target: string, over: Record<string, unknown> = {}): TopoEdge =>
  ({ id, source, target, data: { sourcePortLabel: '', targetPortLabel: '', label: '', ...over } }) as TopoEdge;
const page = (id: string, nodes: TopoNode[], edges: TopoEdge[] = []): ProjectPage =>
  ({ id, name: id, nodes, edges, canvas: { gridEnabled: true, snapEnabled: true, minimap: true } }) as ProjectPage;
const hop = (device: string, inPort = '', outPort = '') => ({ device, inPort, outPort });
const leg = (...hops: ReturnType<typeof hop>[]): DiagnosisLeg => ({ hops });
const links = (steps: PathStep[]) => steps.map((s) => (s.kind === 'link' ? `${s.edgeId}${s.forward ? '' : '<'}` : `gap:${s.from.nodeId}-${s.to.nodeId}`));

describe('nodeIdsByName', () => {
  it('finds a device by its hostname or its label, whatever the case', () => {
    const idsOf = nodeIdsByName([device('n1', { label: 'Edge router', hostname: 'RTR-A' }), device('n2', { label: 'Core-B' })]);
    expect(idsOf('rtr-a')).toEqual(['n1']);
    expect(idsOf('EDGE ROUTER')).toEqual(['n1']);
    expect(idsOf('  core-b ')).toEqual(['n2']);
    expect(idsOf('nothing-here')).toEqual([]);
    expect(idsOf('')).toEqual([]);
  });

  it('matches a name without its domain, either way round', () => {
    const idsOf = nodeIdsByName([device('n1', { label: 'SW-ONE' }), device('n2', { label: 'sw-two.example.test' })]);
    expect(idsOf('sw-one.example.test')).toEqual(['n1']);
    expect(idsOf('SW-TWO')).toEqual(['n2']);
  });

  it('puts an exact name before a shortened one, whatever the drawing order', () => {
    const idsOf = nodeIdsByName([device('long', { label: 'acc-1.example.test' }), device('bare', { label: 'acc-1' })]);
    expect(idsOf('acc-1')).toEqual(['bare']);
    expect(idsOf('acc-1.example.test')).toEqual(['long']);
  });

  it('finds a device by an address it holds, and never shortens an address', () => {
    const idsOf = nodeIdsByName([
      device('byAddress', { label: 'Gateway', addresses: [{ id: 'a', label: '', address: '192.0.2.10/24', isPrimary: true }] }),
      device('named192', { label: '192' }),
      device('labelledByAddress', { label: '198.51.100.7' }),
    ]);
    expect(idsOf('192.0.2.10')).toEqual(['byAddress']);
    expect(idsOf('198.51.100.7')).toEqual(['labelledByAddress']);
    // An address cut at its first dot would be "198", and "192" would find
    // the device labelled with an address.
    expect(idsOf('198')).toEqual([]);
    expect(nodeIdsByName([device('x', { label: '192.0.2.99' })])('192')).toEqual([]);
  });

  it('gives a device its main name first: the hostname, or the label where it has none', () => {
    const idsOf = nodeIdsByName([device('labelled', { label: 'dist-1', hostname: 'something-else' }), device('hosted', { label: 'Distribution', hostname: 'dist-1' })]);
    expect(idsOf('dist-1')).toEqual(['hosted', 'labelled']);
  });

  it('never takes a note for a device', () => {
    expect(nodeIdsByName([note('n1')])('n1')).toEqual([]);
  });

  it('never takes one full name for another that differs only in its domain', () => {
    const idsOf = nodeIdsByName([device('hou', { label: 'core-1.houston.example' })]);
    expect(idsOf('core-1.dallas.example')).toEqual([]);
    expect(idsOf('core-1')).toEqual(['hou']);
  });

  it('cuts only a name with a domain, not a label with a dot in it', () => {
    const idsOf = nodeIdsByName([device('idf', { label: 'Floor 1.2 IDF' })]);
    expect(idsOf('Floor 1')).toEqual([]);
    expect(idsOf('floor 1.2 idf')).toEqual(['idf']);
  });

  it('does not take the platform a neighbour reported for a device name', () => {
    const said = { source: 'neighbour-report', seenBy: 'ACC-1', detail: 'Phone Model 100' };
    const idsOf = nodeIdsByName([
      device('p1', { label: 'phone-1', evidence: { hostname: said } }),
      device('p2', { label: 'phone-2', evidence: { hostname: said } }),
      device('sw', { label: 'Access', evidence: { hostname: { source: 'prompt', detail: 'acc-1' } } }),
    ]);
    expect(idsOf('phone model 100')).toEqual([]);
    expect(idsOf('Phone Model 100')).toEqual([]);
    // A name the device itself gave is still one it answers to.
    expect(idsOf('acc-1')).toEqual(['sw']);
  });
});

describe('pathOnPage', () => {
  it('of two parallel links, takes the one on the ports the packet used', () => {
    const p = page(
      'p',
      [device('a', { label: 'RTR-A' }), device('b', { label: 'RTR-B' })],
      [
        link('first', 'a', 'b', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/1' }),
        link('second', 'a', 'b', { sourcePortLabel: 'Gi0/2', targetPortLabel: 'Gi0/2' }),
      ],
    );
    const out = pathOnPage(p, [leg(hop('RTR-A', '', 'GigabitEthernet0/2'), hop('RTR-B', 'GigabitEthernet0/2', ''))]);
    expect(out.legs[0]!.steps).toEqual([
      { kind: 'link', from: { hop: 0, nodeId: 'a', port: 'GigabitEthernet0/2' }, to: { hop: 1, nodeId: 'b', port: 'GigabitEthernet0/2' }, edgeId: 'second', forward: true, match: 'ports', via: [] },
    ]);
    expect(out.edgeIds).toEqual(['second']);

    // One end is enough to tell them apart, the other saying nothing.
    const one = pathOnPage(p, [leg(hop('RTR-A', '', 'Gi0/1'), hop('RTR-B'))]);
    expect(one.legs[0]!.steps[0]).toMatchObject({ edgeId: 'first', match: 'port' });
  });

  it('says the packet travels against a link drawn the other way', () => {
    const p = page('p', [device('a', { label: 'RTR-A' }), device('b', { label: 'RTR-B' })], [link('ba', 'b', 'a', { sourcePortLabel: 'Gi0/0', targetPortLabel: 'Gi0/3' })]);
    const out = pathOnPage(p, [leg(hop('RTR-A', '', 'Gi0/3'), hop('RTR-B', 'Gi0/0', ''))]);
    expect(out.legs[0]!.steps[0]).toMatchObject({ kind: 'link', edgeId: 'ba', forward: false, match: 'ports' });
  });

  it('reads long, short and subinterface names of a port as the same port', () => {
    const p = page(
      'p',
      [device('a', { label: 'RTR-A' }), device('b', { label: 'SW-B' })],
      [
        link('wrong', 'a', 'b', { sourcePortLabel: 'Te1/0/1', targetPortLabel: 'Te1/0/9' }),
        link('right', 'a', 'b', { sourcePortLabel: 'Te1/0/2', targetPortLabel: 'Te 1/0/10' }),
      ],
    );
    const out = pathOnPage(p, [leg(hop('RTR-A', '', 'TenGigabitEthernet1/0/2.20'), hop('SW-B', 'TenGigabitEthernet1/0/10', ''))]);
    expect(out.legs[0]!.steps[0]).toMatchObject({ edgeId: 'right', match: 'ports' });
  });

  it('reads every spelling of a port the switch writes as that port, so parallel links are still told apart', () => {
    const parallel = (a: [string, string], b: [string, string]) =>
      page(
        'p',
        [device('a', { label: 'SW-A' }), device('b', { label: 'SW-B' })],
        [
          link('one', 'a', 'b', { sourcePortLabel: a[0], targetPortLabel: a[1] }),
          link('two', 'a', 'b', { sourcePortLabel: b[0], targetPortLabel: b[1] }),
        ],
      );
    const via = (p: ProjectPage, out: string, into: string) => pathOnPage(p, [leg(hop('SW-A', '', out), hop('SW-B', into, ''))]).legs[0]!.steps[0];
    // The labels as a crawl draws them, the hop's ports as a MAC table or
    // a routing table writes them.
    for (const [labels, other, out, into] of [
      [['Eth1', 'Eth1'], ['Eth2', 'Eth2'], 'Et2', 'Et2'],
      [['TwoGigabitEthernet1/0/1', 'TwoGigabitEthernet1/0/1'], ['TwoGigabitEthernet1/0/2', 'TwoGigabitEthernet1/0/2'], 'Tw1/0/2', 'Tw1/0/2'],
      [['FiveGigabitEthernet1/0/1', 'FiveGigabitEthernet1/0/1'], ['FiveGigabitEthernet1/0/2', 'FiveGigabitEthernet1/0/2'], 'Fi1/0/2', 'Fi1/0/2'],
      [['Management1', 'Management1'], ['Management2', 'Management2'], 'Ma2', 'Ma2'],
      [['Bundle-Ether1', 'Bundle-Ether1'], ['Bundle-Ether2', 'Bundle-Ether2'], 'BE2', 'BE2'],
      [['Te0/0/0/1', 'Te0/0/0/1'], ['Te0/0/0/2', 'Te0/0/0/2'], 'TenGigE0/0/0/2', 'TenGigE0/0/0/2'],
      [['Gi1/0/1', 'Gi1/0/1'], ['Gi1/0/2', 'Gi1/0/2'], 'Gig 1/0/2', 'Gig 1/0/2'],
      [['Gi0/1 (uplink)', 'Gi0/1'], ['Gi0/2 (uplink)', 'Gi0/2'], 'GigabitEthernet0/2', 'Gi0/2'],
    ] as [[string, string], [string, string], string, string][]) {
      expect(via(parallel(labels, other), out, into), `${out} → ${into}`).toMatchObject({ edgeId: 'two', match: 'ports' });
    }
  });

  it('reads a routed, tunnel or bundle interface as saying nothing about which cable, in every way it is written', () => {
    const p = page(
      'p',
      [device('a', { label: 'R-A' }), device('b', { label: 'R-B' })],
      [link('mgmt', 'a', 'b', { linkKind: 'management' }), link('cable', 'a', 'b', { sourcePortLabel: 'xe-0/0/1', targetPortLabel: 'xe-0/0/2' })],
    );
    for (const port of ['irb.20', 'vlan.20', 'tunnel.1', 'loopback.1', 'lo0.0', 'Vlanif20', 'st0.1', 'Vxlan1', 'Vx1', 'nve → 192.0.2.9', 'nve1 → 192.0.2.9', 'ae0', 'Port-channel1', 'Eth-Trunk1', 'bond0']) {
      expect(pathOnPage(p, [leg(hop('R-A', '', port), hop('R-B', port, ''))]).legs[0]!.steps[0], port).toMatchObject({ edgeId: 'cable', match: 'pair' });
    }
    // A bundle drawn as one line, labelled with the bundle, is still found by it.
    const bundled = page(
      'q',
      [device('a', { label: 'R-A' }), device('b', { label: 'R-B' })],
      [link('member', 'a', 'b', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/1' }), link('po', 'a', 'b', { sourcePortLabel: 'Po1', targetPortLabel: 'Po1' })],
    );
    expect(pathOnPage(bundled, [leg(hop('R-A', '', 'Port-channel1'), hop('R-B', 'Port-channel1', ''))]).legs[0]!.steps[0]).toMatchObject({ edgeId: 'po', match: 'ports' });
  });

  it('takes a cable whose labels disagree over a management link, and says the labels disagree', () => {
    const p = page(
      'p',
      [device('a', { label: 'R-A' }), device('b', { label: 'R-B' })],
      [link('mgmt', 'a', 'b', { linkKind: 'management' }), link('cable', 'a', 'b', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/1' })],
    );
    const out = pathOnPage(p, [leg(hop('R-A', '', 'Gi0/2'), hop('R-B', 'Gi0/2', ''))]);
    expect(out.legs[0]!.steps[0]).toMatchObject({ kind: 'link', edgeId: 'cable', match: 'clash' });
    // No port said anything: a plain pair, told apart from a disagreement.
    const quiet = pathOnPage(p, [leg(hop('R-A'), hop('R-B'))]);
    expect(quiet.legs[0]!.steps[0]).toMatchObject({ kind: 'link', edgeId: 'cable', match: 'pair' });
  });

  it('gives a gap across a hop not drawn where the only link between the two is on other ports', () => {
    const p = page('p', [device('a', { label: 'R-A' }), device('c', { label: 'R-C' })], [link('backup', 'a', 'c', { sourcePortLabel: 'Gi0/5', targetPortLabel: 'Gi0/6' })]);
    const out = pathOnPage(p, [leg(hop('R-A', '', 'Gi0/1'), hop('FW-X', 'outside', 'inside'), hop('R-C', 'Gi0/9', ''))]);
    expect(out.legs[0]!.steps).toEqual([{ kind: 'gap', from: { hop: 0, nodeId: 'a', port: 'Gi0/1' }, to: { hop: 2, nodeId: 'c', port: 'Gi0/9' }, via: [1] }]);
    expect(out.edgeIds).toEqual([]);
    // A line drawn straight across the device left out, with nothing on
    // it to say otherwise, still stands for the way through it.
    const plain = page('q', [device('a', { label: 'R-A' }), device('c', { label: 'R-C' })], [link('ac', 'a', 'c')]);
    expect(pathOnPage(plain, [leg(hop('R-A', '', 'Gi0/1'), hop('FW-X'), hop('R-C', 'Gi0/9', ''))]).legs[0]!.steps[0]).toMatchObject({ kind: 'link', edgeId: 'ac', match: 'pair', via: [1] });
  });

  it('takes any link between the two when no port says which, a cable before a management link', () => {
    const p = page(
      'p',
      [device('a', { label: 'RTR-A' }), device('b', { label: 'RTR-B' })],
      [link('mgmt', 'a', 'b', { linkKind: 'management' }), link('cable', 'a', 'b', { sourcePortLabel: 'Gi0/5', targetPortLabel: 'Gi0/6' })],
    );
    // A VLAN interface is not a socket a cable goes into: it says nothing
    // about the cable rather than ruling the labelled one out.
    const out = pathOnPage(p, [leg(hop('RTR-A', '', 'Vlan20'), hop('RTR-B', 'Vlan20', ''))]);
    expect(out.legs[0]!.steps[0]).toMatchObject({ kind: 'link', edgeId: 'cable', match: 'pair' });
  });

  it('gives a gap for two hops the page has no link between', () => {
    const p = page('p', [device('a', { label: 'RTR-A' }), device('b', { label: 'RTR-B' }), note('n')], [link('leader', 'n', 'a', { kind: 'leader' })]);
    const out = pathOnPage(p, [leg(hop('RTR-A', '', 'Gi0/1'), hop('RTR-B', 'Gi0/2', ''))]);
    expect(out.legs[0]!.steps).toEqual([
      { kind: 'gap', from: { hop: 0, nodeId: 'a', port: 'Gi0/1' }, to: { hop: 1, nodeId: 'b', port: 'Gi0/2' }, via: [] },
    ]);
    expect(out.edgeIds).toEqual([]);
    expect(out.nodeIds).toEqual(['a', 'b']);
  });

  it('lists a hop drawn on no device as off the page, and joins the devices either side across it', () => {
    const p = page('p', [device('a', { label: 'RTR-A' }), device('c', { label: 'RTR-C' })], [link('ac', 'a', 'c', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/9' })]);
    const out = pathOnPage(p, [leg(hop('RTR-A', '', 'Gi0/1'), hop('NOT-DRAWN', 'Gi1', 'Gi2'), hop('RTR-C', 'Gi0/9', ''), hop('ALSO-NOT', '', ''))]);
    const only = out.legs[0]!;
    expect(only.hopNodes).toEqual(['a', null, 'c', null]);
    expect(only.offPage).toEqual([1, 3]);
    expect(only.nodeIds).toEqual(['a', 'c']);
    expect(only.steps).toHaveLength(1);
    expect(only.steps[0]).toMatchObject({ kind: 'link', edgeId: 'ac', match: 'ports', via: [1] });

    const nowhere = pathOnPage(page('q', [device('a', { label: 'RTR-A' }), device('c', { label: 'RTR-C' })]), [leg(hop('RTR-A'), hop('NOT-DRAWN'), hop('RTR-C'))]);
    expect(nowhere.legs[0]!.steps[0]).toMatchObject({ kind: 'gap', via: [1] });
  });

  it('finds a hop by its short name', () => {
    const p = page('p', [device('a', { label: 'dist-1' }), device('b', { label: 'core-1' })], [link('ab', 'a', 'b')]);
    const out = pathOnPage(p, [leg(hop('dist-1.campus.example'), hop('CORE-1.campus.example'))]);
    expect(out.legs[0]!.hopNodes).toEqual(['a', 'b']);
    expect(links(out.legs[0]!.steps)).toEqual(['ab']);
  });

  it('counts two hops on one device as one stop', () => {
    const p = page('p', [device('a', { label: 'RTR-A' }), device('b', { label: 'SW-B' })], [link('ab', 'a', 'b')]);
    const out = pathOnPage(p, [leg(hop('RTR-A', '', 'Vlan10'), hop('rtr-a', 'Gi0/1', 'Gi0/2'), hop('SW-B'))]);
    expect(out.legs[0]!.hopNodes).toEqual(['a', 'a', 'b']);
    expect(out.legs[0]!.nodeIds).toEqual(['a', 'b']);
    expect(out.legs[0]!.steps).toHaveLength(1);
    expect(out.legs[0]!.steps[0]).toMatchObject({ from: { hop: 1, port: 'Gi0/2' }, to: { hop: 2 } });
  });

  it('of two devices with one name, takes the one linked to the hops beside it', () => {
    const p = page(
      'p',
      [device('a', { label: 'RTR-A' }), device('copy', { label: 'FW' }), device('fw', { label: 'FW' }), device('c', { label: 'RTR-C' })],
      [link('afw', 'a', 'fw'), link('fwc', 'fw', 'c')],
    );
    const out = pathOnPage(p, [leg(hop('RTR-A'), hop('FW'), hop('RTR-C'))]);
    expect(out.legs[0]!.hopNodes).toEqual(['a', 'fw', 'c']);
    expect(links(out.legs[0]!.steps)).toEqual(['afw', 'fwc']);
  });

  it('keeps two hops of one name on one device, of two devices with that name', () => {
    const p = page('p', [device('copy', { label: 'FW' }), device('fw', { label: 'FW' }), device('c', { label: 'RTR-C' })], [link('fwc', 'fw', 'c')]);
    const out = pathOnPage(p, [leg(hop('FW', '', 'inside'), hop('fw', 'inside', 'outside'), hop('RTR-C'))]);
    expect(out.legs[0]!.hopNodes).toEqual(['fw', 'fw', 'c']);
    expect(links(out.legs[0]!.steps)).toEqual(['fwc']);
  });

  it('places every leg, and gathers the devices and links of all of them', () => {
    const p = page(
      'p',
      [device('d', { label: 'DIST' }), device('c1', { label: 'CORE-1' }), device('c2', { label: 'CORE-2' }), device('s', { label: 'SRV-SW' })],
      [link('d-c1', 'd', 'c1'), link('d-c2', 'd', 'c2'), link('c1-s', 'c1', 's'), link('s-c2', 's', 'c2')],
    );
    const out = pathOnPage(p, [leg(hop('DIST'), hop('CORE-1'), hop('SRV-SW')), leg(hop('DIST'), hop('CORE-2'), hop('SRV-SW'))]);
    expect(links(out.legs[0]!.steps)).toEqual(['d-c1', 'c1-s']);
    expect(links(out.legs[1]!.steps)).toEqual(['d-c2', 's-c2<']);
    expect(out.nodeIds).toEqual(['d', 'c1', 's', 'c2']);
    expect(out.edgeIds).toEqual(['d-c1', 'c1-s', 'd-c2', 's-c2']);
  });
});

describe('pagesFor', () => {
  const overview = page('overview', [device('a', { label: 'A' }), device('b', { label: 'B' }), device('c', { label: 'C' })]);
  const detail = page('detail', [device('c2', { label: 'C' }), device('d', { label: 'D' })]);
  const path = [leg(hop('A'), hop('B'), hop('C'), hop('D'), hop('E'))];

  it('opens the page holding the break, though another holds more of the path', () => {
    const doc = { pages: [overview, detail], activePageId: 'overview' };
    const out = pagesFor(doc, path, 3);
    expect(out.pageId).toBe('detail');
    expect(out.hops).toEqual([
      { leg: 0, hop: 2 },
      { leg: 0, hop: 3 },
    ]);
    expect(out.others).toEqual([{ pageId: 'overview', hops: [{ leg: 0, hop: 0 }, { leg: 0, hop: 1 }] }]);
    expect(out.nowhere).toEqual([{ leg: 0, hop: 4 }]);
  });

  it('opens the page holding most of the path when nothing breaks, or the break is drawn nowhere', () => {
    const doc = { pages: [detail, overview], activePageId: 'detail' };
    expect(pagesFor(doc, path, null).pageId).toBe('overview');
    expect(pagesFor(doc, path, 4).pageId).toBe('overview');
  });

  it('keeps to the page in view where two hold as much of the path', () => {
    const left = page('left', [device('a', { label: 'A' })]);
    const right = page('right', [device('b', { label: 'B' })]);
    expect(pagesFor({ pages: [left, right], activePageId: 'right' }, [leg(hop('A'), hop('B'))], null).pageId).toBe('right');
    expect(pagesFor({ pages: [left, right], activePageId: 'elsewhere' }, [leg(hop('A'), hop('B'))], null).pageId).toBe('left');
  });

  it('counts the hops of every leg, and names no page where none is drawn', () => {
    const doc = { pages: [overview, detail], activePageId: 'overview' };
    const out = pagesFor(doc, [leg(hop('D')), leg(hop('X'), hop('C'))], null);
    expect(out.pageId).toBe('detail');
    expect(out.hops).toEqual([
      { leg: 0, hop: 0 },
      { leg: 1, hop: 1 },
    ]);
    expect(out.nowhere).toEqual([{ leg: 1, hop: 0 }]);
    expect(pagesFor(doc, [leg(hop('X'), hop('Y'))], 0)).toEqual({ pageId: null, hops: [], others: [], nowhere: [{ leg: 0, hop: 0 }, { leg: 0, hop: 1 }] });
  });

  it('never counts a device of another site with the same name before the domain', () => {
    const dallas = page('dallas', [device('d1', { label: 'core-1.dallas.example' }), device('d2', { label: 'dist-1.dallas.example' })]);
    const houston = page('houston', [device('h1', { label: 'core-1.houston.example' }), device('h2', { label: 'dist-1.houston.example' })]);
    const out = pagesFor({ pages: [dallas, houston], activePageId: 'houston' }, [leg(hop('dist-1.dallas.example'), hop('core-1.dallas.example'))], 1);
    expect(out.pageId).toBe('dallas');
    expect(out.others).toEqual([]);
    expect(out.nowhere).toEqual([]);
  });
});

describe('foldsFor', () => {
  /** A core, a distribution switch and six access switches below it. */
  function fan() {
    const nodes = [device('core', {}, 'core-switch'), device('dist', {}, 'distribution-switch')];
    const edges = [link('core-dist', 'core', 'dist')];
    for (let i = 0; i < 6; i += 1) {
      nodes.push(device(`acc${i}`, {}, 'access-switch'));
      edges.push(link(`dist-acc${i}`, 'dist', `acc${i}`));
    }
    return { nodes, edges };
  }

  it('opens a fan the zoom folded over a hop', () => {
    const { nodes, edges } = fan();
    const auto = lowestHolders(holdersBelow(nodes, edges));
    expect(auto).toEqual(['dist']);
    const out = foldsFor(['core', 'dist', 'acc3'], nodes, edges, { manual: [], auto, folded: new Set() });
    expect(out.open).toEqual(['dist']);
    expect([...out.onChip]).toEqual([]);
  });

  it('leaves a fan folded by hand folded, the hop drawn on its chip', () => {
    const { nodes, edges } = fan();
    const out = foldsFor(['core', 'dist', 'acc3'], nodes, edges, { manual: ['dist'], auto: ['dist'], folded: new Set() });
    expect(out.open).toEqual([]);
    expect([...out.onChip]).toEqual([['acc3', 'dist']]);
  });

  /** What the canvas leaves undrawn for a set of folded holders: every
   *  holder's branch, less the holders themselves, which stay drawn. */
  const undrawn = (nodes: TopoNode[], edges: TopoEdge[], holders: Iterable<string>) => hiddenByAll(holders, nodes, edges);

  it('draws a folded holder as itself, and a hop folded under several on the innermost one, opening nothing that would not show it', () => {
    const { nodes, edges } = fan();
    for (const fold of [
      { manual: ['core'], auto: ['dist'], folded: new Set<string>() },
      { manual: ['core', 'dist'], auto: [], folded: new Set<string>() },
    ]) {
      const out = foldsFor(['dist', 'acc3'], nodes, edges, fold);
      expect(out.open).toEqual([]);
      expect([...out.onChip]).toEqual([['acc3', 'dist']]);
      // As the canvas draws it: dist is on the page with its own chip, acc3 is not.
      const hidden = undrawn(nodes, edges, [...fold.manual, ...fold.auto]);
      expect(hidden.has('dist')).toBe(false);
      expect(hidden.has('acc3')).toBe(true);
    }
  });

  it('puts every hop where the canvas draws it, or on the chip of a drawn fold that holds it', () => {
    const { nodes, edges } = fan();
    const hops = ['core', 'dist', 'acc0', 'acc5'];
    const cases: { manual: string[]; auto: string[] }[] = [
      { manual: [], auto: ['dist'] },
      { manual: ['core'], auto: [] },
      { manual: ['dist'], auto: [] },
      { manual: ['core'], auto: ['dist'] },
      { manual: ['core', 'dist'], auto: [] },
      { manual: ['dist'], auto: ['core'] },
    ];
    for (const fold of cases) {
      const out = foldsFor(hops, nodes, edges, { ...fold, folded: new Set() });
      const left = [...new Set([...fold.manual, ...fold.auto])].filter((h) => !out.open.includes(h));
      // Only what the zoom folded is ever opened.
      for (const h of out.open) expect(fold.auto).toContain(h);
      for (const h of out.open) expect(fold.manual).not.toContain(h);
      const hidden = undrawn(nodes, edges, left);
      for (const id of hops) {
        const chip = out.onChip.get(id);
        if (chip === undefined) {
          expect(hidden.has(id), `${id} with ${JSON.stringify(fold)}`).toBe(false);
        } else {
          expect(hidden.has(id), `${id} with ${JSON.stringify(fold)}`).toBe(true);
          expect(left).toContain(chip);
          expect(hidden.has(chip)).toBe(false);
          expect(hiddenByAll([chip], nodes, edges).has(id)).toBe(true);
          // No drawn fold nearer the hop also holds it.
          for (const other of left) if (other !== chip && hiddenByAll([other], nodes, edges).has(id)) expect(hiddenByAll([other], nodes, edges).has(chip)).toBe(true);
        }
      }
    }
  });

  it("draws a hop in a folded site on the site's box", () => {
    const nodes = [device('wan', {}, 'router'), device('br1', { site: 'Branch' }, 'router'), device('br2', { site: 'Branch' }, 'access-switch')];
    const edges = [link('wan-br1', 'wan', 'br1'), link('br1-br2', 'br1', 'br2')];
    const out = foldsFor(['wan', 'br1', 'br2', 'gone'], nodes, edges, { manual: [], auto: [], folded: new Set(['site:Branch']) });
    expect(out.open).toEqual([]);
    expect([...out.onChip]).toEqual([
      ['br1', 'collapsed:site:Branch'],
      ['br2', 'collapsed:site:Branch'],
    ]);
  });
});

// ---------------------------------------------------------------------------
// A report on the map

const check = (what: string, ok: boolean, over: Record<string, unknown> = {}) => ({ what, ok, detail: `${what} detail`, ...over });
const rhop = (device: string, inPort: string, outPort: string, checks: ReturnType<typeof check>[] = [], faults: string[] = []) => ({ device, inPort, outPort, checks, faults });
const finding = (id: string, device: string, over: Record<string, unknown> = {}) =>
  ({ id, check: id.split('|')[0], title: `${id} title`, layer: 'l2', severity: 'critical', device, says: `${id} says`, fields: {}, evidence: [], ...over }) as never;
const base = { findings: [], causes: [], devices: [], notChecked: [], tables: {} };

describe('legsOf and hopState', () => {
  it('reads every leg, or the one path of a report stored before legs', () => {
    const one = { path: { src: 'a', dst: 'b', hops: [rhop('A', '', 'p1')], firstBreak: null, probe: [], note: '' } };
    expect(legsOf(one as never)).toEqual([{ hops: one.path.hops, firstBreak: null }]);
    const two = { path: { ...one.path, legs: [{ hops: [rhop('A', '', '')], firstBreak: 0 }, { hops: [rhop('B', '', '')], firstBreak: null }] } };
    expect(legsOf(two as never).map((l) => l.firstBreak)).toEqual([0, null]);
    expect(legsOf({ path: null })).toEqual([]);
  });

  it("marks the engine's break, what is past it, and a hop with errors or a forwarding fault as degraded", () => {
    expect(hopState(rhop('A', '', '', [check('up', true)]) as never, 0, 2)).toBe('ok');
    expect(hopState(rhop('A', '', '', [check('Gi1 errors', true, { warn: true })]) as never, 0, null)).toBe('degraded');
    expect(hopState(rhop('A', '', '', [], ['f1']) as never, 1, 2)).toBe('degraded');
    expect(hopState(rhop('A', '', '', [check('up', false)]) as never, 2, 2)).toBe('break');
    expect(hopState(rhop('A', '', '') as never, 3, 2)).toBe('unreached');
  });
});

describe('pathOverlay', () => {
  const p = page(
    'p',
    [device('a', { label: 'R1' }), device('b', { label: 'SW1' }), device('c', { label: 'SW2' }), device('d', { label: 'SRV' }), device('e', { label: 'CORE2' })],
    [
      link('ab', 'a', 'b', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi1/0/1' }),
      link('bc1', 'b', 'c', { sourcePortLabel: 'Gi1/0/2', targetPortLabel: 'Gi1/0/2' }),
      link('bc2', 'b', 'c', { sourcePortLabel: 'Gi1/0/3', targetPortLabel: 'Gi1/0/3' }),
      link('be', 'b', 'e'),
      link('ec', 'e', 'c'),
    ],
  );
  const report = {
    path: {
      src: 'R1',
      dst: 'SRV',
      hops: [],
      firstBreak: 2,
      probe: [],
      note: '',
      legs: [
        { hops: [rhop('R1', '', 'Gi0/1'), rhop('SW1', 'Gi1/0/1', 'Gi1/0/3', [check('Gi1/0/3 errors', true, { warn: true })]), rhop('SW2', 'Gi1/0/3', 'Gi1/0/9', [check('Gi1/0/9 up', false)]), rhop('SRV', 'eth0', '')], firstBreak: 2 },
        { hops: [rhop('R1', '', 'Gi0/1'), rhop('SW1', 'Gi1/0/1', ''), rhop('CORE2', '', ''), rhop('SW2', '', ''), rhop('SRV', '', '')], firstBreak: null },
      ],
    },
  };

  it('marks the exact link of two parallel ones, the break, the degraded hop and the gap, and what the packet reached', () => {
    const o = pathOverlay(p, report as never);
    expect(o.breakNode).toBe('c');
    const states = Object.fromEntries(o.hops.map((h) => [h.nodeId, h.state]));
    expect(states).toEqual({ a: 'ok', b: 'degraded', c: 'break', d: 'unreached', e: 'ok' });
    const leg0 = o.steps.filter((s) => s.leg === 0).map((s) => `${s.kind === 'link' ? s.edgeId : 'gap'}:${s.reached}`);
    expect(leg0).toEqual(['ab:true', 'bc2:true', 'gap:false']);
    expect(o.edgeIds).toContain('be');
    expect(o.edgeIds).not.toContain('bc1');
  });

  it("a hop's own device is the one the map marks, where two devices share its name", () => {
    // Two devices called SW1; only the second is linked to the hop before.
    const twins = page('t', [device('core', { label: 'CORE1' }), device('s1', { label: 'SW1' }), device('s2', { label: 'SW1' })], [link('cs', 'core', 's2')]);
    const r = { path: { src: 'CORE1', dst: 'SW1', hops: [rhop('CORE1', '', ''), rhop('SW1', '', '', [check('up', false)])], firstBreak: 1, probe: [], note: '' } };
    expect(pathOverlay(twins, r as never).breakNode).toBe('s2');
    expect(hopNodeOnPage(twins, r as never, 0, 1)).toBe('s2');
    expect(hopNodeOnPage(twins, r as never, 0, 0)).toBe('core');
    expect(hopNodeOnPage(twins, r as never, 0, 5)).toBeNull();
    expect(hopNodeOnPage(twins, r as never, 3, 0)).toBeNull();
  });

  it('one badge per box drawn: hops on one chip are one mark, the worst of them', () => {
    const hops = [
      { leg: 0, hop: 0, nodeId: 'a', state: 'ok' as const },
      { leg: 0, hop: 1, nodeId: 'b', state: 'break' as const },
      { leg: 0, hop: 2, nodeId: 'c', state: 'unreached' as const },
      { leg: 0, hop: 3, nodeId: 'd', state: 'unreached' as const },
    ];
    // b and c are folded behind the chip of 'fan'.
    const chips = new Map([['b', 'fan'], ['c', 'fan']]);
    const out = badgeHops(hops, (id) => chips.get(id) ?? id);
    expect(out.map((h) => `${h.at}:${h.nodeId}:${h.state}`)).toEqual(['a:a:ok', 'fan:b:break', 'd:d:unreached']);
    // The worst wins whichever comes first.
    const later = badgeHops([hops[2]!, hops[1]!], (id) => chips.get(id) ?? id);
    expect(later.map((h) => `${h.at}:${h.nodeId}:${h.state}`)).toEqual(['fan:b:break']);
  });
});

describe('hopEvidence', () => {
  const report = {
    ...base,
    findings: [
      finding('path.no_route|sw2|x', 'SW2', { layer: 'path', evidence: ['% Network not in table'], command: 'show ip route 198.51.100.9', askedMs: 5000 }),
      finding('x.stp|sw2', 'SW2', { layer: 'health', severity: 'warning' }),
      finding('x.trunk|sw2', 'SW2', { layer: 'l2' }),
    ],
    tables: {
      SW2: {
        interfaces: [{ port: 'Gi1/0/3', status: 'up' }, { port: 'Gi1/0/4', status: 'up' }],
        counters: [{ port: 'GigabitEthernet1/0/3', crc: '12', input_errors: '12' }],
        route_to_dst: [{ network: '0.0.0.0/0', next_hop: '192.0.2.1' }],
      },
    },
    path: {
      src: 'a',
      dst: 'b',
      firstBreak: 0,
      probe: [],
      note: '',
      hops: [
        rhop('SW2', 'Gi1/0/3', '', [
          check('Gi1/0/3 (in) up', true, { command: 'show interfaces status', askedMs: 4000 }),
          check('Gi1/0/3 errors', true, { warn: true }),
          check('No route', false, { finding: 'path.no_route|sw2|x' }),
        ], ['x.trunk|sw2']),
      ],
    },
  };

  it("gives each check's verdict, command and time, the finding's lines, the rows read and the other findings, faults first", () => {
    const ev = hopEvidence(report as never, 0, 0)!;
    expect(ev.state).toBe('break');
    expect(ev.checks.map((c) => [c.verdict, c.command, c.askedMs])).toEqual([
      ['ok', 'show interfaces status', 4000],
      ['warn', null, null],
      ['fail', 'show ip route 198.51.100.9', 5000],
    ]);
    expect(ev.evidence).toEqual(['% Network not in table']);
    expect(ev.rows.map((r) => `${r.table}:${r.row.port ?? r.row.network}`)).toEqual(['interfaces:Gi1/0/3', 'counters:GigabitEthernet1/0/3', 'route_to_dst:0.0.0.0/0']);
    expect(ev.others.map((f) => f.id)).toEqual(['x.trunk|sw2', 'x.stp|sw2']);
  });

  it('reads a report from before commands were recorded as having none, and an unknown hop as nothing', () => {
    const old = { ...report, tables: undefined, path: { ...report.path, hops: [rhop('SW2', '', '', [check('up', true)])] } };
    const ev = hopEvidence(old as never, 0, 0)!;
    expect(ev.checks[0]).toMatchObject({ command: null, askedMs: null });
    expect(ev.rows).toEqual([]);
    expect(hopEvidence(report as never, 0, 5)).toBeNull();
    expect(hopEvidence(report as never, 3, 0)).toBeNull();
  });
});

describe('findingMarks', () => {
  const p = page('p', [device('n1', { label: 'SW1' }), device('n2', { label: 'SW2' }), device('n3', { label: 'SW3' })], [
    link('e1', 'n1', 'n2', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi1/0/1' }),
    link('e2', 'n1', 'n2', { sourcePortLabel: 'Gi0/2', targetPortLabel: 'Gi1/0/2' }),
  ]);
  const report = {
    ...base,
    findings: [
      finding('trunk|sw2', 'SW2', { fields: { interface: 'GigabitEthernet1/0/1' } }),
      finding('adv|sw1', 'SW1', { severity: 'warning', layer: 'health' }),
      finding('fhrp|sw1', 'SW1', { layer: 'l3' }),
      finding('port|sw3', 'SW3', { severity: 'warning', fields: { interface: 'Gi9/9' } }),
    ],
    causes: [{ id: 'c', title: 'Trunk', severity: 'critical', confidence: 0.9, why: '', findings: ['trunk|sw2', 'fhrp|sw1'], supporting: [], rulingOut: [] }],
    devices: [{ name: 'SW2', address: '', platform: '', reached: false, error: 'no route', commandsRun: 0, commandsFailed: 0 }],
    notChecked: [{ device: 'SW3', check: 'l2.x', why: 'not this platform' }],
  };

  it('marks the link a port finding is on, rings devices by their worst finding, and marks what was not reached', () => {
    const m = findingMarks(report as never, p);
    expect(m.links).toEqual([{ edgeId: 'e1', severity: 'critical', findings: ['trunk|sw2'] }]);
    expect(m.devices).toEqual([
      { nodeId: 'n1', severity: 'critical', findings: ['fhrp|sw1', 'adv|sw1'] },
      // A port no link is labelled with: the device is ringed instead.
      { nodeId: 'n3', severity: 'warning', findings: ['port|sw3'] },
    ]);
    // Only a device checked for nothing is "not checked"; one check left
    // out on SW3 is not.
    expect(m.notChecked).toEqual(['n2']);
    expect(m.cause).toEqual({ nodeId: null, edgeId: 'e1', findingId: 'trunk|sw2' });
    expect(new Set(m.nodeIds)).toEqual(new Set(['n1', 'n2', 'n3']));
  });

  it('places a report with no path on the page holding its top cause', () => {
    const { legs, firstBreak } = reportLegs(report as never);
    expect(legs[0]!.hops[0]!.device).toBe('SW2');
    expect(firstBreak).toBe(0);
  });
});

describe('overlaySvg', () => {
  const p = page(
    'p',
    [device('a', { label: 'R1' }), device('b', { label: 'SW1 <img src=x onerror=alert(1)>' }), device('c', { label: 'SW2' }), device('d', { label: 'SRV' })],
    [
      link('ab', 'a', 'b', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi1/0/1' }),
      link('bc', 'b', 'c', { sourcePortLabel: 'Gi1/0/2', targetPortLabel: 'Gi1/0/2' }),
    ],
  );
  const at: Record<string, { x: number; y: number; w: number; h: number }> = {
    a: { x: 0, y: 0, w: 100, h: 60 },
    b: { x: 300, y: 0, w: 100, h: 60 },
    c: { x: 600, y: 0, w: 100, h: 60 },
    d: { x: 900, y: 0, w: 100, h: 60 },
  };
  const geometry = {
    box: (id: string) => at[id],
    link: (id: string) => (id === 'ab' ? 'M100,30L300,30' : id === 'bc' ? 'M400,30L600,30' : null),
  };
  const colours = overlayColours('light');
  const pathReport = {
    ...base,
    id: 'd1',
    path: {
      src: 'R1',
      dst: 'SRV',
      hops: [
        rhop('R1', '', 'Gi0/1', [check('up', true)]),
        rhop('SW1 <img src=x onerror=alert(1)>', 'Gi1/0/1', 'Gi1/0/2', [check('Gi1/0/2 errors', true, { warn: true })]),
        rhop('SW2', 'Gi1/0/2', 'Gi0/9', [check('route', false)]),
        rhop('SRV', 'eth0', ''),
      ],
      firstBreak: 2,
      probe: [],
      note: '',
    },
  };

  it('draws a path: the legs it takes with arrows, the break ringed and badged, the degraded diamond, a gap and the unreached step', () => {
    const o = overlaySvg(pathReport as never, p, geometry, colours);
    expect(o.svg).toMatch(/^<g class="cv-diag" data-run="d1" data-kind="path"/);
    expect(o.svg).toContain(`data-edge="ab" data-leg="0" data-reached="true"`);
    expect(o.svg).toContain(`data-edge="bc" data-leg="0" data-reached="true"`);
    expect(o.svg).toContain(`stroke="${colours.path}"`);
    // One arrow per link, pointing along it.
    expect(o.svg.match(/M-7,-6 L7,0 L-7,6 Z/g)).toHaveLength(2);
    expect(o.svg).toContain('rotate(0)');
    // SW2 to SRV has no link on the page: a ghost, past the break.
    expect(o.svg).toContain('class="cv-diag-gap"');
    expect(o.svg).toContain('not on the diagram');
    expect(o.svg).toMatch(/data-node="c" data-state="break"/);
    expect(o.svg).toContain(`stroke="${colours.break}" stroke-width="4"`);
    expect(o.svg).toMatch(/data-node="b" data-state="degraded"/);
    expect(o.svg).toContain('rotate(45 400 0)');
    expect(o.svg).toMatch(/data-node="d" data-state="unreached"/);
    expect(new Set(o.edgeIds)).toEqual(new Set(['ab', 'bc']));
    expect(new Set(o.nodeIds)).toEqual(new Set(['a', 'b', 'c', 'd']));
  });

  it('writes nothing a device said as markup', () => {
    const o = overlaySvg({ ...pathReport, id: 'd"><script>x</script>' } as never, p, geometry, colours);
    expect(o.svg).not.toContain('<script>');
    expect(o.svg).not.toContain('<img');
    expect(o.svg).toContain('data-run="d&quot;&gt;&lt;script&gt;x&lt;/script&gt;"');
  });

  it('draws any other report: rings by severity, the link a finding is on, what was not checked, and the top cause', () => {
    const q = page('q', [device('n1', { label: 'SW1' }), device('n2', { label: 'SW2' })], [link('e1', 'n1', 'n2', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi1/0/1' })]);
    const report = {
      ...base,
      id: 'd2',
      path: null,
      findings: [finding('trunk|sw2', 'SW2', { fields: { interface: 'Gi1/0/1' } }), finding('fhrp|sw1', 'SW1'), finding('adv|sw1', 'SW1', { severity: 'warning' })],
      causes: [{ id: 'c', title: 'Trunk', severity: 'critical', confidence: 0.9, why: '', findings: ['trunk|sw2'], supporting: [], rulingOut: [] }],
      devices: [{ name: 'SW2', address: '', platform: '', reached: false, error: 'no route', commandsRun: 0, commandsFailed: 0 }],
    };
    const o = overlaySvg(report as never, q, { box: (id) => ({ n1: at.a, n2: at.b })[id], link: () => 'M100,30L300,30' }, colours);
    expect(o.svg).toContain('data-kind="findings"');
    expect(o.svg).toMatch(/class="cv-diag-linkmark" data-edge="e1" data-severity="critical"/);
    // Critical: two rings.
    expect(o.svg.match(/<g class="cv-diag-device" data-node="n1" data-severity="critical">(<rect[^>]*>){2}<\/g>/)).not.toBeNull();
    expect(o.svg).toMatch(/class="cv-diag-unchecked" data-node="n2"/);
    expect(o.svg).toContain('not checked');
    expect(o.svg).toContain('data-region="diagnosis-cause"');
    expect(o.edgeIds).toEqual(['e1']);
  });

  it('draws nothing for a report about devices this page does not have', () => {
    const empty = page('e', [device('z', { label: 'ELSEWHERE' })]);
    expect(overlaySvg(pathReport as never, empty, geometry, colours).svg).toBe('');
  });
});
