import { describe, expect, it } from 'vitest';

import { linkGeometry, portsLeftOut, renderDiagramSvg } from './diagram';
import { arrangePage } from './layoutScope';
import { canvasShapeOf, layoutLinks } from './linkLayout';
import { linkPath } from './linkPath';
import { measurePath } from './pathMeasure';
import { headOffice } from './layoutFixtures';
import { chipObstacles, chipWidthOf, layoutPortLabels, nameBlockHeight, pushChips, ranksByStart, statusRoom, type ChipBox } from './portLabels';
import { tierLayout } from './tierLayout';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, HealthStatus, ProjectMeta } from '../types/domain';

const meta: ProjectMeta = {
  id: 'p1', name: 'Port labels', customer: '', site: '', ticket: '',
  engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false,
};

const device = (id: string, x: number, y: number): TopoNode => ({
  id, type: 'device', position: { x, y }, width: 176, height: 96,
  data: { label: id, deviceType: 'access-switch', tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
}) as TopoNode;

// Each port's name is its own on the page, so a label says which it is.
const link = (id: string, source: string, target: string, s: string, t: string): TopoEdge => ({
  id, source, target, sourceHandle: null, targetHandle: null,
  data: {
    sourcePortLabel: s, targetPortLabel: t, label: '', pathType: 'bezier', direction: 'none', width: 2,
    color: '#2fbf6b', enabled: true, maintenance: false, healthRule: { type: 'manual' },
  },
}) as unknown as TopoEdge;

// Two firewalls over two cores, each wired to both, the firewalls joined by
// two heartbeat links and the cores by two more; a switch under one core with
// a short link straight down to each of two access points.
const nodes = [
  device('FW-1', 0, 0), device('FW-2', 170, 0),
  device('CORE-1', 0, 235), device('CORE-2', 170, 235),
  device('ACC-1', 0, 470), device('AP-1', -70, 600), device('AP-2', 70, 600),
  device('ACC-2', 170, 470), device('AP-3', 170, 600),
];
const edges = [
  link('a', 'FW-1', 'CORE-1', 'port3', 'Te1/0/1'), link('b', 'FW-1', 'CORE-2', 'port4', 'Te2/0/1'),
  link('c', 'FW-2', 'CORE-1', 'port5', 'Te1/0/2'), link('d', 'FW-2', 'CORE-2', 'port6', 'Te2/0/2'),
  link('ha1', 'FW-1', 'FW-2', 'ha1', 'hb1'), link('ha2', 'FW-1', 'FW-2', 'ha2', 'hb2'),
  link('x1', 'CORE-1', 'CORE-2', 'Te1/0/47', 'Te2/0/47'), link('x2', 'CORE-1', 'CORE-2', 'Te1/0/48', 'Te2/0/48'),
  link('u1', 'CORE-1', 'ACC-1', 'Te1/0/5', 'Te1/1/1'),
  link('p1', 'ACC-1', 'AP-1', 'Gi1/0/1', 'eth1'), link('p2', 'ACC-1', 'AP-2', 'Gi1/0/2', 'eth2'),
  link('u2', 'CORE-2', 'ACC-2', 'Te2/0/5', 'Te2/1/1'),
  link('p3', 'ACC-2', 'AP-3', 'Gi1/0/3', 'eth3'),
];

/** Every port label written in the drawing: its text's box. */
function written(svg: string): Map<string, { x: number; y: number; w: number; h: number }> {
  const out = new Map<string, { x: number; y: number; w: number; h: number }>();
  for (const m of svg.matchAll(/<text x="(-?[\d.]+)" y="(-?[\d.]+)"[^>]*>([^<]+)<\/text>/g)) {
    const text = m[3]!;
    // The letters themselves: the chip's own padding left out.
    out.set(text, { x: Number(m[1]), y: Number(m[2]) - 3, w: chipWidthOf(text) - 12, h: 10 });
  }
  return out;
}

/** How far a box is from a path: 0 when the path runs through it. */
function gapTo(d: string, c: { x: number; y: number; w: number; h: number }): number {
  const { pts } = measurePath(d);
  let gap = Infinity;
  for (let i = 0; i + 3 < pts.length; i += 2) {
    const n = Math.max(1, Math.ceil(Math.hypot(pts[i + 2]! - pts[i]!, pts[i + 3]! - pts[i + 1]!)));
    for (let k = 0; k <= n; k += 1) {
      const x = pts[i]! + ((pts[i + 2]! - pts[i]!) * k) / n;
      const y = pts[i + 1]! + ((pts[i + 3]! - pts[i + 1]!) * k) / n;
      gap = Math.min(gap, Math.hypot(Math.max(0, Math.abs(x - c.x) - c.w / 2), Math.max(0, Math.abs(y - c.y) - c.h / 2)));
    }
  }
  return gap;
}

describe('a port label among the other links of the page', () => {
  const svg = renderDiagramSvg({
    meta, nodes, edges,
    nodeStatus: () => 'healthy' as HealthStatus, linkStatus: () => 'healthy' as HealthStatus,
    includeTitleBlock: false, nodeStyle: 'glyph', now: new Date(0),
  });
  const at = written(svg);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const paths = new Map(edges.map((e) => [e.id, linkGeometry(e, byId, 'glyph', edges)!.path]));
  const portsOf = (e: TopoEdge) => {
    const d = e.data as { sourcePortLabel: string; targetPortLabel: string };
    return [d.sourcePortLabel, d.targetPortLabel] as const;
  };

  it('stands on no other link, and nearer its own than any other', () => {
    for (const e of edges) {
      for (const port of portsOf(e)) {
        const box = at.get(port);
        if (!box) continue;
        const own = gapTo(paths.get(e.id)!, box);
        for (const other of edges) {
          if (other === e) continue;
          const g = gapTo(paths.get(other.id)!, box);
          expect.soft(g, `${port} of ${e.id} on ${other.id}`).toBeGreaterThan(1);
          expect.soft(g, `${port} of ${e.id} nearer ${other.id}`).toBeGreaterThanOrEqual(own - 0.5);
        }
      }
    }
  });

  it('is written at both ends of its link or at neither', () => {
    for (const e of edges) {
      const [s, t] = portsOf(e);
      expect.soft(at.has(s), `${e.id}: ${s} and ${t}`).toBe(at.has(t));
    }
  });

  it('is written on the short straight links down to the access points, where there is room', () => {
    for (const port of ['Gi1/0/1', 'eth1', 'Gi1/0/2', 'eth2', 'Gi1/0/3', 'eth3']) expect.soft(at.has(port), port).toBe(true);
  });

  it('is nearer its own device than the port of the far one is, on a link down to the tier below', () => {
    for (const e of edges.filter((e) => !['ha1', 'ha2', 'x1', 'x2'].includes(e.id))) {
      const [s, t] = portsOf(e).map((p) => at.get(p));
      if (s && t) expect.soft(s.y, portsOf(e).join(' above ')).toBeLessThan(t.y);
    }
  });

  it('is written on most links of the page', () => {
    const shown = edges.filter((e) => at.has(portsOf(e)[0])).map((e) => e.id);
    expect(shown.length, shown.join(' ')).toBeGreaterThanOrEqual(edges.length - 2);
  });
});

describe('both ends of a link', () => {
  const chip = (link: string, end: 's' | 't', over: Partial<ChipBox>): ChipBox => ({ key: `${link}:${end}`, link, x: 0, y: 0, w: 60, h: 18, ux: 0, uy: 1, track: [], ...over });

  it('are hidden together when one has no free place', () => {
    const wall: ChipBox = { key: 'w', x: 0, y: 0, w: 80, h: 40, ux: 0, uy: 0, fixed: true };
    const out = pushChips([wall, chip('e', 's', {}), chip('e', 't', { y: 200 })]);
    expect(out.get('e:s')!.hidden).toBe(true);
    expect(out.get('e:t')!.hidden).toBe(true);
  });

  it('leave the room of a hidden pair to the next link', () => {
    const wall: ChipBox = { key: 'w', x: 0, y: 0, w: 80, h: 40, ux: 0, uy: 0, fixed: true };
    const out = pushChips([wall, chip('e', 's', {}), chip('e', 't', { y: 200 }), chip('f', 's', { y: 200 })]);
    expect(out.get('f:s')).toEqual({ x: 0, y: 200 });
  });

  it('keep off a line that is not their own, and may lie by their own', () => {
    const places = layoutPortLabels(
      [
        { id: 'a', path: 'M 0 0 L 0 300', rank: 0, centreW: 0, source: { text: 'Gi1/0/1', nameBottom: null }, target: { text: 'Gi1/0/2', nameBottom: null } },
        // A cable with no port named, close by on the side the label rests on.
        { id: 'b', path: 'M -20 0 L -20 300', rank: 0, centreW: 0, source: { nameBottom: null }, target: { nameBottom: null } },
        { id: 'c', path: 'M 20 0 L 20 100', rank: 0, centreW: 0, source: { nameBottom: null }, target: { nameBottom: null } },
      ],
      [],
    );
    const s = places.get('a:s')!;
    const text = { x: s.x, y: s.y, w: s.w - 12, h: 10 };
    for (const other of ['M -20 0 L -20 300', 'M 20 0 L 20 100']) expect(gapTo(other, text)).toBeGreaterThan(0);
  });

  // Three runs side by side, and the middle one's label at the left end put
  // along it by hand.
  const runs = (at?: number) => ['a', 'b', 'c'].map((id, i) => ({
    id, path: `M0,${i * 6}L200,${i * 6}`, rank: 0, centreW: 0,
    source: { text: `ha${i}`, at: id === 'b' ? at : undefined, nameBottom: null },
    target: { text: `ha${i}`, nameBottom: null },
  }));

  it('is written at the other end too where one was put by hand', () => {
    const none = layoutPortLabels(runs(), []);
    expect([none.get('b:s')!.hidden, none.get('b:t')!.hidden], 'with none put by hand there is no room for either').toEqual([true, true]);
    for (const at of [0.2, 0.35, 0.5, 0.8]) {
      const got = layoutPortLabels(runs(at), []);
      const [s, far] = [got.get('b:s')!, got.get('b:t')!];
      expect(s.x, `${at}`).toBeCloseTo(200 * at);
      expect(far.hidden, `${at}`).toBeUndefined();
      // On its own link, and off the one put by hand.
      expect(Math.abs(far.y - 6), `${at}`).toBeLessThan(far.h);
      expect(Math.abs(far.x - s.x) * 2, `${at}`).toBeGreaterThanOrEqual(far.w + s.w);
      if (at <= 0.35) expect(far.x, `${at}`).toBeGreaterThan(s.x);
    }
  });
});

describe('an exported drawing with no room for some port labels', () => {
  const render = (links: TopoEdge[], over: object = {}) => renderDiagramSvg({
    meta, nodes: [device('SW-1', 0, 0), device('SW-2', 170, 0)], edges: links,
    nodeStatus: () => 'healthy' as HealthStatus, linkStatus: () => 'healthy' as HealthStatus,
    includeTitleBlock: false, nodeStyle: 'glyph', now: new Date(0), ...over,
  });
  // Eight cables between two switches a hand apart: not all can be labelled.
  const many = Array.from({ length: 8 }, (_, i) => link(`m${i}`, 'SW-1', 'SW-2', `TenGigE1/0/${i + 10}`, `TenGigE2/0/${i + 10}`));
  /** The links whose two names are not in the drawing. */
  const missing = (svg: string) => many.filter((e) => !written(svg).has((e.data as { sourcePortLabel: string }).sourcePortLabel.replace('TenGigE', 'Te'))).length;

  it('says how many links that is, on the drawing, with a legend or without, on a sheet or not', () => {
    for (const over of [{}, { legend: false }, { page: { width: 1123, height: 794 } }, { includeTitleBlock: true, theme: 'blueprint-classic' }]) {
      const svg = render(many, over);
      const left = portsLeftOut(svg);
      expect(left, JSON.stringify(over)).toBeGreaterThan(0);
      expect(svg.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' '), JSON.stringify(over)).toContain(`${left} link`);
      if (!('page' in over) && !('theme' in over)) expect(left).toBe(missing(svg));
    }
  });

  it('says nothing where every label is drawn, or none is asked for', () => {
    expect(portsLeftOut(render(many.slice(0, 1)))).toBe(0);
    expect(portsLeftOut(render(many, { portLabels: 'hidden' }))).toBe(0);
    expect(render(many.slice(0, 1))).not.toContain('no room');
  });
});

