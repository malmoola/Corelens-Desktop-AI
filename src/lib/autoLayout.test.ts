import { describe, expect, it } from 'vitest';

import { arrangementMark, forceLayout, type LayoutEdge, type LayoutNode, type Positions } from './autoLayout';

const node = (id: string, x = 0, y = 0, locked = false): LayoutNode => ({ id, x, y, width: 76, height: 76, locked });
const link = (source: string, target: string): LayoutEdge => ({ source, target });

/** A star: one core, six access switches, each with a host. */
const star = () => {
  const nodes = [node('core', 0, 0)];
  const edges: LayoutEdge[] = [];
  for (let i = 0; i < 6; i++) {
    nodes.push(node(`acc${i}`, i * 90, 200), node(`host${i}`, i * 90, 400));
    edges.push(link('core', `acc${i}`), link(`acc${i}`, `host${i}`));
  }
  return { nodes, edges };
};

const centreOf = (p: Positions, id: string) => {
  const at = p.get(id)!;
  return { x: at.x + 38, y: at.y + 38 };
};
const noOverlaps = (p: Positions) => {
  const list = [...p.values()];
  for (let i = 0; i < list.length; i++) {
    for (let j = i + 1; j < list.length; j++) {
      if (Math.abs(list[i]!.x - list[j]!.x) < 76 && Math.abs(list[i]!.y - list[j]!.y) < 76) return false;
    }
  }
  return true;
};

describe('the mark of an arrangement', () => {
  it('is the same for the same devices, places and links, however the links are written', () => {
    const { nodes, edges } = star();
    const turned = [...edges].reverse().map((e) => link(e.target, e.source));
    expect(arrangementMark(nodes, edges)).toBe(arrangementMark(nodes, turned));
  });

  it('changes when a device moves, is locked, is added or loses a link', () => {
    const { nodes, edges } = star();
    const mark = arrangementMark(nodes, edges);
    expect(arrangementMark(nodes.map((n) => (n.id === 'host3' ? { ...n, x: n.x + 1 } : n)), edges)).not.toBe(mark);
    expect(arrangementMark(nodes.map((n) => (n.id === 'host3' ? { ...n, locked: true } : n)), edges)).not.toBe(mark);
    expect(arrangementMark([...nodes, node('new', 5, 5)], edges)).not.toBe(mark);
    expect(arrangementMark(nodes, edges.slice(1))).not.toBe(mark);
    expect(arrangementMark(nodes, [...edges, link('host0', 'host1')])).not.toBe(mark);
  });
});

describe('force-directed layout', () => {
  it('pulls linked devices closer than unlinked ones and overlaps nothing', () => {
    const nodes = ['a', 'b', 'c', 'd', 'e', 'f'].map((id, i) => node(id, i * 10, 0));
    const edges = [link('a', 'b'), link('b', 'c'), link('d', 'e'), link('e', 'f')];
    const p = forceLayout(nodes, edges);
    const dist = (x: string, y: string) => Math.hypot(centreOf(p, x).x - centreOf(p, y).x, centreOf(p, x).y - centreOf(p, y).y);
    expect(dist('a', 'b')).toBeLessThan(dist('a', 'f'));
    expect(noOverlaps(p)).toBe(true);
  });

  it('separates devices stacked on the same spot, without randomness', () => {
    const nodes = ['a', 'b', 'c'].map((id) => node(id, 0, 0));
    const first = forceLayout(nodes, []);
    expect(noOverlaps(first)).toBe(true);
    expect(forceLayout(nodes, [])).toEqual(first);
  });

  it('holds a locked device still and does not return it', () => {
    const nodes = [node('fixed', 500, 500, true), node('a', 0, 0), node('b', 10, 0)];
    const p = forceLayout(nodes, [link('fixed', 'a'), link('fixed', 'b')]);
    expect(p.has('fixed')).toBe(false);
    expect(p.has('a')).toBe(true);
  });
});

