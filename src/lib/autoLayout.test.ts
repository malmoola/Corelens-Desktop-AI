import { describe, expect, it } from 'vitest';

import { arrangementMark, forceLayout, orthogonalLayout, radialLayout, type LayoutEdge, type LayoutNode, type Positions } from './autoLayout';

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

describe('radial layout', () => {
  it('puts the best-connected device in the middle and the rest on rings by distance', () => {
    const { nodes, edges } = star();
    const p = radialLayout(nodes, edges);
    const c = centreOf(p, 'core');
    const r = (id: string) => Math.hypot(centreOf(p, id).x - c.x, centreOf(p, id).y - c.y);
    const accR = r('acc0');
    for (let i = 0; i < 6; i++) {
      expect(r(`acc${i}`)).toBeCloseTo(accR, 0);
      expect(r(`host${i}`)).toBeGreaterThan(accR + 100);
    }
    expect(noOverlaps(p)).toBe(true);
  });

  it('keeps a host near the switch it hangs off', () => {
    const { nodes, edges } = star();
    const p = radialLayout(nodes, edges);
    const c = centreOf(p, 'core');
    const angle = (id: string) => Math.atan2(centreOf(p, id).y - c.y, centreOf(p, id).x - c.x);
    for (let i = 0; i < 6; i++) {
      const diff = Math.abs(((angle(`host${i}`) - angle(`acc${i}`) + 3 * Math.PI) % (2 * Math.PI)) - Math.PI);
      expect(diff, `host${i}`).toBeLessThan(0.6);
    }
  });
});

describe('radial layout of a crowded level', () => {
  /** One switch with `count` devices on it, as placed on a lattice. */
  const hub = (count: number) => {
    const nodes = [node('hub', 0, 0)];
    const edges: LayoutEdge[] = [];
    for (let i = 0; i < count; i++) {
      nodes.push(node(`leaf${String(i).padStart(3, '0')}`, (i % 20) * 200, 200 + Math.floor(i / 20) * 200));
      edges.push(link('hub', `leaf${String(i).padStart(3, '0')}`));
    }
    return { nodes, edges };
  };
  const span = (p: Positions) => {
    const xs = [...p.values()].map((v) => v.x);
    const ys = [...p.values()].map((v) => v.y);
    return { w: Math.max(...xs) - Math.min(...xs) + 76, h: Math.max(...ys) - Math.min(...ys) + 76 };
  };
  const radii = (p: Positions) => {
    const c = centreOf(p, 'hub');
    return [...p.keys()].filter((id) => id !== 'hub').map((id) => Math.round(Math.hypot(centreOf(p, id).x - c.x, centreOf(p, id).y - c.y)));
  };

  it('keeps as many devices as a ring holds on one ring, as it always has', () => {
    for (const count of [6, 20, 64]) {
      const { nodes, edges } = hub(count);
      const p = radialLayout(nodes, edges, 180);
      const r = radii(p);
      const want = Math.max(180, (count * 180) / (2 * Math.PI));
      // To the pixel a device is placed on.
      for (const one of r) expect(Math.abs(one - want), `${count} devices`).toBeLessThanOrEqual(2);
    }
  });

  it('sets five hundred devices on one switch out on rings inside one another, not on one ring 28,000 px across', () => {
    const { nodes, edges } = hub(500);
    const p = radialLayout(nodes, edges, 180);
    const { w, h } = span(p);
    // Room for five hundred devices 180 px apart is a disc some 4,000 px
    // across; one ring of them was 28,700.
    expect(w, 'width').toBeLessThan(5500);
    expect(h, 'height').toBeLessThan(5500);
    expect(Math.max(w, h) / Math.min(w, h)).toBeLessThan(1.1);
    expect(noOverlaps(p)).toBe(true);
    // Rings a step apart, none holding more than fit round it a spacing apart.
    const byRing = new Map<number, number>();
    for (const r of radii(p)) {
      const ring = Math.round(r / 180);
      expect(Math.abs(r - ring * 180)).toBeLessThanOrEqual(1);
      byRing.set(ring, (byRing.get(ring) ?? 0) + 1);
    }
    expect(byRing.size).toBeGreaterThan(5);
    for (const [ring, held] of byRing) expect(held, `ring ${ring}`).toBeLessThanOrEqual(Math.floor(2 * Math.PI * ring));
  });

  it('keeps what hangs off one device in one sector of the band', () => {
    // Four switches round a core, each with a hundred hosts.
    const nodes = [node('core', 0, 0)];
    const edges: LayoutEdge[] = [];
    for (let s = 0; s < 4; s++) {
      nodes.push(node(`sw${s}`, s * 300, 200));
      edges.push(link('core', `sw${s}`));
      for (let i = 0; i < 100; i++) {
        nodes.push(node(`h${s}-${String(i).padStart(3, '0')}`, i * 10, 400 + s * 100));
        edges.push(link(`sw${s}`, `h${s}-${String(i).padStart(3, '0')}`));
      }
    }
    const p = radialLayout(nodes, edges, 180);
    expect(noOverlaps(p)).toBe(true);
    expect(span(p).w).toBeLessThan(5500);
    const c = centreOf(p, 'core');
    const angle = (id: string) => Math.atan2(centreOf(p, id).y - c.y, centreOf(p, id).x - c.x);
    const turn = (a: number, b: number) => Math.abs(((a - b + 3 * Math.PI) % (2 * Math.PI)) - Math.PI);
    for (let s = 0; s < 4; s++) {
      // Every host of a switch within the quarter turn its switch is in the
      // middle of, give or take a place on the innermost ring, which holds
      // few devices a long way round from each other.
      const own = angle(`sw${s}`);
      for (let i = 0; i < 100; i++) expect(turn(angle(`h${s}-${String(i).padStart(3, '0')}`), own), `h${s}-${i}`).toBeLessThan(Math.PI / 4 + 0.3);
    }
  });
});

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

