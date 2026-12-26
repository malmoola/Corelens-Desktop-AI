import { describe, expect, it } from 'vitest';

import { pageView, pageViewNodes } from './pageView';
import { printedPage } from './printedPage';
import type { Layer } from './layers';
import type { TopoEdge, TopoNode } from '../state/store';

const device = (id: string, x: number, y: number, over: Record<string, unknown> = {}): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x, y },
    data: {
      label: id, deviceType: 'access-switch', tags: [], addresses: [],
      locked: false, maintenance: false, showDetails: true,
      ...over,
    },
  }) as TopoNode;

const link = (id: string, source: string, target: string): TopoEdge =>
  ({ id, source, target, data: {} }) as TopoEdge;

const layers: Layer[] = [
  { id: 'base', name: 'Base', visible: true, locked: false },
  { id: 'hidden', name: 'Hidden', visible: false, locked: false, print: false },
];

describe('the objects of the page as looked at, without its links', () => {
  const nodes = [
    device('a', 40, 10, { site: 'HQ' }),
    device('b', 10, 50, { site: 'HQ' }),
    device('c', 300, 0),
    device('d', 0, 0, { site: 'HQ', layers: ['hidden'] }),
    device('e', 500, 0, { layers: ['hidden'] }),
  ];
  const edges = [link('ab', 'a', 'b'), link('ac', 'a', 'c'), link('ce', 'c', 'e')];

  it('are the objects pageView draws, folded boxes and hidden views included', () => {
    for (const folded of [new Set<string>(), new Set(['site:HQ'])]) {
      for (const printing of [false, true]) {
        const canvas = { layers, hideManagement: false };
        expect(pageViewNodes(nodes, canvas, folded, printing)).toEqual(pageView(nodes, edges, canvas, folded, printing).nodes);
      }
    }
  });

  it('put a folded site\'s box where its shown members are, wherever they have been moved', () => {
    const moved = nodes.map((n) => (n.id === 'b' ? { ...n, position: { x: -20, y: 70 } } : n));
    const box = pageViewNodes(moved, { layers }, new Set(['site:HQ']), false).find((n) => n.id === 'collapsed:site:HQ');
    // The member on a hidden view is not in the box, so does not place it.
    expect(box?.position).toEqual({ x: -20, y: 10 });
  });
});

describe('a page that hides its logical links', () => {
  const nodes = [device('a', 0, 0), device('b', 100, 0)];
  const of = (id: string, data: object) => ({ ...link(id, 'a', 'b'), data }) as TopoEdge;
  const edges = [of('cable', {}), of('l3', { layer3: true }), of('tunnel', { overlay: true }), of('mgmt', { linkKind: 'management' })];
  const ids = (list: TopoEdge[]) => list.map((e) => e.id);

  it('draws and exports its cables alone, with every device', () => {
    const view = pageView(nodes, edges, { hideLogical: true }, new Set(), false);
    expect(ids(view.edges)).toEqual(['cable', 'mgmt']);
    expect(view.nodes).toHaveLength(2);
    const canvas = { hideLogical: true } as Parameters<typeof printedPage>[0]['canvas'];
    expect(ids(printedPage({ nodes, edges, canvas }).edges)).toEqual(['cable', 'mgmt']);
  });

  it('hides them apart from the management links, and shows all when neither is hidden', () => {
    expect(ids(pageView(nodes, edges, { hideManagement: true }, new Set(), false).edges)).toEqual(['cable', 'l3', 'tunnel']);
    expect(ids(pageView(nodes, edges, { hideManagement: true, hideLogical: true }, new Set(), false).edges)).toEqual(['cable']);
    expect(pageView(nodes, edges, {}, new Set(), false).edges).toBe(edges);
  });
});
