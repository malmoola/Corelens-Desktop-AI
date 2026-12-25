import { describe, expect, it } from 'vitest';

import { footprintOf } from './layoutFootprint';
import { LAYOUT_FIXTURES, campusOf } from './layoutFixtures';
import { anyOverlap } from './layoutPieces';
import { arrangePage, footprintsOf } from './layoutScope';
import { tierLayout } from './tierLayout';
import { APART, BESIDE, ROW_NEAR, tidyLayout, type TidyItem, type TidySection } from './tidyLayout';
import { isZone, laidOut } from './zones';
import type { TopoEdge, TopoNode } from '../state/store';
import { within } from './withinTime.fixture';

/** A 76 px symbol with a short name under it. */
const foot = (label = 'SW-1') => footprintOf({ width: 76, height: 76, label, address: '', links: 0, maintenance: false, under: true });
const at = (id: string, x: number, y: number, over: Partial<TidyItem> = {}): TidyItem => ({ id, x, y, foot: foot(id), locked: false, ...over });
const place = (items: readonly TidyItem[], id: string, r: ReturnType<typeof tidyLayout>) => {
  const it = items.find((i) => i.id === id)!;
  return r.moved.get(id) ?? { x: it.x, y: it.y };
};
const after = (items: readonly TidyItem[], r: ReturnType<typeof tidyLayout>): TidyItem[] => items.map((i) => ({ ...i, ...(r.moved.get(i.id) ?? {}) }));
const overlapping = (items: readonly TidyItem[]) => anyOverlap(items.map((i) => ({ at: { x: i.x, y: i.y }, foot: i.foot })));

/** A page's devices as Tidy is given them, each in the section it stands in. */
function itemsOf(nodes: TopoNode[], edges: TopoEdge[]): { items: TidyItem[]; sections: TidySection[] } {
  const devices = laidOut(nodes);
  const feet = footprintsOf(devices, edges);
  const zones = nodes.filter((n) => isZone(n));
  const box = (z: TopoNode) => ({ x: z.position.x, y: z.position.y, w: z.width ?? 320, h: z.height ?? 220 });
  return {
    items: devices.map((n) => {
      const cx = n.position.x + (n.width ?? 76) / 2;
      const cy = n.position.y + (n.height ?? 76) / 2;
      const z = zones.find((q) => cx >= box(q).x && cx <= box(q).x + box(q).w && cy >= box(q).y && cy <= box(q).y + box(q).h);
      const d = n.data as { locked?: boolean; placedBy?: string };
      return { id: n.id, x: n.position.x, y: n.position.y, foot: feet.get(n.id)!, locked: Boolean(d.locked), section: z?.id, asLaid: d.placedBy === 'layout' };
    }),
    sections: zones.map((z) => ({ id: z.id, ...box(z), locked: false })),
  };
}

