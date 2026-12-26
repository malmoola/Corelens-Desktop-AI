/**
 * A page made ready for a layout: what is laid out, what stays, and the
 * sections that hold what they held.
 */
import { describe, expect, it } from 'vitest';

import { hubLayout } from './hubLayout';
import { applied, sectionsOf } from './layoutChecks.fixture';
import { Ground, anyOverlap, clearOf } from './layoutPieces';
import { arrangePage, footprintsOf, kindOf, layoutLinks } from './layoutScope';
import { tierLayout } from './tierLayout';
import type { TopoEdge, TopoNode } from '../state/store';

const dev = (id: string, deviceType: string, x: number, y: number, over: Record<string, unknown> = {}): TopoNode =>
  ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...over } }) as unknown as TopoNode;
const zone = (id: string, x: number, y: number, width: number, height: number, over: Record<string, unknown> = {}): TopoNode =>
  ({ id, type: 'device', position: { x, y }, width, height, data: { label: id, deviceType: 'zone', tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...over } }) as unknown as TopoNode;
const link = (source: string, target: string): TopoEdge => ({ id: `${source}-${target}`, source, target, data: {} }) as unknown as TopoEdge;

/** A firewall over a core, two access switches under it, and a section of
 *  two servers with their switch. */
const page = (): { nodes: TopoNode[]; edges: TopoEdge[] } => ({
  nodes: [
    zone('servers', 560, 380, 400, 300),
    dev('fw', 'firewall', 300, 20),
    dev('core', 'core-switch', 310, 180),
    dev('acc-1', 'access-switch', 60, 420),
    dev('acc-2', 'access-switch', 260, 430),
    dev('srv-sw', 'access-switch', 700, 420),
    dev('srv-1', 'server', 620, 560),
    dev('srv-2', 'server', 820, 570),
  ],
  edges: [link('fw', 'core'), link('core', 'acc-1'), link('core', 'acc-2'), link('core', 'srv-sw'), link('srv-sw', 'srv-1'), link('srv-sw', 'srv-2')],
});

