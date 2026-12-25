import { describe, expect, it } from 'vitest';

import { centreLines, labelSize, labelSpots, placeLabels, sceneOf, type LabelSpot, type SpotCache } from './linkLabels';
import { canvasShapeOf, layoutLinks, sameLayout, type LinkLayout } from './linkLayout';

/** Processor time the thread running the test has used, in milliseconds:
 *  the work the test does, without what the engine's own helper threads
 *  (collecting garbage, compiling) spend beside it at the same time. */
const cpuMs = () => {
  const { user, system } = process.threadCpuUsage();
  return (user + system) / 1000;
};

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
    // Processor time, not time on the clock: a busy machine stretches the
    // clock, not the work. The first placement is measured as the canvas
    // meets it, first-call costs and all.
    let began = cpuMs();
    const spots = labelSpots(edges, layout, () => null, cache);
    const cold = cpuMs() - began;
    // One link's layout is a new one, as when its device is dragged.
    layout.set('e10', { ...layout.get('e10')! });
    began = cpuMs();
    const again = labelSpots(edges, layout, () => null, cache);
    const warm = cpuMs() - began;
    // Both labels of every pair are on the page: the links name no port,
    // so none is drawn under another, and every one has a label.
    expect(spots).toHaveLength(5000);
    expect(again).toHaveLength(5000);
    // Only the moved link's spot is worked out again; every other is the
    // one worked out the first time.
    expect(again.filter((s, n) => s !== spots[n]).map((s) => s.id)).toEqual(['e10']);
    expect(cold).toBeLessThan(600);
    expect(warm).toBeLessThan(120);
    console.log(`labels of 5,000 links: ${cold.toFixed(1)} ms the first time, ${warm.toFixed(1)} ms after a move (processor time)`);
  }, 60_000); // Lays out 5,000 links before anything is measured: seconds on a busy machine. A guard against a hang only.
});

