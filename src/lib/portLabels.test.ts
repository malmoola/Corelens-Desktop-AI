import { describe, expect, it } from 'vitest';

import { centreLabelFraction, chipWidthOf, nameBlockHeight, placePortChip, portChipBox, portLabelAnchors, pushChips } from './portLabels';
import { pointsRead } from './pathMeasure';

describe('where a port label sits', () => {
  it('is beside the line, a fixed way along, further for each parallel cable', () => {
    const a = placePortChip({ len: 400, rank: 0, endY: 0, dirY: 0, nameBottom: null, centreW: 0, chipW: 60 });
    expect(a).toEqual({ along: 32, off: 36 });
    const b = placePortChip({ len: 400, rank: 1, endY: 0, dirY: 0, nameBottom: null, centreW: 0, chipW: 60 });
    expect(b.along).toBe(98);
    // A short link keeps the chip on its own half.
    expect(placePortChip({ len: 70, rank: 0, endY: 0, dirY: 0, nameBottom: null, centreW: 0, chipW: 60 }).along).toBe(28);
  });

  it('clears the device\'s name when the link leaves downward through it', () => {
    // The glyph ends at y=63 (the tile's bottom), the name block ends at 110.
    const p = placePortChip({ len: 180, rank: 0, endY: 63, dirY: 1, nameBottom: 110, centreW: 0, chipW: 60 });
    expect(p.along).toBe(55); // 110 + 8 - 63
    // Sideways, the name is not in the way.
    expect(placePortChip({ len: 180, rank: 0, endY: 63, dirY: 0, nameBottom: 110, centreW: 0, chipW: 60 }).along).toBe(32);
    // On a very short link the name is unavoidable: the middle is the limit.
    expect(placePortChip({ len: 80, rank: 0, endY: 63, dirY: 1, nameBottom: 110, centreW: 0, chipW: 60 }).along).toBe(40);
  });

  it('steps outside the centre label when level with it', () => {
    const p = placePortChip({ len: 100, rank: 0, endY: 0, dirY: 1, nameBottom: 40, centreW: 90, chipW: 60 });
    expect(p.along).toBe(48);
    expect(p.off).toBe(45 + 30 + 6);
  });

  it('slides the centre label down past a name the middle would sit on, and not otherwise', () => {
    // A 110-long link down from a glyph whose name block ends 66 below the top; the link leaves at 2.7.
    expect(centreLabelFraction({ len: 110, endY: 2.7, dirY: 1, nameBottom: 66 })).toBeCloseTo(0.666);
    expect(centreLabelFraction({ len: 400, endY: 2.7, dirY: 1, nameBottom: 66 })).toBe(0.5);
    expect(centreLabelFraction({ len: 110, endY: 2.7, dirY: 0, nameBottom: 66 })).toBe(0.5);
    expect(centreLabelFraction({ len: 110, endY: 2.7, dirY: 1, nameBottom: null })).toBe(0.5);
    // Never past three quarters.
    expect(centreLabelFraction({ len: 80, endY: 2.7, dirY: 1, nameBottom: 66 })).toBe(0.75);
  });

  it('knows the name block from what the glyph shows', () => {
    expect(nameBlockHeight({ label: 'SW' })).toBe(22);
    expect(nameBlockHeight({ label: 'SW', showDetails: true })).toBe(36);
    expect(nameBlockHeight({ label: 'SW', showDetails: true, addresses: [{ address: '192.0.2.1' }] })).toBe(50);
    expect(nameBlockHeight({ label: 'SW', showDetails: true, addresses: [{ address: '192.0.2.1' }], maintenance: true })).toBe(64);
    expect(chipWidthOf('Gi1/0/48')).toBeCloseTo(63.2);
  });
});

describe('pushing chips apart', () => {
  const chip = (key: string, x: number, y: number, extra: Partial<import('./portLabels').ChipBox> = {}) => ({ key, x, y, w: 60, h: 18, ux: 0, uy: 1, ...extra });
  const overlaps = (a: { x: number; y: number }, b: { x: number; y: number }) => Math.abs(a.x - b.x) < 60 && Math.abs(a.y - b.y) < 18;

  it('leaves chips that do not touch where they are', () => {
    const out = pushChips([chip('a', 0, 0), chip('b', 200, 0)]);
    expect(out.get('a')).toEqual({ x: 0, y: 0 });
    expect(out.get('b')).toEqual({ x: 200, y: 0 });
  });

  it('slides the later chip along its own link until it clears', () => {
    const out = pushChips([chip('b', 10, 4), chip('a', 0, 0)]);
    expect(out.get('a')).toEqual({ x: 0, y: 0 });
    const b = out.get('b')!;
    expect(b.x).toBe(10); // along its link, which runs straight down
    expect(overlaps(out.get('a')!, b)).toBe(false);
  });

  it('clears a whole stack of chips at one device', () => {
    const chips = ['a', 'b', 'c', 'd'].map((k) => chip(k, 0, 0, { ux: 0.6, uy: 0.8 }));
    const out = pushChips(chips);
    const placed = [...out.values()];
    for (let i = 0; i < placed.length; i += 1) {
      for (let j = i + 1; j < placed.length; j += 1) expect(overlaps(placed[i]!, placed[j]!)).toBe(false);
    }
  });

  it('never moves a chip placed by hand, and works round it', () => {
    const out = pushChips([chip('a', 0, 0), chip('z', 0, 0, { fixed: true })]);
    expect(out.get('z')).toEqual({ x: 0, y: 0 });
    expect(overlaps(out.get('a')!, out.get('z')!)).toBe(false);
  });

  it('gives up after a short distance rather than wandering down the link', () => {
    const wall = Array.from({ length: 40 }, (_, i) => chip(`a${String(i).padStart(2, '0')}`, 0, i * 10, { fixed: true }));
    const out = pushChips([...wall, chip('b', 0, 0)]);
    expect(out.get('b')!.y).toBeLessThanOrEqual(16 * 6);
  });

  it('is the same answer whatever order the chips are given in', () => {
    const chips = [chip('a', 0, 0), chip('b', 5, 5), chip('c', 8, -3, { ux: 1, uy: 0 })];
    const one = pushChips(chips);
    const two = pushChips([...chips].reverse());
    expect([...two.entries()].sort()).toEqual([...one.entries()].sort());
  });
});