describe('a page laid out', () => {
  for (const [name, engine] of [['Arrange by layer', tierLayout], ['Hub and spoke', hubLayout]] as const) {
    it(`${name} keeps a section round exactly its devices, and no other in it`, () => {
      const { nodes, edges } = page();
      const done = arrangePage(nodes, edges, engine);
      expect(done.moved.size).toBeGreaterThan(0);
      const after = applied(nodes, done);
      expect(sectionsOf(after)).toEqual(sectionsOf(nodes));
      const feet = footprintsOf(after.filter((n) => n.id !== 'servers'), edges);
      expect(anyOverlap(after.filter((n) => feet.has(n.id)).map((n) => ({ at: n.position, foot: feet.get(n.id)! })))).toBe(false);
    });

    it(`${name} pressed again on a page of several sections moves nothing, and draws it the same wherever the sections stood`, () => {
      for (const [count, per] of [[2, 6], [3, 6], [4, 6], [5, 8], [6, 8], [8, 10], [12, 10]] as const) {
        const rooms = (place: (i: number) => { x: number; y: number }) => {
          const nodes = [dev('core', 'core-switch', 300, -500)];
          const edges: TopoEdge[] = [];
          for (let i = 0; i < count; i += 1) {
            const at = place(i);
            nodes.push(zone(`z${i}`, at.x, at.y, 900, 420, { label: `Room ${i + 1}` }));
            for (let j = 0; j < per; j += 1) {
              nodes.push(dev(`r${i}-${j}`, j ? 'endpoint' : 'access-switch', at.x + 60 + (j % 5) * 160, at.y + 60 + Math.floor(j / 5) * 160));
              edges.push(j ? link(`r${i}-0`, `r${i}-${j}`) : link('core', `r${i}-0`));
            }
          }
          return { nodes, edges };
        };
        const { nodes, edges } = rooms((i) => ({ x: i * 1100, y: 0 }));
        const first = arrangePage(nodes, edges, engine);
        expect(first.moved.size, `${count} sections`).toBeGreaterThan(0);
        expect(arrangePage(applied(nodes, first), edges, engine).moved.size, `${count} sections, pressed again`).toBe(0);
        const other = rooms((i) => ({ x: (count - i) * 1100, y: (i % 3) * 900 }));
        expect([...arrangePage(other.nodes, other.edges, engine).placed], `${count} sections standing elsewhere`).toEqual([...first.placed]);
      }
    });

    it(`${name} leaves the devices of a locked section where they are`, () => {
      const { nodes, edges } = page();
      const held = nodes.map((n) => (n.id === 'servers' ? zone('servers', 560, 380, 400, 300, { locked: true }) : n));
      const done = arrangePage(held, edges, engine);
      for (const id of ['srv-sw', 'srv-1', 'srv-2']) expect(done.moved.has(id), id).toBe(false);
      expect(done.frames.has('servers')).toBe(false);
      expect(sectionsOf(applied(held, done))).toEqual(sectionsOf(held));
    });

    it(`${name} does not move a locked device or one placed by hand, and says how many there are`, () => {
      const { nodes, edges } = page();
      const some = nodes.map((n) => (n.id === 'acc-1' ? dev('acc-1', 'access-switch', 60, 420, { locked: true }) : n.id === 'acc-2' ? dev('acc-2', 'access-switch', 260, 430, { placedBy: 'hand' }) : n));
      const done = arrangePage(some, edges, engine);
      expect([done.locked, done.pinned]).toEqual([1, 1]);
      expect(done.moved.has('acc-1') || done.moved.has('acc-2')).toBe(false);
      expect(done.placed.has('acc-1') || done.placed.has('acc-2')).toBe(false);
    });
  }

  it('takes the selection for what to lay out when two or more devices are selected, and the page otherwise', () => {
    const { nodes, edges } = page();
    const two = nodes.map((n) => (n.id === 'acc-1' || n.id === 'acc-2' ? ({ ...n, selected: true } as TopoNode) : n));
    const done = arrangePage(two, edges, tierLayout);
    expect(done.scope).toBe('selection');
    expect([...done.placed.keys()].sort()).toEqual(['acc-1', 'acc-2']);
    const one = nodes.map((n) => (n.id === 'acc-1' ? ({ ...n, selected: true } as TopoNode) : n));
    expect(arrangePage(one, edges, tierLayout).scope).toBe('page');
  });

  it('starts a page at 80, 80', () => {
    const { nodes, edges } = page();
    const done = arrangePage(nodes, edges, tierLayout);
    const feet = footprintsOf(nodes, edges);
    const after = applied(nodes, done).filter((n) => n.id !== 'servers');
    expect(Math.min(...after.map((n) => n.position.y))).toBe(80);
    expect(Math.round(Math.min(...after.map((n) => n.position.x + (76 - Math.max(76, feet.get(n.id)!.labelW)) / 2)))).toBeGreaterThanOrEqual(79);
  });

  it('places devices that stand nowhere yet clear of what is drawn, and in no section', () => {
    const { nodes, edges } = page();
    // Three new devices, given the place of the servers' section to begin with.
    const fresh = [dev('new-1', 'core-switch', 700, 450), dev('new-2', 'access-switch', 700, 450), dev('new-3', 'access-switch', 700, 450)];
    const all = [...nodes, ...fresh];
    const ids = new Set(fresh.map((n) => n.id));
    const done = arrangePage(all, [...edges, link('new-1', 'new-2'), link('new-1', 'new-3')], tierLayout, { only: ids, othersStay: true, unplaced: ids, origin: { x: 60, y: 900 } });
    expect([...done.placed.keys()].sort()).toEqual(['new-1', 'new-2', 'new-3']);
    expect(done.frames.size).toBe(0);
    const after = applied(all, done);
    const where = sectionsOf(after);
    for (const id of ids) expect(where.get(id)).toBe('');
    expect(Math.min(...fresh.map((n) => done.placed.get(n.id)!.y))).toBe(900);
    // The new core over its two switches.
    expect(done.placed.get('new-1')!.y).toBeLessThan(done.placed.get('new-2')!.y);
    expect(done.placed.get('new-2')!.y).toBe(done.placed.get('new-3')!.y);
  });
});