describe('labels kept off devices, names, other labels and lines', () => {
  // An invented dense page: a row of glyphs on top, a row below, each top
  // device wired to the two below it, every link labelled.
  const node = (id: string, x: number, y: number) => ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: `SW-${id}`, deviceType: 'access-switch', tags: [], addresses: [] } });
  const nodes = [...[0, 1, 2, 3].map((i) => node(`t${i}`, i * 220, 0)), ...[0, 1, 2, 3].map((i) => node(`b${i}`, i * 220 + 60, 300))];
  const edges = [0, 1, 2, 3].flatMap((i) => [
    { id: `e${i}a`, source: `t${i}`, target: `b${i}`, data: { label: `Uplink ${i}a`, pathType: 'straight' } },
    { id: `e${i}b`, source: `t${i}`, target: `b${(i + 1) % 4}`, data: { label: `Uplink ${i}b`, pathType: 'straight' } },
  ]);
  const shapeOf = canvasShapeOf('glyph');
  const page = (ns: typeof nodes) => {
    const layout = layoutLinks(ns as never, edges as never, { shapeOf });
    const spots = labelSpots(edges, layout, (_id, lay) => lay.sBottom + 22);
    const scene = sceneOf(ns, edges, layout, shapeOf as never, () => 22);
    return { layout, spots, scene };
  };
  const rectOf = (s: LabelSpot, sh?: { dx: number; dy: number }) => ({ l: s.x + (sh?.dx ?? 0) - s.w / 2, r: s.x + (sh?.dx ?? 0) + s.w / 2, t: s.y + (sh?.dy ?? 0) - s.h / 2, b: s.y + (sh?.dy ?? 0) + s.h / 2 });
  const meet = (a: { l: number; r: number; t: number; b: number }, b: { l: number; r: number; t: number; b: number }) => a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b;

  it('lie on no device, no name, and no other label where there is room', () => {
    const { spots, scene } = page(nodes);
    const shifts = placeLabels(spots, scene);
    const placed = spots.map((s) => rectOf(s, shifts.get(s.id)));
    for (let i = 0; i < placed.length; i++) {
      for (const box of scene.boxes) expect(meet(placed[i]!, box), `${spots[i]!.id} on a device`).toBe(false);
      for (let j = i + 1; j < placed.length; j++) expect(meet(placed[i]!, placed[j]!), `${spots[i]!.id} on ${spots[j]!.id}`).toBe(false);
    }
  });

  it('keep off the other links\' lines', () => {
    // Two links crossing at their middles: neither label stays on the cross.
    const ns = [node('a', 0, 0), node('b', 400, 300), node('c', 400, 0), node('d', 0, 300)];
    const es = [
      { id: 'x1', source: 'a', target: 'b', data: { label: 'One', pathType: 'straight' } },
      { id: 'x2', source: 'c', target: 'd', data: { label: 'Two', pathType: 'straight' } },
    ];
    const layout = layoutLinks(ns as never, es as never, { shapeOf });
    const spots = labelSpots(es, layout, () => null);
    const scene = sceneOf(ns, es, layout, shapeOf as never, () => 22);
    const shifts = placeLabels(spots, scene);
    for (const s of spots) {
      const r = rectOf(s, shifts.get(s.id));
      const other = scene.lines.get(s.id === 'x1' ? 'x2' : 'x1')!;
      const [x0, y0, x1, y1] = [other[0]!, other[1]!, other[other.length - 2]!, other[other.length - 1]!];
      // Sampled along the other line: no point of it inside the label.
      for (let k = 0; k <= 50; k++) {
        const px = x0 + ((x1 - x0) * k) / 50;
        const py = y0 + ((y1 - y0) * k) / 50;
        expect(px > r.l && px < r.r && py > r.t && py < r.b, `${s.id} on the other line`).toBe(false);
      }
    }
  });

  it('come out the same for the same page', () => {
    const { spots, scene } = page(nodes);
    expect([...placeLabels(spots, scene)]).toEqual([...placeLabels(spots, scene)]);
  });

  it('of links a drag did not touch keep their places', () => {
    const cache: SpotCache = new WeakMap();
    const first = layoutLinks(nodes as never, edges as never, { shapeOf });
    const before = (() => {
      const spots = labelSpots(edges, first, (_id, lay) => lay.sBottom + 22, cache);
      return { spots, shifts: placeLabels(spots, sceneOf(nodes, edges, first, shapeOf as never, () => 22)) };
    })();
    // b2 moved down a little: only the links at it are laid out again.
    const moved = nodes.map((n) => (n.id === 'b2' ? { ...n, position: { x: n.position.x, y: n.position.y + 40 } } : n));
    const layout = layoutLinks(moved as never, edges as never, { shapeOf });
    // As the canvas publishes it: an entry that did not change is the object it was.
    for (const [id, lay] of layout) if (sameLayout(first.get(id), lay)) layout.set(id, first.get(id)!);
    const spots = labelSpots(edges, layout, (_id, lay) => lay.sBottom + 22, cache);
    const after = placeLabels(spots, sceneOf(moved, edges, layout, shapeOf as never, () => 22), { spots: new Map(before.spots.map((s) => [s.id, s])), shifts: before.shifts });
    const untouched = spots.filter((s) => before.spots.includes(s));
    expect(untouched.length).toBeGreaterThan(0);
    for (const s of untouched) expect(after.get(s.id), s.id).toEqual(before.shifts.get(s.id));
  });

  it('are placed by what is on the page now, not by where they were before', () => {
    // A device over the label's place: it goes to the next place along.
    const a: LabelSpot = { id: 'A', x: 200, y: 100, w: 60, h: 14, movable: true, alts: [{ x: 100, y: 100, nx: 0, ny: -1 }] };
    const blocked = { boxes: [{ l: 170, t: 90, r: 230, b: 110 }], lines: new Map() };
    const before = placeLabels([a], blocked);
    expect(before.get('A')).toEqual({ dx: -100, dy: 0 });
    // The device is dragged away; the link is as it was. What the canvas
    // shows is what a fresh placement (the export, the project reopened)
    // gives: the label back at its own place.
    const cleared = { boxes: [], lines: new Map() };
    const fresh = placeLabels([a], cleared);
    expect(fresh.get('A')).toBeUndefined();
    const region = { l: 100, t: 60, r: 300, b: 140 };
    expect(placeLabels([a], cleared, { spots: new Map([['A', a]]), shifts: before, region }).get('A')).toEqual(fresh.get('A'));
    expect(placeLabels([a], cleared, { spots: new Map([['A', a]]), shifts: before }).get('A')).toEqual(fresh.get('A'));
  });

  it('come back when what stood on their place has gone, however far it had sent them', () => {
    // A label sent four hundred along its link by a device on its middle.
    const a: LabelSpot = { id: 'A', x: 1000, y: 100, w: 60, h: 14, movable: true, alts: [{ x: 600, y: 100, nx: 0, ny: -1 }] };
    const blocked = { boxes: [{ l: 970, t: 90, r: 1030, b: 110 }], lines: new Map() };
    const before = placeLabels([a], blocked);
    expect(before.get('A')).toEqual({ dx: -400, dy: 0 });
    // The device goes. What changed is where it stood, with a little reach
    // round it: nowhere near where the label now is.
    const region = [{ l: 950, t: 70, r: 1050, b: 130 }];
    const after = placeLabels([a], { boxes: [], lines: new Map() }, { spots: new Map([['A', a]]), shifts: before, region });
    expect(after.get('A')).toBeUndefined();
  });

  it('are worked out again only near the pieces of the page that changed, not across the box round them all', () => {
    // Two labels far apart, each beside a device that would take its place
    // were it asked again; what changed is a long line running past the
    // first only, given piece by piece.
    const a: LabelSpot = { id: 'A', x: 100, y: 100, w: 60, h: 14, movable: true, alts: [{ x: 300, y: 100, nx: 0, ny: -1 }] };
    const b: LabelSpot = { id: 'B', x: 100, y: 3000, w: 60, h: 14, movable: true, alts: [{ x: 300, y: 3000, nx: 0, ny: -1 }] };
    const scene = { boxes: [], lines: new Map() };
    const before = placeLabels([a, b], scene);
    expect(before.size).toBe(0);
    // Now a device stands on each. The line changed along the top of the
    // page and down its far side: its pieces touch A's place and not B's,
    // though the box round the whole line holds both.
    const now = { boxes: [{ l: 80, t: 90, r: 120, b: 110 }, { l: 80, t: 2990, r: 120, b: 3010 }], lines: new Map() };
    const pieces = [{ l: 0, t: 0, r: 4000, b: 200 }, { l: 3800, t: 0, r: 4000, b: 4000 }];
    const previous = { spots: new Map([['A', a], ['B', b]]), shifts: before };
    const byPieces = placeLabels([a, b], now, { ...previous, region: pieces });
    expect(byPieces.get('A')).toEqual({ dx: 200, dy: 0 });
    expect(byPieces.has('B')).toBe(false);
    // The one box round both pieces reaches B, which is then asked again.
    const byBox = placeLabels([a, b], now, { ...previous, region: { l: 0, t: 0, r: 4000, b: 4000 } });
    expect(byBox.get('B')).toEqual({ dx: 200, dy: 0 });
  });

  it('ask for the scene only near the labels being placed', () => {
    const a: LabelSpot = { id: 'A', x: 100, y: 100, w: 60, h: 14, movable: true };
    const b: LabelSpot = { id: 'B', x: 9000, y: 9000, w: 60, h: 14, movable: true };
    const before = placeLabels([a, b], { boxes: [], lines: new Map() });
    const asked: boolean[] = [];
    const shifts = placeLabels(
      [a, b],
      (near) => {
        // Beside A, and beside B: only A is being placed.
        asked.push(near({ l: 90, t: 90, r: 110, b: 110 }), near({ l: 8990, t: 8990, r: 9010, b: 9010 }));
        return { boxes: [], lines: new Map() };
      },
      { spots: new Map([['A', a], ['B', b]]), shifts: before, region: [{ l: 0, t: 0, r: 300, b: 300 }] },
    );
    expect(asked).toEqual([true, false]);
    expect(shifts.size).toBe(0);
    // With nothing to place, the scene is not asked for at all.
    let calls = 0;
    placeLabels([a, b], () => { calls += 1; return { boxes: [], lines: new Map() }; }, { spots: new Map([['A', a], ['B', b]]), shifts: before, region: [] });
    expect(calls).toBe(0);
  });

  it('placed piece by piece after a device moved, are where a placement from nothing puts them', () => {
    // The dense page, one device after another moved, each time placed from
    // what was there before and the pieces that changed: the same answer
    // as the page placed from nothing.
    const cache: SpotCache = new WeakMap();
    let ns = nodes;
    let layout = layoutLinks(ns as never, edges as never, { shapeOf });
    let spots = labelSpots(edges, layout, (_id, lay) => lay.sBottom + 22, cache);
    let shifts = placeLabels(spots, sceneOf(ns, edges, layout, shapeOf as never, () => 22));
    const moves: [string, number, number][] = [['b2', 0, 40], ['t1', 35, 10], ['b0', -50, -30], ['t3', 20, 60], ['b2', 15, -40]];
    for (const [id, dx, dy] of moves) {
      const before = ns;
      ns = ns.map((n) => (n.id === id ? { ...n, position: { x: n.position.x + dx, y: n.position.y + dy } } : n));
      const next = layoutLinks(ns as never, edges as never, { shapeOf });
      const region: { l: number; t: number; r: number; b: number }[] = [];
      const reach = 220;
      const add = (l: number, t: number, r: number, b: number) => region.push({ l: l - reach, t: t - reach, r: r + reach, b: b + reach });
      for (const n of [before.find((x) => x.id === id)!, ns.find((x) => x.id === id)!]) add(n.position.x, n.position.y, n.position.x + 76, n.position.y + 76 + 80);
      for (const [eid, lay] of next) {
        const was = layout.get(eid)!;
        if (sameLayout(was, lay)) {
          next.set(eid, was);
          continue;
        }
        for (const l of [was, lay]) add(Math.min(l.s.x, l.t.x), Math.min(l.s.y, l.t.y), Math.max(l.s.x, l.t.x), Math.max(l.s.y, l.t.y));
      }
      const nextSpots = labelSpots(edges, next, (_id, lay) => lay.sBottom + 22, cache);
      for (const sp of nextSpots) if (!spots.includes(sp)) add(sp.x - sp.w / 2, sp.y - sp.h / 2, sp.x + sp.w / 2, sp.y + sp.h / 2);
      const scene = sceneOf(ns, edges, next, shapeOf as never, () => 22);
      const stepped = placeLabels(nextSpots, scene, { spots: new Map(spots.map((sp) => [sp.id, sp])), shifts, region });
      expect([...stepped].sort(), `after ${id}`).toEqual([...placeLabels(nextSpots, scene)].sort());
      layout = next;
      spots = nextSpots;
      shifts = stepped;
    }
  });

  // A device right under another, a hand apart: its address and status fill
  // the way between them, so nowhere on the link itself is clear.
  const close = (label: string) => {
    const at = (id: string, y: number, name: string) => ({ ...node(id, 0, y), data: { ...node(id, 0, y).data, label: name, showDetails: true, addresses: [{ address: '192.0.2.10' }] } });
    const ns = [at('top', 0, 'Core switch'), at('under', 130, 'Access switch 1')];
    const es = [{ id: 'e', source: 'top', target: 'under', sourceHandle: 'b', targetHandle: 't', data: { label, pathType: 'smoothstep' } }];
    const layout = layoutLinks(ns as never, es as never, { shapeOf });
    const spots = labelSpots(es, layout, (_id, lay) => lay.sBottom + 50);
    return { spots, layout, es, scene: sceneOf(ns, es, layout, shapeOf as never, () => 50) };
  };

  it('are written beside an address where the link has no clear place, never on it', () => {
    for (const label of ['10 Gb', 'Trunk VLAN 20,30,40']) {
      const { spots, scene } = close(label);
      const r = rectOf(spots[0]!, placeLabels(spots, scene).get('e'));
      expect(scene.boxes.filter((b) => meet(r, b)), label).toEqual([]);
      // Beside the link still: its own height, a name's half width off.
      expect(Math.max(r.l - 38, 38 - r.r), label).toBeLessThan(80);
      expect(r.b, label).toBeGreaterThan(76);
      expect(r.t, label).toBeLessThan(130);
    }
  });

  it('lie on another link\'s line sooner than on a device\'s address', () => {
    const { spots, scene } = close('10 Gb');
    // Lines all the way down on both sides of the address.
    const lines = new Map(scene.lines);
    for (let i = 0; i < 40; i += 1) if (Math.abs(i * 10 - 162) > 5) lines.set(`x${i}`, [i * 10 - 162, -200, i * 10 - 162, 400]);
    const r = rectOf(spots[0]!, placeLabels(spots, { boxes: scene.boxes, lines }).get('e'));
    expect(scene.boxes.filter((b) => meet(r, b))).toEqual([]);
  });

  it('count the line that says how many links a device has with what is written under it', () => {
    // Four links at the hub: its name is followed by "4 links", and the
    // address and status stand a line lower.
    const ns = [node('hub', 300, 0), ...[0, 1, 2, 3].map((i) => node(`l${i}`, i * 200, 300))];
    const es = [0, 1, 2, 3].map((i) => ({ id: `e${i}`, source: 'hub', target: `l${i}`, data: { label: 'x', pathType: 'straight' } }));
    const layout = layoutLinks(ns as never, es as never, { shapeOf });
    const under = (n: number) => sceneOf(ns, es.slice(0, n), layout, shapeOf as never, () => 50).boxes.find((b) => b.t === 76 && b.r > 300 && b.l < 380)!.b;
    expect(under(3)).toBe(126);
    expect(under(4)).toBe(140);
  });

  it('placed by hand, stay where they were put', () => {
    const fixed = { id: 'f', x: 100, y: 100, w: 60, h: 14, movable: false };
    const shifts = placeLabels([fixed], { boxes: [{ l: 80, t: 90, r: 120, b: 110 }], lines: new Map() });
    expect(shifts.has('f')).toBe(false);
  });
});
