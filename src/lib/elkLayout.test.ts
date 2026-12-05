/**
 * The layered (ELK) layout: what the diagram is turned into for ELK, and
 * what ELK's answer is turned back into. ELK itself runs here in-process
 * through elkjs's own Node entry, the same compiled library the worker
 * loads in the app.
 */
import ELK from 'elkjs';
import { describe, expect, it } from 'vitest';

import { buildElkGraph, placeFromElk, type ElkDevice, type ElkGraphNode, type ElkLayoutInput, type ElkLink } from './elkLayout';
import { countCrossings } from './linkCrossings';
import type { DeviceType } from '../types/domain';

const dev = (id: string, deviceType: DeviceType, over: Partial<ElkDevice> = {}): ElkDevice => ({
  id, deviceType, width: 76, height: 76, x: 0, y: 0, ...over,
});
const link = (id: string, source: string, target: string, over: Partial<ElkLink> = {}): ElkLink => ({ id, source, target, ...over });

async function layOut(input: ElkLayoutInput) {
  const { graph, plan } = buildElkGraph(input);
  const elk = new ELK();
  const result = (await elk.layout(JSON.parse(JSON.stringify(graph)) as never)) as unknown as ElkGraphNode;
  return { graph, plan, placed: placeFromElk(result, plan, input) };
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

describe('the layout ELK returns', () => {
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