describe('what a device is, for a layout', () => {
  const data = (over: Record<string, unknown>) => ({ label: 'SW', deviceType: 'core-switch', tags: [], addresses: [], ...over }) as never;

  it('reads a switch a discovery drew without learning its part as a device of no known kind', () => {
    expect(kindOf(data({ tags: ['discovered'] }))).toBe('generic');
    expect(kindOf(data({ tags: ['seen-only'] }))).toBe('generic');
  });

  it('leaves a switch whose part is known, or that somebody drew, the kind it has', () => {
    expect(kindOf(data({ tags: ['discovered'], role: 'core' }))).toBe('core-switch');
    expect(kindOf(data({}))).toBe('core-switch');
    expect(kindOf(data({ deviceType: 'access-switch', tags: ['discovered'] }))).toBe('access-switch');
  });

  it('so that a discovered page is not arranged upside down: unknown switches under the switch that feeds them', () => {
    // As a discovery writes them: every switch with the core symbol, the
    // real core known by its part.
    const nodes = [
      dev('fw', 'firewall', 0, 0, { data: { label: 'FW', deviceType: 'firewall', tags: ['discovered'], addresses: [] } }),
      dev('core', 'core-switch', 0, 0, { data: { label: 'CORE', deviceType: 'core-switch', role: 'core', tags: ['discovered'], addresses: [] } }),
      ...['a', 'b', 'c'].map((k) => dev(`sw-${k}`, 'core-switch', 0, 0, { data: { label: `SW-${k}`, deviceType: 'core-switch', tags: ['discovered'], addresses: [] } })),
    ];
    const edges = [link('fw', 'core'), ...['a', 'b', 'c'].map((k) => link('core', `sw-${k}`))];
    const done = arrangePage(nodes, edges, tierLayout);
    const y = (id: string) => done.placed.get(id)!.y;
    expect(y('fw')).toBeLessThan(y('core'));
    for (const k of ['a', 'b', 'c']) expect(y(`sw-${k}`)).toBeGreaterThan(y('core'));
  });
});

describe('a clear place for a piece', () => {
  const ground = () => {
    const g = new Ground();
    // Something where the piece was asked for, and the drawing's far edges.
    g.add({ x: 0, y: 0, w: 100, h: 100 });
    g.add({ x: -2000, y: 0, w: 10, h: 10 });
    g.add({ x: 2000, y: 0, w: 10, h: 10 });
    g.add({ x: 0, y: 3000, w: 10, h: 10 });
    return g;
  };

  it('is where it was asked for when nothing stands there', () => {
    expect(clearOf([{ x: 400, y: 400, w: 100, h: 100 }], ground())).toEqual({ x: 0, y: 0 });
  });

  it('is the nearest one: along before down, and to the left when that is nearer', () => {
    // Asked for a little left of what is in the way: left is nearer.
    const left = clearOf([{ x: -40, y: 0, w: 100, h: 100 }], ground());
    expect(left.y).toBe(0);
    expect(left.x).toBeLessThan(0);
    // A little right of it: right is.
    const right = clearOf([{ x: 40, y: 0, w: 100, h: 100 }], ground());
    expect(right.y).toBe(0);
    expect(right.x).toBeGreaterThan(0);
    expect(Math.abs(right.x)).toBeLessThanOrEqual(144);
  });

  it('is inside the drawing sooner than a little nearer and outside it', () => {
    const g = new Ground();
    g.add({ x: 0, y: 0, w: 300, h: 100 });
    g.add({ x: 1500, y: 0, w: 10, h: 10 });
    // Asked for at the left edge of everything: left would be nearer, and
    // would make the drawing wider.
    const at = clearOf([{ x: 60, y: 0, w: 100, h: 100 }], g);
    expect(at.x).toBeGreaterThan(0);
    // Unless the layout would sooner have the wider drawing.
    expect(clearOf([{ x: 60, y: 0, w: 100, h: 100 }], g, 0).x).toBeLessThan(0);
  });
});