describe('a port chip on a device', () => {
  it('is slid along its link off the device', () => {
    const chip = { key: 'e1:s', x: 100, y: 100, w: 40, h: 14, ux: 1, uy: 0 };
    const device = { x: 100, y: 100, w: 60, h: 60 };
    const at = pushChips([chip], [device]).get('e1:s')!;
    expect(Math.abs(at.x - device.x) * 2 >= device.w + chip.w).toBe(true);
    expect(at.y).toBe(100);
  });

  it('stays where it is when it is clear of every device', () => {
    const chip = { key: 'e1:s', x: 300, y: 100, w: 40, h: 14, ux: 1, uy: 0 };
    expect(pushChips([chip], [{ x: 100, y: 100, w: 60, h: 60 }]).get('e1:s')).toEqual({ x: 300, y: 100 });
  });
});

describe('what a moving link pays for its port labels', () => {
  // A long curved link: its track is some dozens of places along it.
  const path = 'M 0 0 C 0 500 1500 300 1500 800';
  const link = (p: string) => ({ id: 'l1', path: p, rank: 0, centreW: 0, source: { text: 'Te1/0/1', nameBottom: null }, target: { text: 'Gi1/0/1', nameBottom: null } });

  it('an anchor is its resting place; the places it may be pushed to are worked out when first read', () => {
    const a = portLabelAnchors(link(path))!;
    const before = pointsRead();
    expect(Number.isFinite(a.s.x) && Number.isFinite(a.s.y) && Number.isFinite(a.t.x) && Number.isFinite(a.t.y)).toBe(true);
    expect(pointsRead()).toBe(before);
    const track = a.s.track;
    expect(track.length).toBeGreaterThan(20);
    expect(pointsRead()).toBeGreaterThan(before);
    // Worked out once: read again, it is the same list.
    const after = pointsRead();
    expect(a.s.track).toBe(track);
    expect(pointsRead()).toBe(after);
    // The first place tried is across the line from where the chip rests.
    expect(Math.hypot(track[0]!.x - a.s.x, track[0]!.y - a.s.y)).toBeGreaterThan(10);
    expect(Math.hypot(track[0]!.x - a.s.x, track[0]!.y - a.s.y)).toBeLessThan(120);
  });

  it('placing both ends of a link reads a few dozen points of its path, not hundreds', () => {
    // A path not measured before: each frame of a drag is one.
    const moved = 'M 3 1 C 3 501 1503 301 1503 801';
    const before = pointsRead();
    const a = portLabelAnchors(link(moved))!;
    const s = portChipBox('l1:s', a.s, 'Te1/0/1', undefined, moved);
    const t = portChipBox('l1:t', a.t, 'Gi1/0/1', undefined, moved);
    expect(s && t).toBeTruthy();
    const resting = pointsRead() - before;
    expect(resting).toBeLessThan(80);
    // The whole track of one end alone is several times that.
    void a.s.track;
    expect(pointsRead() - before - resting).toBeGreaterThan(resting * 2);
  });

  it('a chip clear where it rests is placed without its track being read', () => {
    let read = 0;
    const chip = { key: 'a:s', x: 0, y: 0, w: 40, h: 14, ux: 1, uy: 0, get track() { read += 1; return [{ x: 0, y: 0 }, { x: 60, y: 0 }]; } };
    expect(pushChips([chip]).get('a:s')).toEqual({ x: 0, y: 0 });
    expect(read).toBe(0);
    // In the way of another, it is: and moves along it.
    const fixed = { key: 'b:s', x: 0, y: 0, w: 40, h: 14, ux: 0, uy: 0, fixed: true };
    expect(pushChips([chip, fixed]).get('a:s')).toEqual({ x: 60, y: 0 });
    expect(read).toBe(1);
  });

  it('pushed along a track or without one, a chip lands where it did before tracks were read late', () => {
    const blocker = { key: 'a:fixed', x: 0, y: 0, w: 40, h: 14, ux: 0, uy: 0, fixed: true };
    // With a track and no free place on it: not drawn.
    expect(pushChips([blocker, { key: 'b:s', x: 0, y: 0, w: 40, h: 14, ux: 1, uy: 0, track: [{ x: 0, y: 0 }, { x: 10, y: 0 }] }]).get('b:s')).toEqual({ x: 0, y: 0, hidden: true });
    // Without one: slid along its own direction until clear.
    const slid = pushChips([blocker, { key: 'b:s', x: 0, y: 0, w: 40, h: 14, ux: 1, uy: 0 }]).get('b:s')!;
    expect(slid.x).toBeGreaterThan(40);
    expect(slid.y).toBe(0);
  });
});