describe('the port labels under a pair with many links', () => {
  /** A core pair over so many access switches, each on both of them, laid
   *  out and drawn as the page does. */
  const under = (count: number, pathType: 'bezier' | 'smoothstep' | 'straight') => {
    const small = (id: string, deviceType: string, over: Record<string, unknown> = {}) => ({ ...device(id, 0, 0), width: 76, height: 76, data: { ...device(id, 0, 0).data, deviceType, ...over } }) as TopoNode;
    const acc = Array.from({ length: count }, (_, i) => `ACC-${String(i + 1).padStart(2, '0')}`);
    const start = [small('CORE-1', 'core-switch', { stackPair: 'core' }), small('CORE-2', 'core-switch', { stackPair: 'core' }), ...acc.map((id) => small(id, 'access-switch'))];
    const cables = [link('x', 'CORE-1', 'CORE-2', 'Hu1/0/49', 'Hu2/0/49'), ...acc.flatMap((id, i) => [link(`a${i}`, 'CORE-1', id, `Te1/0/${i + 1}`, 'Te1/1/1'), link(`b${i}`, 'CORE-2', id, `Te2/0/${i + 1}`, 'Te1/1/2')])]
      .map((e) => ({ ...e, data: { ...e.data, pathType } }) as TopoEdge);
    const { placed } = arrangePage(start, cables, tierLayout);
    const devices = start.map((n) => ({ ...n, position: placed.get(n.id)! }) as TopoNode);
    const lay = layoutLinks(devices, cables, { shapeOf: canvasShapeOf('glyph') });
    const drawn = cables.map((e) => ({ id: e.id, path: linkPath(pathType, lay.get(e.id)!).path }));
    const ranks = ranksByStart(drawn);
    const bottom = (id: string) => placed.get(id)!.y + 76 + nameBlockHeight({ label: id });
    const at = layoutPortLabels(cables.map((e, i) => {
      const d = e.data as { sourcePortLabel: string; targetPortLabel: string };
      return { ...drawn[i]!, rank: ranks.get(e.id) ?? 0, centreW: 0, source: { text: d.sourcePortLabel, nameBottom: bottom(e.source) }, target: { text: d.targetPortLabel, nameBottom: bottom(e.target) } };
    }), chipObstacles(devices.map((n) => ({ x: n.position.x, y: n.position.y, w: 76, h: 76, round: true, nameH: nameBlockHeight({ label: n.id }), label: n.id }))));
    return { cables, drawn: new Map(drawn.map((d) => [d.id, d.path])), at };
  };

  it.each([[12, 'bezier'], [12, 'smoothstep'], [12, 'straight'], [16, 'bezier'], [24, 'smoothstep'], [24, 'bezier']] as const)('stand on no line but their own and on no other label, both of a link or neither: %i links, %s', (count, pathType) => {
    const { cables, drawn, at } = under(count, pathType);
    const shown = [...at].filter(([, p]) => !p.hidden);
    for (const [key, p] of shown) {
      const own = key.slice(0, key.lastIndexOf(':'));
      // The letters: the padding round them may meet a line beside them.
      const letters = { x: p.x, y: p.y, w: p.w - 12, h: 10 };
      for (const [id, path] of drawn) if (id !== own) expect.soft(gapTo(path, letters), `${key} on ${id}`).toBeGreaterThan(1);
      for (const [other, q] of shown) if (other > key) expect.soft(Math.abs(p.x - q.x) * 2 >= p.w + q.w || Math.abs(p.y - q.y) * 2 >= p.h + q.h, `${key} on ${other}`).toBe(true);
    }
    for (const e of cables) expect.soft(at.get(`${e.id}:s`)!.hidden, e.id).toBe(at.get(`${e.id}:t`)!.hidden);
    // The outer links of each fan have the room beside them, and are named.
    expect(shown.length).toBeGreaterThanOrEqual(pathType === 'smoothstep' ? count : 8);
  });
});

