import { describe, expect, it } from 'vitest';

import type { ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { DeviceType } from '../types/domain';
import { holdersBelow, lowestHolders } from './clusters';
import { foldsFor, nodeIdsByName, pagesFor, pathOnPage, type DiagnosisLeg, type PathStep } from './diagnosisOverlay';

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

  it('draws a hop on the outermost of folds made by hand, opening nothing that would not show it', () => {
    const { nodes, edges } = fan();
    const out = foldsFor(['dist', 'acc3'], nodes, edges, { manual: ['core'], auto: ['dist'], folded: new Set() });
    expect(out.open).toEqual([]);
    expect([...out.onChip]).toEqual([
      ['dist', 'core'],
      ['acc3', 'core'],
    ]);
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
