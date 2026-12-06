/**
 * The layered (ELK) layout: what the diagram is turned into for ELK, and
 * what ELK's answer is turned back into. ELK itself runs here in-process
 * through elkjs's own Node entry, the same compiled library the worker
 * loads in the app.
 */
import ELK from 'elkjs';
import { describe, expect, it } from 'vitest';

import { buildElkGraph, elkArrangement, placeFromElk, seededGraph, type ElkDevice, type ElkGraphNode, type ElkLayoutInput, type ElkLink } from './elkLayout';
import { countCrossings } from './linkCrossings';
import { hierarchicalLayout } from './hierarchyLayout';
import type { DeviceType } from '../types/domain';

const dev = (id: string, deviceType: DeviceType, over: Partial<ElkDevice> = {}): ElkDevice => ({
  id, deviceType, width: 76, height: 76, x: 0, y: 0, ...over,
});
const link = (id: string, source: string, target: string, over: Partial<ElkLink> = {}): ElkLink => ({ id, source, target, ...over });

const runInProcess = async (graph: ElkGraphNode) =>
  (await new ELK().layout(JSON.parse(JSON.stringify(graph)) as never)) as unknown as ElkGraphNode;

// ELK is a large compiled library, run here in-process: the first layout in
// this file loads and compiles it, which took two seconds on a busy machine,
// and some tests run several layouts. Each test that lays out gets a
// minute, a guard against a hang only.
const RUNS_ELK = { timeout: 60_000 };

async function layOut(input: ElkLayoutInput) {
  const { graph } = buildElkGraph(input);
  const { plan, placed, crossings, layerCrossings, reordered } = await elkArrangement(input, runInProcess);
  return { graph, plan, placed, crossings, layerCrossings, reordered };
}

/** Two firewalls, a core pair, two distribution pairs and dual-homed access
 *  switches under each: the shape that crosses links in a tree layout. */
function campus(): ElkLayoutInput {
  const devices: ElkDevice[] = [dev('fw1', 'firewall'), dev('fw2', 'firewall'), dev('c1', 'core-switch'), dev('c2', 'core-switch')];
  const links: ElkLink[] = [link('l1', 'fw1', 'c1'), link('l2', 'fw2', 'c2'), link('l3', 'fw1', 'c2'), link('l4', 'fw2', 'c1'), link('l5', 'c1', 'c2')];
  for (const b of ['a', 'b']) {
    devices.push(dev(`d${b}1`, 'distribution-switch'), dev(`d${b}2`, 'distribution-switch'));
    links.push(link(`${b}u1`, 'c1', `d${b}1`), link(`${b}u2`, 'c2', `d${b}1`), link(`${b}u3`, 'c1', `d${b}2`), link(`${b}u4`, 'c2', `d${b}2`));
    for (let i = 1; i <= 3; i += 1) {
      devices.push(dev(`a${b}${i}`, 'access-switch'));
      links.push(link(`${b}x${i}`, `d${b}1`, `a${b}${i}`), link(`${b}y${i}`, `d${b}2`, `a${b}${i}`));
    }
  }
  // Scattered, the way a crawl leaves a page.
  devices.forEach((d, i) => { d.x = (i * 379) % 1100; d.y = (i * 233) % 700; });
  return { devices, links, origin: { x: 80, y: 80 } };
}