describe('force-directed layout, asked for again', () => {
  const extent = (p: Positions) => {
    const xs = [...p.values()].map((v) => v.x);
    const ys = [...p.values()].map((v) => v.y);
    return { w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys) };
  };
  const moved = (nodes: LayoutNode[], p: Positions): LayoutNode[] => nodes.map((n) => ({ ...n, ...(p.get(n.id) ?? {}) }));

  /** A switch with sixty devices on it, another with twenty that is linked
   *  to nothing of the first, and six devices linked to nothing at all,
   *  as placed one after another on a 200 px lattice. */
  const twoSwitches = () => {
    const nodes: LayoutNode[] = [];
    const edges: LayoutEdge[] = [];
    const add = (id: string) => nodes.push(node(id, (nodes.length % 10) * 200, Math.floor(nodes.length / 10) * 200));
    add('big');
    for (let i = 0; i < 60; i++) {
      add(`b${i}`);
      edges.push(link('big', `b${i}`));
    }
    add('small');
    for (let i = 0; i < 20; i++) {
      add(`s${i}`);
      edges.push(link('small', `s${i}`));
    }
    for (let i = 0; i < 6; i++) add(`alone${i}`);
    return { nodes, edges };
  };

  it('keeps unlinked devices and separate parts beside the rest, and does not grow', () => {
    const { nodes, edges } = twoSwitches();
    const spacing = 220;
    const first = forceLayout(nodes, edges, spacing);
    expect(noOverlaps(first)).toBe(true);
    // Room for every device a `spacing` apart, several times over; what
    // drifted apart before was tens of thousands of pixels across.
    const room = 4 * spacing * Math.sqrt(nodes.length);
    expect(extent(first).w, 'width').toBeLessThan(room);
    expect(extent(first).h, 'height').toBeLessThan(room);
    // A device with no links is within a few spacings of some other device.
    for (let i = 0; i < 6; i++) {
      const me = centreOf(first, `alone${i}`);
      const nearest = Math.min(...[...first.keys()].filter((id) => id !== `alone${i}`).map((id) => Math.hypot(centreOf(first, id).x - me.x, centreOf(first, id).y - me.y)));
      expect(nearest, `alone${i}`).toBeLessThan(3 * spacing);
    }
    // Asked for again, and again, it stays the size it came to.
    let last = first;
    let at = nodes;
    for (let press = 2; press <= 4; press++) {
      at = moved(at, last);
      const next = forceLayout(at, edges, spacing);
      expect(extent(next).w, `width, press ${press}`).toBeLessThan(extent(last).w * 1.1 + 1);
      expect(extent(next).h, `height, press ${press}`).toBeLessThan(extent(last).h * 1.1 + 1);
      expect(noOverlaps(next)).toBe(true);
      last = next;
    }
    expect(extent(last).w).toBeLessThan(room);
    expect(extent(last).h).toBeLessThan(room);
  });

  it('brings in a diagram spread far wider than it needs', () => {
    // A switch and its forty devices, strewn tens of thousands of pixels
    // apart: one press is enough, and a second changes little.
    const nodes = [node('hub', 0, 0)];
    const edges: LayoutEdge[] = [];
    for (let i = 0; i < 40; i++) {
      nodes.push(node(`d${i}`, (i % 8) * 6000 - 20_000, Math.floor(i / 8) * 5000 + 3000));
      edges.push(link('hub', `d${i}`));
    }
    const first = forceLayout(nodes, edges);
    expect(noOverlaps(first)).toBe(true);
    expect(extent(first).w).toBeLessThan(4000);
    expect(extent(first).h).toBeLessThan(4000);
    const second = forceLayout(moved(nodes, first), edges);
    expect(extent(second).w).toBeLessThan(extent(first).w * 1.1 + 1);
    expect(extent(second).h).toBeLessThan(extent(first).h * 1.1 + 1);
  });

  it('keeps separate parts on the side of the largest they were on', () => {
    const nodes = [node('a', 0, 0), node('b', 300, 0), node('c', 150, 200), node('west', -9000, 100), node('east1', 7000, 0), node('east2', 7300, 100)];
    const edges = [link('a', 'b'), link('b', 'c'), link('c', 'a'), link('east1', 'east2')];
    const p = forceLayout(nodes, edges);
    const mid = (centreOf(p, 'a').x + centreOf(p, 'b').x + centreOf(p, 'c').x) / 3;
    expect(centreOf(p, 'west').x).toBeLessThan(mid);
    expect(centreOf(p, 'east1').x).toBeGreaterThan(mid);
    expect(mid - centreOf(p, 'west').x).toBeLessThan(1000);
    expect(centreOf(p, 'east1').x - mid).toBeLessThan(1000);
    expect(noOverlaps(p)).toBe(true);
  });

  it('gathers round what is locked without moving it', () => {
    const nodes = [node('fixed', 5000, 5000, true), node('a', 0, 0), node('b', 300, 0), node('alone', -4000, 9000)];
    const p = forceLayout(nodes, [link('a', 'b')]);
    expect(p.has('fixed')).toBe(false);
    for (const id of ['a', 'b', 'alone']) {
      expect(Math.hypot(centreOf(p, id).x - 5038, centreOf(p, id).y - 5038), id).toBeLessThan(1200);
    }
  });
});

describe('the mesh layout', () => {
  it('lands the same way twice', () => {
    const { nodes, edges } = star();
    expect(forceLayout(nodes, edges)).toEqual(forceLayout(nodes, edges));
  });

  it('does nothing when everything is locked', () => {
    const nodes = [node('a', 0, 0, true), node('b', 5, 5, true)];
    expect(forceLayout(nodes, []).size).toBe(0);
  });
});