describe('Tidy', () => {
  it('straightens a row that is nearly straight, to the height of its middle device', () => {
    const items = [at('a', 0, 100), at('b', 300, 108), at('c', 600, 96)];
    const r = tidyLayout(items);
    expect(r.rows).toBe(1);
    // Sorted by height they are c, a, b: the middle one is a.
    for (const id of ['a', 'b', 'c']) expect(place(items, id, r).y).toBe(100);
    // Nothing was crowded, so nothing moved along the row.
    expect(place(items, 'b', r).x).toBe(300);
    expect(place(items, 'c', r).x).toBe(600);
  });

  it('takes the lower of the two middle heights where a row is even in number', () => {
    const items = [at('a', 0, 100), at('b', 300, 106)];
    const r = tidyLayout(items);
    expect(place(items, 'a', r).y).toBe(100);
    expect(place(items, 'b', r).y).toBe(100);
  });

  it('leaves devices further apart in height than a row allows in rows of their own', () => {
    const items = [at('a', 0, 0), at('b', 300, ROW_NEAR + 1), at('c', 0, 300)];
    const r = tidyLayout(items);
    expect(r.rows).toBe(3);
    expect(place(items, 'b', r).y).toBe(ROW_NEAR + 1);
  });

  it('opens up two devices whose names sit on one another, by the least that makes room, shared between them', () => {
    const wide = foot('DISTRIBUTION-A1');
    const items = [at('a', 0, 0, { foot: wide }), at('b', 80, 0, { foot: wide })];
    const r = tidyLayout(items);
    const a = place(items, 'a', r);
    const b = place(items, 'b', r);
    expect(a.x).toBeLessThan(b.x);
    // The names and the room between them, and no more.
    expect(b.x - a.x).toBeCloseTo(wide.labelW + BESIDE, 5);
    // Each gave way as much as the other: the middle of the two stays.
    expect((a.x + b.x) / 2).toBeCloseTo(40, 5);
    expect(overlapping(after(items, r))).toBe(false);
  });

  it('keeps the order along a row and the order of the rows', () => {
    const items = [at('a', 0, 0), at('b', 20, 4), at('c', 40, 2), at('d', 10, 60), at('e', 30, 64)];
    const r = tidyLayout(items);
    const x = (id: string) => place(items, id, r).x;
    const y = (id: string) => place(items, id, r).y;
    expect(x('a')).toBeLessThan(x('b'));
    expect(x('b')).toBeLessThan(x('c'));
    expect(x('d')).toBeLessThan(x('e'));
    expect(y('a')).toBeLessThan(y('d'));
    expect(overlapping(after(items, r))).toBe(false);
  });

  it('moves a row down by what is missing when it stands on the names of the row above, and every row under it by as much', () => {
    const items = [at('a1', 0, 0), at('a2', 300, 0), at('b1', 0, 90), at('b2', 300, 90), at('c1', 0, 400), at('c2', 300, 400)];
    const r = tidyLayout(items);
    const f = foot('a1');
    // Clear of the name above by 12 px, both of the row together.
    expect(place(items, 'b1', r).y).toBeCloseTo(f.height + 6 + f.labelH + 12, 5);
    expect(place(items, 'b2', r).y).toBeCloseTo(place(items, 'b1', r).y, 5);
    // The row above stays; the row below went down by as much, so the gap
    // between the two lower rows is what it was.
    expect(r.moved.has('a1')).toBe(false);
    expect(place(items, 'c1', r).y - 400).toBeCloseTo(place(items, 'b1', r).y - 90, 5);
    expect(place(items, 'c2', r).y).toBeCloseTo(place(items, 'c1', r).y, 5);
  });

  it('moves the row above up when the device in the way below is locked, and leaves the locked one’s row-mate where it is', () => {
    // Centres at 100 and 188: the names of the upper row lie on the
    // symbols of the lower, whose first device is locked.
    const items = [at('a1', 0, 62), at('a2', 300, 62), at('b1', 0, 150, { locked: true }), at('b2', 300, 150)];
    expect(overlapping(items)).toBe(true);
    const r = tidyLayout(items);
    const now = after(items, r);
    expect(overlapping(now)).toBe(false);
    expect(r.moved.has('b1')).toBe(false);
    expect(place(items, 'b2', r).y).toBe(150);
    // The upper row moved as one, and no further than it had to.
    expect(place(items, 'a1', r).y).toBeCloseTo(place(items, 'a2', r).y, 5);
    expect(62 - place(items, 'a1', r).y).toBeLessThan(60);
    expect(tidyLayout(now).moved.size).toBe(0);
  });

  it('moves the device above clear of a locked device that stands in a row of its own', () => {
    const items = [at('a1', 0, 62), at('a2', 300, 62), at('held', 0, 150, { locked: true })];
    expect(overlapping(items)).toBe(true);
    const r = tidyLayout(items);
    const now = after(items, r);
    expect(overlapping(now)).toBe(false);
    expect(r.moved.has('held')).toBe(false);
    expect(place(items, 'a1', r).y).toBeCloseTo(place(items, 'a2', r).y, 5);
    expect(tidyLayout(now).moved.size).toBe(0);
  });

  it('moves the row under that as well where the first then stands on it', () => {
    const items = [at('a1', 0, 0), at('a2', 300, 0), at('b1', 0, 90), at('b2', 300, 90), at('c1', 0, 200), at('c2', 300, 200)];
    const r = tidyLayout(items);
    const now = after(items, r);
    expect(overlapping(now)).toBe(false);
    const y = (id: string) => now.find((i) => i.id === id)!.y;
    expect(y('c1')).toBeGreaterThan(200);
    expect(y('c1')).toBeCloseTo(y('c2'), 5);
    expect(y('b1')).toBeLessThan(y('c1'));
  });

  it('makes one row of devices put down by eye up to 30 px off it', () => {
    // A stand-in for a hand: the same offsets every time.
    let seed = 7;
    const off = () => {
      seed = (seed * 1103515245 + 12345) % 2147483648;
      return (seed / 2147483648) * 60 - 30;
    };
    const items: TidyItem[] = [];
    for (let i = 0; i < 12; i += 1) items.push(at(`r1-${i}`, i * 160, 100 + off()));
    for (let i = 0; i < 8; i += 1) items.push(at(`r2-${i}`, i * 160, 320 + off()));
    const r = tidyLayout(items);
    expect(r.rows).toBe(2);
    const now = after(items, r);
    expect(new Set(now.filter((i) => i.id.startsWith('r1-')).map((i) => Math.round(i.y * 10))).size).toBe(1);
    expect(new Set(now.filter((i) => i.id.startsWith('r2-')).map((i) => Math.round(i.y * 10))).size).toBe(1);
    // Nobody went further than the row was out.
    for (const i of items) expect(Math.abs(place(items, i.id, r).y - i.y)).toBeLessThanOrEqual(60);
    expect(tidyLayout(now).moved.size).toBe(0);
  });

  it('leaves two rows that are each level already as two rows, however near', () => {
    const items = [at('a', 0, 0), at('b', 300, 0), at('c', 150, 30), at('d', 450, 30)];
    const r = tidyLayout(items);
    expect(r.rows).toBe(2);
    expect(r.moved.size).toBe(0);
  });

  it('does not make one row of what is taller than a symbol', () => {
    // A slope, each 30 px under the one before: no row at all.
    const items = [0, 1, 2, 3, 4].map((i) => at(`s${i}`, i * 200, i * 30));
    const r = tidyLayout(items);
    expect(r.rows).toBe(5);
    expect(r.moved.size).toBe(0);
  });

  it('levels a device moved by hand to the row a layout made, and never the row to it', () => {
    const items = [at('a', 0, 100, { asLaid: true }), at('b', 200, 100, { asLaid: true }), at('c', 400, 100, { asLaid: true }), at('moved', 600, 122)];
    const r = tidyLayout(items);
    expect([...r.moved.keys()]).toEqual(['moved']);
    expect(place(items, 'moved', r).y).toBe(100);
  });

  it('does not level devices a layout put down at heights of their own', () => {
    const items = [at('a', 0, 100, { asLaid: true }), at('b', 200, 108, { asLaid: true }), at('c', 400, 96, { asLaid: true })];
    expect(tidyLayout(items).moved.size).toBe(0);
  });

  it('moves two devices that are in no row apart the nearer way, sharing the move', () => {
    // Side by side and nearly clear: along. One over the other: up and down.
    const beside = [at('a', 0, 0, { free: true }), at('b', 70, 50, { free: true })];
    const r1 = tidyLayout(beside);
    expect(overlapping(after(beside, r1))).toBe(false);
    expect(place(beside, 'a', r1).y).toBe(0);
    expect(place(beside, 'b', r1).y).toBe(50);
    expect(place(beside, 'a', r1).x).toBeLessThan(0);
    expect(0 - place(beside, 'a', r1).x).toBeCloseTo(place(beside, 'b', r1).x - 70, 5);
    const over = [at('a', 0, 0, { free: true }), at('b', 10, 80, { free: true })];
    const r2 = tidyLayout(over);
    expect(overlapping(after(over, r2))).toBe(false);
    expect(place(over, 'a', r2).x).toBe(0);
    expect(place(over, 'b', r2).x).toBe(10);
    expect(0 - place(over, 'a', r2).y).toBeCloseTo(place(over, 'b', r2).y - 80, 5);
  });

  it('leaves a symbol alone in the empty corner beside another, over the end of its long name', () => {
    // The name is far wider than the symbol over it; the neighbour's symbol
    // stands beside that symbol and above the name's end, on neither.
    const long = { ...at('LONG', 0, 0, { free: true }), foot: foot('CAMPUS-BUILDING-07-ACCESS') };
    const name = long.foot.labelW;
    expect(name).toBeGreaterThan(76 + 2 * 40);
    const beside = at('b', 76 + 8, -30, { free: true });
    expect(beside.x).toBeLessThan((76 + name) / 2);
    expect(tidyLayout([long, beside]).moved.size).toBe(0);
    // Lower, with its symbol on the name, it is in the way and is moved off.
    const on = at('b', 76 + 8, 30, { free: true });
    const r = tidyLayout([long, on]);
    expect(r.moved.size).toBeGreaterThan(0);
    expect(overlapping(after([long, on], r))).toBe(false);
  });
  it('moves a small name off the middle of a symbol the short way, in one go', () => {
    // The name of the upper one lies wholly inside the lower one's symbol:
    // up and down is the short way out, however narrow the name is.
    const pair = [at('a', 0, 0, { free: true }), at('b', 10, 80, { free: true })];
    const r = tidyLayout(pair);
    expect(overlapping(after(pair, r))).toBe(false);
    expect(place(pair, 'a', r).x).toBe(0);
    expect(place(pair, 'b', r).x).toBe(10);
    const rise = 0 - place(pair, 'a', r).y;
    expect(rise).toBeGreaterThan(0);
    expect(rise + (place(pair, 'b', r).y - 80)).toBeCloseTo(76 + 6 + pair[0]!.foot.labelH - 80 + APART, 5);
  });
  it('moves nothing at a second press, whatever the first left a hair apart', () => {
    for (const first of [11, 23, 57, 101]) {
      let seed = first;
      const rnd = () => {
        seed = (seed * 1103515245 + 12345) % 2147483648;
        return seed / 2147483648;
      };
      const items: TidyItem[] = [];
      for (let i = 0; i < 150; i += 1) items.push(at(`m${i}`, Math.round(rnd() * 1800), Math.round(rnd() * 1300), { asLaid: true, free: true }));
      const once = after(items, tidyLayout(items));
      expect(overlapping(once)).toBe(false);
      expect(tidyLayout(once).moved.size).toBe(0);
    }
  });
  it('keeps the shape of a crowded drawing that is not rows: no taller for its width than it was', () => {
    let seed = 11;
    const rnd = () => {
      seed = (seed * 1103515245 + 12345) % 2147483648;
      return seed / 2147483648;
    };
    const items: TidyItem[] = [];
    for (let i = 0; i < 150; i += 1) items.push(at(`m${i}`, Math.round(rnd() * 1800), Math.round(rnd() * 1300), { asLaid: true, free: true }));
    const size = (list: readonly TidyItem[]) => {
      const xs = list.map((i) => i.x);
      const ys = list.map((i) => i.y);
      return { w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys) };
    };
    expect(overlapping(items)).toBe(true);
    const r = tidyLayout(items);
    const now = after(items, r);
    expect(overlapping(now)).toBe(false);
    const was = size(items);
    const is = size(now);
    // Opened evenly: neither way by more than half again, and the two alike.
    expect(is.w).toBeLessThanOrEqual(was.w * 1.5);
    expect(is.h).toBeLessThanOrEqual(was.h * 1.5);
    expect(Math.abs(is.h / is.w - was.h / was.w)).toBeLessThan(0.12);
    expect(tidyLayout(now).moved.size).toBe(0);
  });

  it('does not move a locked device, and makes room round it', () => {
    const wide = foot('DISTRIBUTION-A1');
    const items = [at('a', 0, 0, { foot: wide }), at('held', 60, 0, { foot: wide, locked: true }), at('c', 100, 0, { foot: wide })];
    const r = tidyLayout(items);
    expect(r.moved.has('held')).toBe(false);
    expect(place(items, 'a', r).x).toBeLessThan(60);
    expect(place(items, 'c', r).x).toBeGreaterThan(60);
    expect(overlapping(after(items, r))).toBe(false);
  });

  it('gives a row with a locked device that device’s height', () => {
    const items = [at('a', 0, 100), at('held', 300, 108, { locked: true }), at('c', 600, 104)];
    const r = tidyLayout(items);
    expect(place(items, 'a', r).y).toBe(108);
    expect(place(items, 'c', r).y).toBe(108);
  });

  it('tidies the devices of a section among themselves', () => {
    // Level with a device outside the section, and not straightened to it.
    const items = [at('out', 0, 100), at('in1', 400, 106, { section: 'z' }), at('in2', 700, 110, { section: 'z' })];
    const r = tidyLayout(items, [{ id: 'z', x: 380, y: 80, w: 500, h: 200, locked: false }]);
    expect(place(items, 'out', r).y).toBe(100);
    expect(place(items, 'in1', r).y).toBe(106);
    expect(place(items, 'in2', r).y).toBe(106);
  });

  it('moves a section clear of a device that is not its own', () => {
    const wide = foot('DISTRIBUTION-A1');
    // Opening the two up brings the section's frame over the stranger,
    // which stood clear of it to its left.
    const items = [at('in1', 300, 0, { section: 'z', foot: wide }), at('in2', 330, 0, { section: 'z', foot: wide }), at('stranger', 190, 0)];
    const r = tidyLayout(items, [{ id: 'z', x: 280, y: -20, w: 146, h: 160, locked: false }]);
    const now = after(items, r);
    expect(overlapping(now)).toBe(false);
    expect(r.moved.has('stranger')).toBe(false);
    // The frame as it is drawn again: 20 px round its devices, as before.
    const mine = now.filter((i) => i.section === 'z');
    const left = Math.min(...mine.map((i) => i.x)) - 20;
    expect(left).toBeGreaterThanOrEqual(190 + 76);
    // The two keep the room between them that opening them up gave.
    expect(mine[1]!.x - mine[0]!.x).toBeCloseTo(wide.labelW + BESIDE, 5);
  });

  it('has nothing to do on a page that is tidy, and on one of none or one', () => {
    expect(tidyLayout([]).moved.size).toBe(0);
    expect(tidyLayout([at('only', 5, 5)]).moved.size).toBe(0);
    expect(tidyLayout([at('a', 0, 0), at('b', 400, 0), at('c', 0, 300)]).moved.size).toBe(0);
  });

  it('moves nothing the second time', () => {
    const wide = foot('DISTRIBUTION-A1');
    const items = [at('a', 0, 0, { foot: wide }), at('b', 30, 7, { foot: wide }), at('c', 50, 3, { foot: wide }), at('d', 20, 80), at('e', 40, 95), at('f', 400, 86)];
    const first = tidyLayout(items);
    expect(first.moved.size).toBeGreaterThan(0);
    expect(tidyLayout(after(items, first)).moved.size).toBe(0);
  });
});