describe('the centre of a layout', () => {
  it('is the core even when an access switch has as many links', () => {
    // Five access switches, each with four hosts: every switch has five links,
    // the same as the core. The core is still the one fewest hops from all.
    const nodes = [node('core')];
    const edges: LayoutEdge[] = [];
    for (let i = 0; i < 5; i++) {
      nodes.push(node(`acc${i}`));
      edges.push(link('core', `acc${i}`));
      for (let j = 0; j < 4; j++) {
        nodes.push(node(`h${i}${j}`));
        edges.push(link(`acc${i}`, `h${i}${j}`));
      }
    }
    const radial = radialLayout(nodes, edges);
    const c = centreOf(radial, 'core');
    const r = (id: string) => Math.hypot(centreOf(radial, id).x - c.x, centreOf(radial, id).y - c.y);
    for (let i = 0; i < 5; i++) expect(r(`acc${i}`)).toBeLessThan(r(`h${i}0`));
    // Only true with the core at the centre: every switch one ring out.
    for (let i = 1; i < 5; i++) expect(r(`acc${i}`)).toBeCloseTo(r('acc0'), 0);
    const grid = orthogonalLayout(nodes, edges);
    expect(Math.min(...[...grid.values()].map((v) => v.y))).toBe(grid.get('core')!.y);
    expect([...grid.values()].filter((v) => v.y === grid.get('core')!.y)).toHaveLength(1);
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

describe('orthogonal layout', () => {
  it('puts each hop from the centre on its own row, and a device under what it hangs off', () => {
    const { nodes, edges } = star();
    const p = orthogonalLayout(nodes, edges);
    const core = p.get('core')!;
    for (let i = 0; i < 6; i++) {
      const acc = p.get(`acc${i}`)!;
      const host = p.get(`host${i}`)!;
      expect(acc.y, `acc${i}`).toBeGreaterThan(core.y);
      expect(host.y, `host${i}`).toBeGreaterThan(acc.y);
      expect(host.x, `host${i} under acc${i}`).toBe(acc.x);
    }
    expect(new Set([...p.values()].map((v) => v.y)).size).toBe(3);
    expect(noOverlaps(p)).toBe(true);
  });

  it('wraps a switch’s hosts into a block under it rather than one long row', () => {
    const nodes = [node('core')];
    const edges: LayoutEdge[] = [];
    for (let i = 0; i < 5; i++) {
      nodes.push(node(`acc${i}`));
      edges.push(link('core', `acc${i}`));
      for (let j = 0; j < 4; j++) {
        nodes.push(node(`h${i}${j}`));
        edges.push(link(`acc${i}`, `h${i}${j}`));
      }
    }
    const p = orthogonalLayout(nodes, edges);
    const columns = new Set([...p.values()].map((v) => v.x)).size;
    expect(columns).toBeLessThanOrEqual(10);
    // Each switch's hosts are within its own block: at most a column either side.
    const step = Math.min(...[...p.values()].map((v) => v.x).filter((x, _, all) => x !== Math.min(...all)).map((x) => x - Math.min(...[...p.values()].map((v) => v.x))));
    for (let i = 0; i < 5; i++) {
      for (let j = 0; j < 4; j++) expect(Math.abs(p.get(`h${i}${j}`)!.x - p.get(`acc${i}`)!.x), `h${i}${j}`).toBeLessThanOrEqual(step);
    }
    expect(noOverlaps(p)).toBe(true);
  });

  it('leaves a locked device where it is and its cell free', () => {
    const nodes = [node('a'), node('b'), node('c'), node('d'), node('fixed', 0, 0, true)];
    const p = orthogonalLayout(nodes, [link('a', 'b')]);
    expect(p.has('fixed')).toBe(false);
    for (const at of p.values()) expect(Math.abs(at.x) < 76 && Math.abs(at.y) < 76).toBe(false);
  });
});

describe('every layout', () => {
  it('lands the same way twice', () => {
    const { nodes, edges } = star();
    for (const layout of [radialLayout, forceLayout, orthogonalLayout]) {
      expect(layout(nodes, edges)).toEqual(layout(nodes, edges));
    }
  });

  it('does nothing when everything is locked', () => {
    const nodes = [node('a', 0, 0, true), node('b', 5, 5, true)];
    for (const layout of [radialLayout, forceLayout, orthogonalLayout]) expect(layout(nodes, []).size).toBe(0);
  });
});
