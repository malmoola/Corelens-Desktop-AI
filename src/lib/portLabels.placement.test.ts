import { describe, expect, it } from 'vitest';

import { measurePath, pointAtLength } from './pathMeasure';
import { CHIP_H, chipWidthOf, placePortChip, portAnchors, portLabelScale, pushChips, type ChipBox } from './portLabels';

/** The nearest a chip's box comes to a path, and how far along the path
 *  (as a share of its length) that nearest point is. */
function nearest(d: string, c: { x: number; y: number; w: number; h: number }): { gap: number; at: number } {
  const m = measurePath(d);
  let gap = Infinity;
  let at = 0;
  for (let l = 0; l <= m.total; l += 1) {
    const p = pointAtLength(m, l)!;
    const dx = Math.max(0, Math.abs(p.x - c.x) - c.w / 2);
    const dy = Math.max(0, Math.abs(p.y - c.y) - c.h / 2);
    const g = Math.hypot(dx, dy);
    if (g < gap) {
      gap = g;
      at = l / m.total;
    }
  }
  return { gap, at };
}

const LARGEST = portLabelScale(0.01);
const anchorsFor = (d: string, k: number, s = 'Gi1/0/48', t = 'Port 0', rank = 0) =>
  portAnchors(d, rank, {
    source: { nameBottom: null, chipW: chipWidthOf(s, k) },
    target: { nameBottom: null, chipW: chipWidthOf(t, k) },
    centreW: 0,
    chipH: CHIP_H * k,
  })!;

// A link down out of a switch, across, and down into an access point: the
// shape a smooth-step link between two tiers takes.
const STEP = 'M 0 0 L 0 120 L 400 120 L 400 240';
const STRAIGHT_DOWN = 'M 0 0 L 0 300';
const LEVEL = 'M 0 0 L 600 0';

describe('a port label on its link', () => {
  for (const k of [1, LARGEST]) {
    it(`sits beside its own link, near its own end, at scale ${k}`, () => {
      for (const d of [STEP, STRAIGHT_DOWN, LEVEL]) {
        const a = anchorsFor(d, k);
        const s = { x: a.s.x, y: a.s.y, w: chipWidthOf('Gi1/0/48', k), h: CHIP_H * k };
        const t = { x: a.t.x, y: a.t.y, w: chipWidthOf('Port 0', k), h: CHIP_H * k };
        const ns = nearest(d, s);
        const nt = nearest(d, t);
        // Beside the line: a few units off it, never across the room.
        expect(ns.gap, `${d} source`).toBeLessThanOrEqual(7);
        expect(nt.gap, `${d} target`).toBeLessThanOrEqual(7);
        // Each at its own end of the link.
        expect(ns.at, `${d} source`).toBeLessThan(0.45);
        expect(nt.at, `${d} target`).toBeGreaterThan(0.55);
      }
    });
  }

  it('is set off a level run by half its height, not half its width', () => {
    const k = LARGEST;
    const w = chipWidthOf('TenGigabitEthernet1/1/5', k);
    const level = placePortChip({ len: 600, rank: 0, endY: 0, dirY: 0, nameBottom: null, centreW: 0, chipW: w, chipH: CHIP_H * k, normal: { x: 0, y: -1 } });
    expect(level.off).toBe((CHIP_H * k) / 2 + 6);
    const upright = placePortChip({ len: 600, rank: 0, endY: 0, dirY: 1, nameBottom: null, centreW: 0, chipW: w, chipH: CHIP_H * k, normal: { x: 1, y: 0 } });
    expect(upright.off).toBe(w / 2 + 6);
  });

  it('grows no larger than half as large again zoomed out', () => {
    expect(LARGEST).toBe(1.5);
    expect(portLabelScale(1)).toBe(1);
  });
});

describe('crowded ends', () => {
  // Eight links out of one switch's bottom, fanning to eight access points
  // in a row below: they share the drop out of the switch, so their chips
  // there are pushed along their own links.
  const fan = Array.from({ length: 8 }, (_, i) => {
    const x = (i - 3.5) * 120;
    return { id: `e${i}`, d: `M 0 0 L 0 ${60 + i * 4} L ${x} ${60 + i * 4} L ${x} 260`, s: `Fi1/0/${i + 1}`, t: 'Port 0' };
  });

  for (const k of [1, LARGEST]) {
    it(`keeps every chip it draws on its own link, near its own end, at scale ${k}`, () => {
      const boxes: (ChipBox & { d: string; end: 's' | 't' })[] = [];
      for (const f of fan) {
        const a = anchorsFor(f.d, k, f.s, f.t);
        for (const end of ['s', 't'] as const) {
          const text = end === 's' ? f.s : f.t;
          boxes.push({ key: `${f.id}:${end}`, x: a[end].x, y: a[end].y, w: chipWidthOf(text, k), h: CHIP_H * k, ux: a[end].ux, uy: a[end].uy, track: a[end].track, d: f.d, end });
        }
      }
      const out = pushChips(boxes);
      let drawn = 0;
      for (const b of boxes) {
        const at = out.get(b.key)!;
        if (at.hidden) continue;
        drawn += 1;
        const n = nearest(b.d, { x: at.x, y: at.y, w: b.w, h: b.h });
        expect(n.gap, b.key).toBeLessThanOrEqual(7);
        if (b.end === 's') expect(n.at, b.key).toBeLessThan(0.5);
        else expect(n.at, b.key).toBeGreaterThan(0.5);
      }
      // Every access point's own chip has room at its end.
      expect(drawn).toBeGreaterThanOrEqual(fan.length);
      // And none of those drawn lands on another.
      const shown = boxes.filter((b) => !out.get(b.key)!.hidden).map((b) => ({ ...b, ...out.get(b.key)! }));
      for (let i = 0; i < shown.length; i += 1) {
        for (let j = i + 1; j < shown.length; j += 1) {
          const p = shown[i]!;
          const q = shown[j]!;
          const meet = Math.abs(p.x - q.x) * 2 < p.w + q.w && Math.abs(p.y - q.y) * 2 < p.h + q.h;
          expect(meet, `${p.key} ${q.key}`).toBe(false);
        }
      }
    });
  }

  it('hides a chip that has no free place on its link rather than moving it off', () => {
    const d = 'M 0 0 L 0 100 L 200 100';
    const a = anchorsFor(d, 1);
    const chip: ChipBox = { key: 'e:s', x: a.s.x, y: a.s.y, w: 60, h: 18, ux: a.s.ux, uy: a.s.uy, track: a.s.track };
    // A wall of chips placed by hand over the whole of its half of the link.
    const wall: ChipBox[] = Array.from({ length: 30 }, (_, i) => ({ key: `w${String(i).padStart(2, '0')}`, x: i < 12 ? 0 : (i - 12) * 6, y: i < 12 ? i * 9 : 100, w: 80, h: 30, ux: 0, uy: 0, fixed: true }));
    expect(pushChips([...wall, chip]).get('e:s')!.hidden).toBe(true);
  });
});