describe('the way a route goes and the way out', () => {
  const node = (id: string, deviceType: string): TopoNode => ({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: id, deviceType, tags: [], addresses: [] } }) as unknown as TopoNode;
  const link = (id: string, source: string, target: string, data: Record<string, unknown> = {}): TopoEdge => ({ id, source, target, data }) as unknown as TopoEdge;
  const nodes = [node('way-out', 'internet'), node('pe', 'router'), node('edge', 'router'), node('core', 'core-switch')];
  const cables = [link('1', 'pe', 'way-out', { direction: 'forward' }), link('2', 'pe', 'edge'), link('3', 'edge', 'core')];
  const rows = (edges: TopoEdge[]) => {
    const { placed } = arrangePage(nodes, edges, tierLayout);
    return nodes.map((n) => n.id).sort((a, b) => placed.get(a)!.y - placed.get(b)!.y);
  };

  it('keeps a provider\u2019s router over the router whose networks it routes to', () => {
    const inside = link('4', 'pe', 'edge', { direction: 'forward', layer3: true });
    expect(layoutLinks(nodes, [inside])[0]!.direction).toBeUndefined();
    expect(rows([...cables, inside])).toEqual(['way-out', 'pe', 'edge', 'core']);
  });

  it('reads the way out off a layer-3 hop a default route goes by', () => {
    expect(layoutLinks(nodes, [link('4', 'edge', 'pe', { direction: 'forward', layer3: true, defaultRoute: true })])[0]!.direction).toBe('forward');
  });

  it('reads it off the note of a hop drawn before links said so', () => {
    const drawn = (notes: string) => layoutLinks(nodes, [link('4', 'edge', 'pe', { direction: 'forward', layer3: true, notes })])[0]!.direction;
    expect(drawn('Routes 192.0.2.0/24, 0.0.0.0/0 via this device.')).toBe('forward');
    expect(drawn('Routes ::/0 via this device.')).toBe('forward');
    expect(drawn('Routes 192.0.2.0/24, 10.0.0.0/8 via this device.')).toBeUndefined();
    expect(drawn('Routes 2001:db8::/0 via this device.')).toBeUndefined();
    expect(drawn('Was 0.0.0.0/0 until spring.')).toBeUndefined();
  });
});

describe('a cable on a port named like a management port', () => {
  const node = (id: string, deviceType: string): TopoNode => ({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: id, deviceType, tags: [], addresses: [] } }) as unknown as TopoNode;
  const cable = (source: string, target: string, sourcePortLabel: string, targetPortLabel: string): TopoEdge =>
    ({ id: `${source}-${target}`, source, target, data: { sourcePortLabel, targetPortLabel } }) as unknown as TopoEdge;

  it('still places a server whose own port is em1: only a switch\'s management port is out of band', () => {
    const nodes = [node('sw', 'access-switch'), node('srv', 'server'), node('fw', 'firewall')];
    const links = layoutLinks(nodes, [cable('srv', 'sw', 'em1', 'Gi1/0/5'), cable('fw', 'sw', 'mgmt', 'Gi1/0/6')]);
    expect(links.map((l) => !!l.outOfBand)).toEqual([false, false]);
  });

  it('is out of band at a switch\'s own management port', () => {
    const nodes = [node('sw', 'access-switch'), node('rtr', 'router')];
    const links = layoutLinks(nodes, [cable('sw', 'rtr', 'mgmt0', 'ether5')]);
    expect(links.map((l) => !!l.outOfBand)).toEqual([true]);
  });
});
