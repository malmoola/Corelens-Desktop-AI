import { describe, expect, it } from 'vitest';

import { centreLines, labelSize, labelSpots, settleLabels, type LabelSpot, type SpotCache } from './linkLabels';
import { canvasShapeOf, layoutLinks, type LinkLayout } from './linkLayout';

describe('a link label\'s lines', () => {
  it('are the breaks that were typed, trimmed, with no empty line', () => {
    expect(centreLines({ label: 'To the core\n 10 the site prefixes \r\n\n 30 the rest' })).toEqual(['To the core', '10 the site prefixes', '30 the rest']);
    expect(centreLines({ label: 'Uplink' })).toEqual(['Uplink']);
    expect(centreLines({ label: '' })).toEqual([]);
    expect(centreLines({ label: ' \n ' })).toEqual([]);
  });

  it('lead with what the cable is, on the first line only', () => {
    expect(centreLines({ label: 'Uplink\nVLAN 10', cableType: 'fiber-sm' })).toEqual(['SMF · Uplink', 'VLAN 10']);
    expect(centreLines({ label: '', cableType: 'copper' })).toEqual(['Cu']);
  });

  it('take the room of the longest, a line each', () => {
    const one = labelSize(['Uplink']);
    const three = labelSize(['Uplink', 'a much longer second line', 'x']);
    expect(three.w).toBeGreaterThan(one.w);
    expect(three.h - one.h).toBe(28);
    expect(labelSize([])).toEqual({ w: 0, h: 0 });
  });
});

describe('labels that would lie on one another', () => {
  const spot = (id: string, x: number, y: number, over: Partial<LabelSpot> = {}): LabelSpot => ({ id, x, y, w: 200, h: 14, movable: true, ...over });
  const apart = (a: LabelSpot, b: LabelSpot, shifts: Map<string, number>) => {
    const ay = a.y + (shifts.get(a.id) ?? 0);
    const by = b.y + (shifts.get(b.id) ?? 0);
    return Math.abs(a.x - b.x) >= (a.w + b.w) / 2 || Math.abs(ay - by) >= (a.h + b.h) / 2;
  };

  it('are each given a line of space, the first where it was', () => {
    const [a, b, c] = [spot('a', 100, 100), spot('b', 120, 100), spot('c', 90, 100)];
    const shifts = settleLabels([a, b, c]);
    expect(shifts.has('a')).toBe(false);
    expect(apart(a, b, shifts) && apart(a, c, shifts) && apart(b, c, shifts)).toBe(true);
    // The nearest lines: one under, one over.
    expect([...shifts.values()].map(Math.abs).sort((x, y) => x - y)).toEqual([15, 15]);
  });

  it('leave alone what does not touch', () => {
    expect(settleLabels([spot('a', 0, 0), spot('b', 500, 0), spot('c', 0, 40)]).size).toBe(0);
    expect(settleLabels([spot('a', 0, 0)]).size).toBe(0);
  });

  it('keep off a label placed by hand, which stays, wherever it is in the order', () => {
    const [moved, placed] = [spot('moved', 100, 100), spot('placed', 100, 100, { movable: false })];
    for (const order of [[moved, placed], [placed, moved]]) {
      const shifts = settleLabels(order);
      expect(shifts.has('placed')).toBe(false);
      expect(Math.abs(shifts.get('moved') ?? 0)).toBe(15);
    }
  });

  it('clear a label of several lines by its whole height', () => {
    const [tall, other] = [spot('tall', 100, 100, { h: 42 }), spot('other', 100, 100)];
    const shifts = settleLabels([tall, other]);
    expect(apart(tall, other, shifts)).toBe(true);
  });

  it('are found among thousands without trying each against each', () => {
    // Two labels at each of 3,000 places down the page.
    const many = Array.from({ length: 6000 }, (_, i) => spot(`l${i}`, 100, Math.floor(i / 2) * 60));
    const began = performance.now();
    const shifts = settleLabels(many);
    expect(shifts.size).toBe(3000);
    expect(performance.now() - began).toBeLessThan(400);
  });
});

