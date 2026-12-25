import { describe, expect, it } from 'vitest';

import { collapseLabel, foldedCount, hiddenByAll, hiddenByCollapsing, worthCollapsing } from './collapseBranch';
import type { TopoEdge, TopoNode } from '../state/store';

/** A device as the diagram actually holds one — with its type, which is what
 *  tells the hierarchy which way is up. */
const node = (id: string, deviceType = 'endpoint'): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label: id, deviceType } }) as unknown as TopoNode;

const link = (a: string, b: string): TopoEdge => ({ id: `${a}-${b}`, source: a, target: b }) as TopoEdge;

/**
 * The operator's shape: a core, two distribution switches, access points
 * under each, and a firewall above the core.
 *
 *            fw
 *            |
 *           core
 *          /    \
 *      dist1     dist2
 *      /   \       |
 *    ap1   ap2    ap3
 */
const nodes = [
  node('fw', 'firewall'),
  node('core', 'core-switch'),
  node('dist1', 'distribution-switch'),
  node('dist2', 'distribution-switch'),
  node('ap1', 'access-point'),
  node('ap2', 'access-point'),
  node('ap3', 'access-point'),
];
const edges = [
  link('fw', 'core'),
  link('core', 'dist1'),
  link('core', 'dist2'),
  link('dist1', 'ap1'),
  link('dist1', 'ap2'),
  link('dist2', 'ap3'),
];

describe('collapsing a branch', () => {
  it('folds what hangs below, and nothing above', () => {
    // The whole point: collapsing an access switch must not swallow the core.
    expect([...hiddenByCollapsing('dist1', nodes, edges)].sort()).toEqual(['ap1', 'ap2']);
    expect([...hiddenByCollapsing('dist2', nodes, edges)].sort()).toEqual(['ap3']);
  });

  it('keeps the collapsed device itself on the page', () => {
    expect(hiddenByCollapsing('dist1', nodes, edges).has('dist1')).toBe(false);
  });

  it('folds the whole network below the core, but not the firewall above it', () => {
    expect([...hiddenByCollapsing('core', nodes, edges)].sort()).toEqual(
      ['ap1', 'ap2', 'ap3', 'dist1', 'dist2'],
    );
    expect(hiddenByCollapsing('core', nodes, edges).has('fw')).toBe(false);
  });

  it('holds nothing when the device is a leaf', () => {
    expect(hiddenByCollapsing('ap1', nodes, edges).size).toBe(0);
    expect(worthCollapsing('ap1', nodes, edges)).toBe(false);
    expect(worthCollapsing('dist1', nodes, edges)).toBe(true);
  });

  it('does not fold a device that has another way round', () => {
    // A ring: ap1 also reaches the core directly, so it is not hanging off
    // dist1 — it is beside it, and folding it would hide a live path.
    const ring = [...edges, link('ap1', 'core')];
    expect([...hiddenByCollapsing('dist1', nodes, ring)]).toEqual(['ap2']);
  });

  it('counts what it is holding, for the badge', () => {
    expect(foldedCount('dist1', nodes, edges)).toBe(2);
    expect(foldedCount('core', nodes, edges)).toBe(5);
    expect(foldedCount('fw', nodes, edges)).toBe(6);
  });

  describe('several collapsed at once', () => {
    it('adds up', () => {
      expect([...hiddenByAll(['dist1', 'dist2'], nodes, edges)].sort()).toEqual(['ap1', 'ap2', 'ap3']);
    });

    it('keeps every collapsed device visible, even one inside another branch', () => {
      // dist1 is inside what core folds away. Collapsing both must not hide
      // dist1 itself, or there is nothing left to click to get it back.
      const hidden = hiddenByAll(['core', 'dist1'], nodes, edges);
      expect(hidden.has('core')).toBe(false);
      expect(hidden.has('dist1')).toBe(false);
      expect(hidden.has('ap1')).toBe(true);
      expect(hidden.has('ap3')).toBe(true);
    });

    it('is the same however the ids are ordered', () => {
      expect([...hiddenByAll(['core', 'dist1'], nodes, edges)].sort()).toEqual(
        [...hiddenByAll(['dist1', 'core'], nodes, edges)].sort(),
      );
    });
  });

  describe('the shapes that would otherwise crash or mislead', () => {
    it('answers nothing for a device that is not on the page', () => {
      expect(hiddenByCollapsing('nowhere', nodes, edges).size).toBe(0);
      expect(hiddenByAll(['nowhere'], nodes, edges).size).toBe(0);
    });

    it('answers nothing on an empty diagram', () => {
      expect(hiddenByCollapsing('a', [], []).size).toBe(0);
    });

    it('holds nothing when a device is the only thing on the page', () => {
      expect(hiddenByCollapsing('only', [node('only', 'core-switch')], []).size).toBe(0);
    });

    it('does not fold an island that was never joined to it', () => {
      // Two separate diagrams on one page: collapsing in one must not take
      // the other with it.
      const islands = [...nodes, node('other1', 'access-switch'), node('other2', 'endpoint')];
      const joined = [...edges, link('other1', 'other2')];
      const hidden = hiddenByCollapsing('dist1', islands, joined);
      expect(hidden.has('other1')).toBe(false);
      expect(hidden.has('other2')).toBe(false);
      expect([...hidden].sort()).toEqual(['ap1', 'ap2']);
    });

    it('ignores a link to something that is not on the page', () => {
      const dangling = [...edges, link('dist1', 'ghost')];
      expect([...hiddenByCollapsing('dist1', nodes, dangling)].sort()).toEqual(['ap1', 'ap2']);
    });
  });

  it('says what will happen, both ways round', () => {
    expect(collapseLabel('dist1', nodes, edges, new Set())).toBe('Collapse — 2 devices');
    expect(collapseLabel('dist2', nodes, edges, new Set())).toBe('Collapse — 1 device');
    expect(collapseLabel('dist1', nodes, edges, new Set(['dist1']))).toBe('Expand — 2 devices hidden');
  });
});