describe('Tidy on the nine topologies', () => {
  for (const build of LAYOUT_FIXTURES) {
    const fixture = build();
    it(`moves nothing on ${fixture.key} as Arrange by layer left it`, () => {
      const nodes = fixture.nodes as TopoNode[];
      const edges = fixture.edges as TopoEdge[];
      const done = arrangePage(nodes, edges, tierLayout);
      const arranged = nodes.map((n) => {
        const to = done.moved.get(n.id);
        // Signed as the page signs what a layout placed.
        if (to) return { ...n, position: to, data: { ...n.data, placedBy: 'layout' } } as TopoNode;
        const f = done.frames.get(n.id);
        return f ? ({ ...n, position: { x: f.x, y: f.y }, width: f.width, height: f.height } as TopoNode) : n;
      });
      const { items, sections } = itemsOf(arranged, edges);
      expect(tidyLayout(items, sections).moved.size).toBe(0);
    });

    it(`leaves nothing on anything else on ${fixture.key} from where it starts, and moves nothing the second time`, () => {
      const { items, sections } = itemsOf(fixture.nodes as TopoNode[], fixture.edges as TopoEdge[]);
      const r = tidyLayout(items, sections);
      const now = after(items, r);
      expect(overlapping(now)).toBe(false);
      for (const i of items) if (i.locked) expect(r.moved.has(i.id)).toBe(false);
      expect(tidyLayout(now, sections).moved.size).toBe(0);
    });
  }

  it('is done with a thousand devices in well under a second, and five thousand in three', () => {
    for (const [count, limit] of [[1000, 600], [5000, 3000]] as const) {
      const f = campusOf(count);
      const { items, sections } = itemsOf(f.nodes as TopoNode[], f.edges as TopoEdge[]);
      const t0 = performance.now();
      tidyLayout(items, sections);
      expect(performance.now() - t0).toBeLessThan(within(limit));
    }
  });
});