describe('the graph handed to ELK', () => {
  it('starts each device in the row of its tier, by the ranking Arrange by layer uses', () => {
    const { graph, plan } = buildElkGraph(campus());
    const y = (id: string) => graph.children!.find((c) => c.id === id)!.y!;
    expect(plan.tiers.get('fw1')).toBe(0);
    expect(plan.tiers.get('c1')).toBe(1);
    expect(plan.tiers.get('da1')).toBe(2);
    expect(plan.tiers.get('aa1')).toBe(3);
    expect(y('fw1')).toBeLessThan(y('c1'));
    expect(y('c1')).toBeLessThan(y('da1'));
    expect(y('da1')).toBeLessThan(y('aa1'));
    expect(graph.layoutOptions!['elk.layered.layering.strategy']).toBe('INTERACTIVE');
  });

  it('points every link down, from the higher tier to the lower, and leaves out links within a tier', () => {
    const { graph, plan } = buildElkGraph(campus());
    for (const e of graph.edges!) {
      const from = e.sources[0]!.split('::')[0]!;
      const to = e.targets[0]!.split('::')[0]!;
      expect(plan.tiers.get(from)!, e.id).toBeLessThan(plan.tiers.get(to)!);
    }
    // c1–c2 is the only link inside one tier.
    expect(plan.sideways).toBe(1);
    expect(graph.edges!.some((e) => e.id === 'e:c1|c2')).toBe(false);
  });

  it('folds parallel links between two devices into one edge', () => {
    const input: ElkLayoutInput = {
      devices: [dev('core', 'core-switch'), dev('acc', 'access-switch')],
      links: [link('x1', 'core', 'acc'), link('x2', 'acc', 'core'), link('x3', 'core', 'acc'), link('x4', 'core', 'acc')],
      origin: { x: 0, y: 0 },
    };
    const { graph, plan } = buildElkGraph(input);
    expect(graph.edges).toHaveLength(1);
    expect(plan.edges).toBe(1);
  });

  it('puts a named uplink port on top of a device and a downlink port underneath', () => {
    const input: ElkLayoutInput = {
      devices: [dev('core', 'core-switch'), dev('acc', 'access-switch')],
      // Drawn from the access switch up, so the ends are the other way round.
      links: [link('up', 'acc', 'core', { sourcePort: 'Gi1/0/48', targetPort: 'Te1/1/1' })],
      origin: { x: 0, y: 0 },
    };
    const { graph } = buildElkGraph(input);
    const node = (id: string) => graph.children!.find((c) => c.id === id)!;
    expect(node('acc').ports).toEqual([{ id: 'acc::Gi1/0/48', width: 1, height: 1, layoutOptions: { 'elk.port.side': 'NORTH' } }]);
    expect(node('core').ports).toEqual([{ id: 'core::Te1/1/1', width: 1, height: 1, layoutOptions: { 'elk.port.side': 'SOUTH' } }]);
    expect(node('acc').layoutOptions).toEqual({ 'elk.portConstraints': 'FIXED_SIDE' });
    expect(graph.edges).toEqual([{ id: 'e:acc|core', sources: ['core::Te1/1/1'], targets: ['acc::Gi1/0/48'] }]);
  });

  it('makes a drawn section a box holding the devices standing in it, nested sections nested', () => {
    const input: ElkLayoutInput = {
      devices: [
        dev('core', 'core-switch', { x: 0, y: 0 }),
        dev('fw', 'firewall', { x: 520, y: 40 }),
        dev('web', 'server', { x: 520, y: 240 }),
      ],
      links: [link('l1', 'core', 'fw'), link('l2', 'fw', 'web')],
      sections: [
        { id: 'site', x: 480, y: 0, width: 400, height: 400 },
        { id: 'dmz', x: 500, y: 200, width: 200, height: 150 },
        { id: 'empty', x: 2000, y: 2000, width: 100, height: 100 },
      ],
      origin: { x: 0, y: 0 },
    };
    const { graph, plan } = buildElkGraph(input);
    const site = graph.children!.find((c) => c.id === 'site')!;
    expect(site.children!.map((c) => c.id).sort()).toEqual(['dmz', 'fw']);
    expect(site.children!.find((c) => c.id === 'dmz')!.children!.map((c) => c.id)).toEqual(['web']);
    // The room it had round its devices is its padding.
    expect(site.layoutOptions!['elk.padding']).toBe('[top=40,left=40,bottom=84,right=284]');
    expect(plan.sections.sort()).toEqual(['dmz', 'site']);
    expect(graph.children!.some((c) => c.id === 'empty'), 'a section holding nothing is not a box').toBe(false);
  });

  it('keeps devices of two or more sites together in a box per site, and makes no box for one site', () => {
    const two = buildElkGraph({
      devices: [dev('a1', 'access-switch', { site: 'North' }), dev('a2', 'access-switch', { site: 'South' }), dev('core', 'core-switch')],
      links: [],
      origin: { x: 0, y: 0 },
    });
    expect(two.plan.sites).toEqual(['North', 'South']);
    expect(two.graph.children!.map((c) => c.id).sort()).toEqual(['core', 'site:North', 'site:South']);
    const one = buildElkGraph({
      devices: [dev('a1', 'access-switch', { site: 'North' }), dev('core', 'core-switch', { site: 'North' })],
      links: [],
      origin: { x: 0, y: 0 },
    });
    expect(one.plan.sites).toEqual([]);
  });

  it('is the same graph whatever order the devices and links come in', () => {
    const a = campus();
    const b = { ...a, devices: [...a.devices].reverse(), links: [...a.links].reverse() };
    expect(JSON.stringify(buildElkGraph(b).graph)).toBe(JSON.stringify(buildElkGraph(a).graph));
  });
});