describe('the port labels of short links on the canvas', () => {
  /** The head office arranged by layer, with every port label where the
   *  canvas puts it. `addresses`: each device shows one under its name;
   *  `running`: checks run, so a device may say how it answers. */
  const office = (addresses: boolean, running: boolean) => {
    const f = headOffice();
    const drawn = f.nodes.filter((n) => (n.type as string) === 'device' && !['zone', 'text'].includes(n.data.deviceType as string))
      .map((n) => (addresses ? n : { ...n, data: { ...n.data, addresses: [] } })) as unknown as TopoNode[];
    const links = f.edges as unknown as TopoEdge[];
    const { placed } = arrangePage(drawn, links, tierLayout);
    const devices = drawn.map((n) => ({ ...n, position: placed.get(n.id)! }) as TopoNode);
    const byName = new Map(devices.map((n) => [n.id, n]));
    const lay = layoutLinks(devices, links, { shapeOf: canvasShapeOf('glyph') });
    const paths = links.map((e) => ({ id: e.id, path: linkPath('bezier', lay.get(e.id)!).path }));
    const ranks = ranksByStart(paths);
    const data = (id: string) => byName.get(id)!.data as DeviceNodeData;
    const end = (id: string, text: string) => ({ text, nameBottom: byName.get(id)!.position.y + 76 + nameBlockHeight(data(id)), spare: statusRoom(data(id)) });
    const at = layoutPortLabels(
      links.map((e, i) => {
        const d = e.data as { sourcePortLabel: string; targetPortLabel: string };
        return { ...paths[i]!, rank: ranks.get(e.id) ?? 0, centreW: 0, source: end(e.source, d.sourcePortLabel), target: end(e.target, d.targetPortLabel) };
      }),
      chipObstacles(devices.map((n) => ({ x: n.position.x, y: n.position.y, w: 76, h: 76, round: true, nameH: nameBlockHeight(data(n.id)), statusH: statusRoom(data(n.id)), status: running, label: data(n.id).label }))),
    );
    return { links, paths: new Map(paths.map((p) => [p.id, p.path])), at };
  };

  it.each([[false, false], [false, true], [true, false], [true, true]])('are written on the links from a switch down to what is plugged into it, with room on both sides: addresses %s, checks running %s', (addresses, running) => {
    const { links, at } = office(addresses, running);
    const down = links.filter((e) => /^(ap|cam|phone|prn|pc|san)-/.test(e.target));
    expect(down.length).toBeGreaterThanOrEqual(9);
    // The two under one switch are a hand apart, and with a time written under
    // every name the middle one of three has none beside it.
    const alone = down.filter((e) => e.source !== 'acc-4' && !(running && e.source === 'acc-2'));
    expect(alone.filter((e) => at.get(`${e.id}:s`)!.hidden || at.get(`${e.id}:t`)!.hidden).map((e) => `${e.source}-${e.target}`)).toEqual([]);
    // Each nearer the device it is the port of.
    for (const e of down) expect(at.get(`${e.id}:s`)!.y, e.id).toBeLessThan(at.get(`${e.id}:t`)!.y);
    const without = links.filter((e) => at.get(`${e.id}:s`)!.hidden).map((e) => `${e.source}-${e.target}`);
    expect(without.length, without.join(' ')).toBeLessThanOrEqual(5);
  });

  it('stand on no other link while their link is selected, where there is no room to write them otherwise', () => {
    const { links, paths, at } = office(false, false);
    const hidden = links.filter((e) => at.get(`${e.id}:s`)!.hidden);
    expect(hidden.length).toBeGreaterThan(0);
    for (const e of hidden) {
      const [s, t] = [at.get(`${e.id}:s`)!, at.get(`${e.id}:t`)!];
      expect(Math.abs(s.x - t.x) * 2 >= s.w + t.w || Math.abs(s.y - t.y) * 2 >= s.h + t.h, `${e.id}: its two labels on each other`).toBe(true);
      for (const p of [s, t]) for (const [id, path] of paths) {
        if (id !== e.id) expect(gapTo(path, { x: p.x, y: p.y, w: p.w - 12, h: 10 }), `${e.source}-${e.target} on ${id}`).toBeGreaterThan(1);
      }
    }
  });
});
