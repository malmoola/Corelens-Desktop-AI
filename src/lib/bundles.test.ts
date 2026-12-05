import { describe, expect, it } from 'vitest';

import { FOLD_AT, foldsOf, worstStatus, type FoldLink, type FoldNode } from './bundles';
import { canvasShapeOf, layoutLinks } from './linkLayout';

const dev = (id: string, x = 0, extra: Record<string, unknown> = {}): FoldNode & { position: { x: number; y: number }; width: number; height: number } => ({
  id, type: 'device', position: { x, y: 0 }, width: 76, height: 76,
  data: { label: id, deviceType: 'router', tags: [], addresses: [], ...extra },
});
const link = (id: string, source: string, target: string, data: Record<string, unknown> = {}): FoldLink => ({ id, source, target, data: { ...data } });
const byId = (...nodes: FoldNode[]) => new Map(nodes.map((n) => [n.id, n]));

describe('parallel links folded into one', () => {
  const nodes = byId(dev('a'), dev('b', 300));

  it('folds three or more links between one pair, in either direction', () => {
    expect(FOLD_AT).toBe(3);
    expect(foldsOf([link('1', 'a', 'b'), link('2', 'b', 'a')], nodes)).toEqual([]);
    const folds = foldsOf([link('1', 'a', 'b'), link('2', 'b', 'a'), link('3', 'a', 'b')], nodes);
    expect(folds).toEqual([{ id: 'fold:a|b', a: 'a', b: 'b', members: ['1', '2', '3'], middle: '2' }]);
  });

  it('never folds a port-channel, a link placed by hand, one on a named port, or a leader', () => {
    const three = (extra: Record<string, unknown>) => [link('1', 'a', 'b'), link('2', 'a', 'b'), link('3', 'a', 'b', extra)];
    expect(foldsOf(three({ notes: '2 bundled ports: Gi0/1, Gi0/2' }), nodes)).toEqual([]);
    expect(foldsOf(three({ linkKind: 'bundle' }), nodes)).toEqual([]);
    expect(foldsOf(three({ sourceAnchor: { x: 1, y: 0.5 } }), nodes)).toEqual([]);
    expect(foldsOf(three({ kind: 'leader' }), nodes)).toEqual([]);
    const ported = byId(dev('a', 0, { portCount: 8 }), dev('b', 300));
    expect(foldsOf(three({ sourcePortLabel: 'Port 3' }), ported)).toEqual([]);
    // A label that names no port the device has is only a label.
    expect(foldsOf(three({ sourcePortLabel: 'uplink' }), nodes)).toHaveLength(1);
  });

  it('never folds crawled links on named ports, though their devices were given no port count', () => {
    // A crawl names the ports at each end and sets no port count.
    const crawled = [
      link('1', 'a', 'b', { sourcePortLabel: 'Gi1/0/1', targetPortLabel: 'Gi1/0/1' }),
      link('2', 'a', 'b', { sourcePortLabel: 'Gi1/0/2', targetPortLabel: 'Gi1/0/2' }),
      link('3', 'a', 'b', { sourcePortLabel: 'Gi1/0/3', targetPortLabel: 'Gi1/0/3' }),
    ];
    expect(foldsOf(crawled, nodes)).toEqual([]);
  });

  it('does not fold links of different kinds together', () => {
    const mixed = [link('1', 'a', 'b'), link('2', 'a', 'b'), link('3', 'a', 'b', { linkKind: 'tunnel' })];
    expect(foldsOf(mixed, nodes)).toEqual([]);
  });

  it('leaves a group drawn one by one when it was opened, or a member is selected or on a diagnosis', () => {
    const three = [link('1', 'a', 'b'), link('2', 'a', 'b'), link('3', 'a', 'b')];
    expect(foldsOf(three, nodes, new Set(['fold:a|b']))).toEqual([]);
    expect(foldsOf(three, nodes, new Set(), new Set(['3']))).toEqual([]);
    expect(foldsOf(three, nodes, new Set(['fold:x|y']), new Set(['9']))).toHaveLength(1);
  });

  it('gives the same folds for the same links', () => {
    const three = [link('1', 'a', 'b'), link('2', 'a', 'b'), link('3', 'a', 'b'), link('4', 'b', 'c'), link('5', 'c', 'b'), link('6', 'b', 'c')];
    const n = byId(dev('a'), dev('b', 300), dev('c', 600));
    expect(foldsOf(three, n)).toEqual(foldsOf([...three], n));
    expect(foldsOf(three, n).map((f) => f.id)).toEqual(['fold:a|b', 'fold:b|c']);
  });

  it('is coloured by its worst member', () => {
    expect(worstStatus(['healthy', 'down', 'warning'])).toBe('down');
    expect(worstStatus(['healthy', 'warning'])).toBe('warning');
    expect(worstStatus(['unknown', 'healthy'])).toBe('healthy');
    expect(worstStatus([])).toBe('unknown');
  });

  it('is drawn along its middle member, whose ends are where the layout put them', () => {
    const a = dev('a');
    const b = dev('b', 300);
    const edges = [link('1', 'a', 'b'), link('2', 'a', 'b'), link('3', 'a', 'b')];
    const lay = layoutLinks([a, b] as never, edges as never, { shapeOf: canvasShapeOf('glyph') });
    const [fold] = foldsOf(edges, byId(a, b));
    expect(fold!.middle).toBe('2');
    // The middle one of three ends meets the ring where a single link would.
    const mid = lay.get(fold!.middle)!;
    expect(mid.s.y).toBeCloseTo(38, 0);
    expect(mid.t.y).toBeCloseTo(38, 0);
  });
});