describe('the layout ELK returns', RUNS_ELK, () => {
  it('reads top-down by tier, each tier on one line', async () => {
    const { placed } = await layOut(campus());
    const y = (id: string) => placed.moved.get(id)!.y;
    expect(y('fw1')).toBe(y('fw2'));
    expect(y('c1')).toBe(y('c2'));
    expect(new Set(['da1', 'da2', 'db1', 'db2'].map(y)).size).toBe(1);
    expect(new Set(['aa1', 'aa2', 'aa3', 'ab1', 'ab2', 'ab3'].map(y)).size).toBe(1);
    expect(y('fw1')).toBeLessThan(y('c1'));
    expect(y('c1')).toBeLessThan(y('da1'));
    expect(y('da1')).toBeLessThan(y('aa1'));
    expect(placed.tiers).toBe(4);
  });

  it('starts at the origin and overlaps nothing', async () => {
    const input = campus();
    const { placed } = await layOut(input);
    const boxes = input.devices.map((d) => ({ ...placed.moved.get(d.id)!, w: d.width, h: d.height }));
    expect(Math.min(...boxes.map((b) => b.x))).toBe(80);
    expect(Math.min(...boxes.map((b) => b.y))).toBe(80);
    for (let i = 0; i < boxes.length; i += 1) {
      for (let j = i + 1; j < boxes.length; j += 1) {
        const a = boxes[i]!, b = boxes[j]!;
        expect(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y, `${i} and ${j} overlap`).toBe(true);
      }
    }
  });

  it('lands the same way twice', async () => {
    const first = await layOut(campus());
    const second = await layOut(campus());
    expect([...second.placed.moved]).toEqual([...first.placed.moved]);
  });

  it('crosses fewer links than the scattered page it started from', async () => {
    const input = campus();
    const before = countCrossings(input.devices.map((d) => ({ id: d.id, x: d.x, y: d.y, width: d.width, height: d.height })), input.links);
    const { placed } = await layOut(input);
    const after = countCrossings(input.devices.map((d) => ({ id: d.id, ...placed.moved.get(d.id)!, width: d.width, height: d.height })), input.links);
    expect(after).toBeLessThan(before);
  });

  it('never moves a locked or pinned device, anchors on the best-connected of them, and keeps the rest clear of them', async () => {
    const input = campus();
    const c1 = input.devices.find((d) => d.id === 'c1')!;
    c1.locked = true;
    c1.x = 400;
    c1.y = 300;
    const ab3 = input.devices.find((d) => d.id === 'ab3')!;
    ab3.pinned = true;
    ab3.x = 100;
    ab3.y = 900;
    const { placed } = await layOut(input);
    expect(placed.moved.has('c1')).toBe(false);
    expect(placed.moved.has('ab3')).toBe(false);
    expect(placed.locked).toBe(1);
    expect(placed.pinned).toBe(1);
    expect(placed.anchor).toBe('c1');
    for (const kept of [c1, ab3]) {
      for (const [id, at] of placed.moved) {
        const d = input.devices.find((x) => x.id === id)!;
        const apart = at.x + d.width <= kept.x || kept.x + kept.width <= at.x || at.y + d.height <= kept.y || kept.y + kept.height <= at.y;
        expect(apart, `${id} lands on ${kept.id}`).toBe(true);
      }
    }
    // The core's partner sits beside it, in its row.
    expect(placed.moved.get('c2')!.y).toBe(300);
  });

  it('holds what stands in a locked section where it is', async () => {
    const input: ElkLayoutInput = {
      devices: [dev('core', 'core-switch', { x: 0, y: 0 }), dev('fw', 'firewall', { x: 520, y: 40 })],
      links: [link('l1', 'core', 'fw')],
      sections: [{ id: 'dmz', x: 480, y: 0, width: 300, height: 200, locked: true }],
      origin: { x: 0, y: 0 },
    };
    const { placed, plan } = await layOut(input);
    expect(plan.sections).toEqual([]);
    expect(placed.moved.has('fw')).toBe(false);
    expect(placed.moved.has('core')).toBe(true);
  });

  it('keeps a section’s devices together, apart from another section’s', async () => {
    const input = campus();
    // Building A's distribution and access in one section, building B's in another.
    const boxOf = (b: string) => ({ id: `bldg-${b}`, x: b === 'a' ? 0 : 2000, y: 2000, width: 1500, height: 600 });
    input.devices.forEach((d) => {
      const m = /^[da]([ab])\d$/.exec(d.id);
      if (!m) return;
      const box = boxOf(m[1]!);
      d.x = box.x + 40 + (Number(d.id.slice(-1)) * 100);
      d.y = box.y + (d.id.startsWith('d') ? 40 : 300);
    });
    input.sections = [boxOf('a'), boxOf('b')];
    const { placed } = await layOut(input);
    const span = (b: string) => {
      const xs = input.devices.filter((d) => new RegExp(`^[da]${b}\\d$`).test(d.id)).map((d) => placed.moved.get(d.id)!.x);
      return { left: Math.min(...xs), right: Math.max(...xs) + 76 };
    };
    const a = span('a'), b = span('b');
    expect(a.right <= b.left || b.right <= a.left, `building A ${JSON.stringify(a)} and B ${JSON.stringify(b)} interleave`).toBe(true);
  });
});