describe('where a label would be written', () => {
  const lay = (s: [number, number], t: [number, number]): LinkLayout =>
    ({ s: { x: s[0], y: s[1], side: 'right' }, t: { x: t[0], y: t[1], side: 'left' }, points: null }) as unknown as LinkLayout;
  const edge = (id: string, data: Record<string, unknown>) => ({ id, source: 'a', data: { pathType: 'straight', label: 'Uplink', ...data } });

  it('is the middle of the link, and where it was dragged to', () => {
    const layout = new Map([['e1', lay([0, 0], [400, 0])], ['e2', lay([0, 100], [400, 100])], ['e3', lay([0, 200], [400, 200])]]);
    const spots = labelSpots([edge('e1', {}), edge('e2', { labelAt: 0.25 }), edge('e3', { label: '' })], layout, () => null);
    expect(spots.map((s) => [s.id, Math.round(s.x), Math.round(s.y), s.movable])).toEqual([['e1', 200, 0, true], ['e2', 100, 100, false]]);
  });

  it('is past the name of the device the link leaves downward', () => {
    const layout = new Map([['e1', lay([0, 0], [0, 100])]]);
    const [spot] = labelSpots([edge('e1', {})], layout, () => 60);
    expect(spot!.y).toBeGreaterThan(50);
  });

  it('is not worked out again for a link whose layout and data stand', () => {
    const one = lay([0, 0], [400, 0]);
    const layout = new Map([['e1', one]]);
    const e = edge('e1', {});
    const cache: SpotCache = new WeakMap();
    const first = labelSpots([e], layout, () => null, cache)[0];
    expect(labelSpots([e], layout, () => null, cache)[0]).toBe(first);
    // Its data changed: worked out again.
    expect(labelSpots([{ ...e, data: { ...e.data, label: 'A longer label' } }], layout, () => null, cache)[0]).not.toBe(first);
  });
});

describe('a page of five thousand labelled links', () => {
  it('has its labels found, and found again after one device moved, in a frame or so', () => {
    // Two links between each of 2,500 pairs of devices, laid out as the canvas lays them.
    const nodes = Array.from({ length: 5000 }, (_, i) => ({ id: `n${i}`, type: 'device', position: { x: (i % 2) * 500 + Math.floor(i / 200) * 1200, y: (Math.floor(i / 2) % 100) * 160 }, width: 76, height: 76, data: { label: `Device ${i}`, deviceType: 'access-switch' } }));
    const edges = Array.from({ length: 5000 }, (_, i) => {
      const pair = Math.floor(i / 2) * 2;
      return { id: `e${i}`, source: `n${pair}`, target: `n${pair + 1}`, data: { pathType: 'smoothstep', label: `Uplink ${i}\nVLAN ${i % 4000}` } };
    });
    const layout = layoutLinks(nodes as never, edges as never, { shapeOf: canvasShapeOf('glyph'), obstacles: () => [] });
    const cache: SpotCache = new WeakMap();
    let began = performance.now();
    const first = settleLabels(labelSpots(edges, layout, () => null, cache));
    const cold = performance.now() - began;
    // One link's layout is a new one, as when its device is dragged.
    layout.set('e10', { ...layout.get('e10')! });
    began = performance.now();
    const second = settleLabels(labelSpots(edges, layout, () => null, cache));
    const warm = performance.now() - began;
    // The second of each pair's two labels is the one that moves.
    expect(first.size).toBe(2500);
    expect(second.size).toBe(2500);
    expect(cold).toBeLessThan(600);
    expect(warm).toBeLessThan(120);
    console.log(`labels of 5,000 links: ${cold.toFixed(1)} ms the first time, ${warm.toFixed(1)} ms after a move`);
  });
});