describe('a branch that holds shapes', () => {
  const drawn = [...nodes, node('box', 'rectangle')];
  const joined = [...edges, link('dist1', 'box')];

  it('does not count a shape as a device, and says it is folded too', () => {
    expect(foldedCount('dist1', drawn, joined)).toBe(2);
    expect(collapseLabel('dist1', drawn, joined, new Set())).toBe('Collapse — 2 devices, 1 shape');
  });

  it('is offered where shapes are all it holds, in words that say so', () => {
    const only = [node('fw', 'firewall'), node('acc', 'access-switch'), node('box', 'rectangle')];
    const lines = [link('fw', 'acc'), link('acc', 'box')];
    expect(foldedCount('acc', only, lines)).toBe(0);
    expect(worthCollapsing('acc', only, lines)).toBe(true);
    expect(collapseLabel('acc', only, lines, new Set())).toBe('Collapse — 1 shape');
    expect(collapseLabel('acc', only, lines, new Set(['acc']))).toBe('Expand — 1 shape hidden');
  });
});

describe('a large estate', () => {
  /** What folds below a device, said the plain way: each way out of it is
   *  walked to its end, and folds when nothing down it is as high as the
   *  device or higher. */
  const plain = (id: string, ns: TopoNode[], es: TopoEdge[]): Set<string> => {
    const kinds = ['firewall', 'core-switch', 'distribution-switch', 'access-switch'];
    const tier = (x: string) => {
      const type = (ns.find((n) => n.id === x)!.data as { deviceType: string }).deviceType;
      const at = kinds.indexOf(type);
      return at < 0 ? kinds.length : at;
    };
    const near = new Map<string, string[]>();
    for (const e of es) {
      near.set(e.source, [...(near.get(e.source) ?? []), e.target]);
      near.set(e.target, [...(near.get(e.target) ?? []), e.source]);
    }
    const hidden = new Set<string>();
    const claimed = new Set([id]);
    for (const first of near.get(id) ?? []) {
      if (claimed.has(first)) continue;
      const branch: string[] = [];
      const queue = [first];
      claimed.add(first);
      let above = false;
      while (queue.length) {
        const at = queue.pop()!;
        branch.push(at);
        if (tier(at) <= tier(id)) above = true;
        for (const next of near.get(at) ?? []) {
          if (next === id || claimed.has(next)) continue;
          claimed.add(next);
          queue.push(next);
        }
      }
      if (!above) for (const x of branch) hidden.add(x);
    }
    return hidden;
  };

  // Two cores joined to each other, four distribution switches each on
  // both, access switches on two distribution switches each (so rings), a
  // few endpoints under every access switch, and one access switch with a
  // way back up through a second firewall.
  const ns: TopoNode[] = [node('fw', 'firewall'), node('fw2', 'firewall'), node('c1', 'core-switch'), node('c2', 'core-switch')];
  const es: TopoEdge[] = [link('fw', 'c1'), link('fw', 'c2'), link('c1', 'c2')];
  for (let d = 0; d < 4; d += 1) {
    ns.push(node(`d${d}`, 'distribution-switch'));
    es.push(link('c1', `d${d}`), link('c2', `d${d}`));
    for (let a = 0; a < 6; a += 1) {
      const sw = `d${d}a${a}`;
      ns.push(node(sw, 'access-switch'));
      es.push(link(`d${d}`, sw));
      if (a % 3 === 0) es.push(link(`d${(d + 1) % 4}`, sw));
      for (let h = 0; h < 4; h += 1) {
        ns.push(node(`${sw}h${h}`));
        es.push(link(sw, `${sw}h${h}`));
      }
    }
  }
  es.push(link('d2a1h0', 'fw2'));

  it('folds below every device what walking each way out to its end folds', () => {
    for (const n of ns) {
      expect([...hiddenByCollapsing(n.id, ns, es)].sort(), n.id).toEqual([...plain(n.id, ns, es)].sort());
    }
  });

  it('folds an access switch\'s endpoints and nothing above it', () => {
    expect([...hiddenByCollapsing('d0a1', ns, es)].sort()).toEqual(['d0a1h0', 'd0a1h1', 'd0a1h2', 'd0a1h3']);
    // The one whose endpoint leads back up to a firewall keeps that way open.
    expect([...hiddenByCollapsing('d2a1', ns, es)].sort()).toEqual(['d2a1h1', 'd2a1h2', 'd2a1h3']);
  });
});