/** Two cores over every distribution switch, and access switches under
 *  them, some dual-homed: `pairs` are [distribution, access] cables. */
function meshed(distribution: number, access: number, pairs: [number, number][]): ElkLayoutInput {
  const devices: ElkDevice[] = [dev('c0', 'core-switch'), dev('c1', 'core-switch')];
  const links: ElkLink[] = [];
  for (let i = 0; i < distribution; i += 1) {
    devices.push(dev(`d${i}`, 'distribution-switch'));
    links.push(link(`u0${i}`, 'c0', `d${i}`), link(`u1${i}`, 'c1', `d${i}`));
  }
  for (let i = 0; i < access; i += 1) devices.push(dev(`a${i}`, 'access-switch'));
  pairs.forEach(([d, a], k) => links.push(link(`x${k}`, `d${d}`, `a${a}`)));
  devices.forEach((d, i) => { d.x = (i * 379) % 1100; d.y = (i * 233) % 700; });
  return { devices, links, origin: { x: 80, y: 80 } };
}

const crossingsAfter = (input: ElkLayoutInput, moved: Map<string, { x: number; y: number }>) =>
  countCrossings(input.devices.map((d) => ({ id: d.id, width: d.width, height: d.height, ...(moved.get(d.id) ?? { x: d.x, y: d.y }) })), input.links);

describe('crossings, against Arrange by layer', RUNS_ELK, () => {
  const byLayer = (input: ElkLayoutInput) => crossingsAfter(input, hierarchicalLayout(input.devices, input.links).moved);

  it('crosses no more links than Arrange by layer on meshed campuses where ELK alone crossed more', async () => {
    const one = meshed(4, 10, [[3, 0], [1, 1], [0, 2], [0, 3], [1, 3], [3, 4], [2, 4], [1, 5], [3, 5], [3, 6], [1, 7], [2, 7], [1, 8], [0, 8], [0, 9]]);
    const two = meshed(3, 6, [[0, 0], [2, 0], [1, 1], [2, 2], [0, 3], [1, 3], [2, 4], [1, 5], [0, 5]]);
    for (const input of [one, two]) {
      const { placed } = await layOut(input);
      expect(crossingsAfter(input, placed.moved)).toBeLessThanOrEqual(byLayer(input));
    }
  });

  it('runs ELK again in Arrange by layer’s order when its own crosses more, and keeps the better', async () => {
    const input = meshed(4, 10, [[3, 0], [1, 1], [0, 2], [0, 3], [1, 3], [3, 4], [2, 4], [1, 5], [3, 5], [3, 6], [1, 7], [2, 7], [1, 8], [0, 8], [0, 9]]);
    // ELK's own order crosses 14 links here, the tree 9.
    const seen: ElkGraphNode[] = [];
    const r = await elkArrangement(input, (g) => { seen.push(g); return runInProcess(g); });
    expect(seen).toHaveLength(2);
    expect(seen[1]!.layoutOptions!['elk.layered.crossingMinimization.strategy']).toBe('INTERACTIVE');
    expect(r.reordered).toBe(true);
    expect(r.crossings).toBeLessThanOrEqual(r.layerCrossings);
    expect(r.crossings).toBe(crossingsAfter(input, r.placed.moved));
  });

  it('is not run twice when ELK’s own order is no worse', async () => {
    let runs = 0;
    const r = await elkArrangement(campus(), (g) => { runs += 1; return runInProcess(g); });
    expect(runs).toBe(1);
    expect(r.reordered).toBe(false);
    expect(r.crossings).toBeLessThanOrEqual(r.layerCrossings);
  });

  it('seeds a graph with sections, a site box and a locked section, which ELK still lays out', async () => {
    const input = campus();
    input.devices.forEach((d) => {
      if (/^[da]a\d$/.test(d.id)) { d.x = 40 + Number(d.id.slice(-1)) * 100; d.y = d.id.startsWith('d') ? 2040 : 2300; }
      if (/^[da]b\d$/.test(d.id)) d.site = d.id.startsWith('d') ? 'North' : 'South';
      if (d.id === 'fw2') { d.x = 5040; d.y = 40; }
    });
    input.sections = [{ id: 'bldg', x: 0, y: 2000, width: 1500, height: 600 }, { id: 'edge', x: 5000, y: 0, width: 300, height: 200, locked: true }];
    const { graph, plan } = buildElkGraph(input);
    const xs = new Map(input.devices.map((d, i) => [d.id, i * 50]));
    const seeded = seededGraph(graph, plan, xs);
    const result = await runInProcess(seeded);
    const placed = placeFromElk(result, plan, input);
    expect(placed.moved.has('fw2')).toBe(false);
    expect(placed.moved.size).toBe(input.devices.length - 1);
    // The graph handed over first is left as it was.
    expect(graph.layoutOptions!['elk.layered.crossingMinimization.strategy']).toBeUndefined();
  });

  // Sixty random meshed campuses from one seed, the same sixty every run,
  // each laid out as a test of its own: one test laying out all sixty took
  // a third of its own time limit on a busy machine.
  let seed = 7;
  const rnd = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
  const randomCampuses = Array.from({ length: 60 }, (_, n) => {
    const distribution = 2 + Math.floor(rnd() * 4);
    const access = 3 + Math.floor(rnd() * 10);
    const pairs: [number, number][] = [];
    for (let a = 0; a < access; a += 1) {
      const d = Math.floor(rnd() * distribution);
      pairs.push([d, a]);
      if (rnd() < 0.5) pairs.push([(d + 1 + Math.floor(rnd() * (distribution - 1))) % distribution, a]);
    }
    return { n, distribution, access, pairs };
  });
  it.each(randomCampuses)('crosses no more links than Arrange by layer on any of sixty random meshed campuses: case $n', async ({ distribution, access, pairs }) => {
    const input = meshed(distribution, access, pairs);
    const { placed } = await layOut(input);
    expect(crossingsAfter(input, placed.moved)).toBeLessThanOrEqual(byLayer(input));
  });
});
