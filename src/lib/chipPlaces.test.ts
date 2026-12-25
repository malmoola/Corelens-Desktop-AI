import { describe, expect, it } from 'vitest';

import { placeChips, type ChipBox } from './chipPlaces';

const H = 22;
const chip = (id: string, x: number, y: number, over: Partial<ChipBox> = {}): ChipBox => ({ id, x, y, w: 95, worst: 'unknown', ...over });
/** The pairs that lie over each other, as they are placed. */
function overlaps(chips: ChipBox[], { shifts, tight }: ReturnType<typeof placeChips> = placeChips(chips, H)): string[] {
  const at = chips.filter((c) => !tight.has(c.id)).map((c) => ({ ...c, x: c.x + (shifts.get(c.id)?.dx ?? 0), y: c.y + (shifts.get(c.id)?.dy ?? 0) }));
  const out: string[] = [];
  at.forEach((a, i) => at.slice(i + 1).forEach((b) => {
    if (Math.abs(a.x - b.x) < (a.w + b.w) / 2 && Math.abs(a.y - b.y) < H) out.push(`${a.id}/${b.id}`);
  }));
  return out;
}

describe('the places of the chips over folded fans', () => {
  it('leaves a chip under its device where nothing is in the way', () => {
    const { shifts, tight } = placeChips([chip('a', 0, 0), chip('b', 200, 0), chip('c', 0, 60)], H);
    expect([shifts.size, tight.size]).toEqual([0, 0]);
  });

  it('keeps sixteen chips of a tight row of switches apart, each near its own', () => {
    // As a page of 640 devices is imported: a switch every 36 pixels.
    const row = Array.from({ length: 16 }, (_, i) => chip(`d${i}`, i * 36, 0));
    expect(overlaps(row, { shifts: new Map(), tight: new Set() })).not.toEqual([]);
    expect(overlaps(row)).toEqual([]);
    const { shifts, tight } = placeChips(row, H);
    expect(tight.size).toBe(0);
    for (const { dx, dy } of shifts.values()) expect(Math.hypot(dx, dy)).toBeLessThan(80);
  });

  it('leaves out of a crowd what has no place near its own, and never what is down while there is room', () => {
    // A hundred switches in a row at 2 %: a wall of chips would hide them.
    const row = Array.from({ length: 108 }, (_, i) => chip(`d${i}`, i * 9, 0, i % 20 === 7 ? { worst: 'down' } : {}));
    const { shifts, tight } = placeChips(row, H);
    expect(overlaps(row)).toEqual([]);
    expect(tight.size).toBeGreaterThan(50);
    expect(row.filter((c) => c.worst === 'down' && tight.has(c.id))).toEqual([]);
    for (const { dx, dy } of shifts.values()) expect([Math.hypot(dx, dy) < 140, dy >= 0]).toEqual([true, true]);
  });

  it('gives the place to the chip that says something is down', () => {
    const pair = [chip('quiet', 0, 0), chip('down', 40, 0, { worst: 'down', w: 150 }), chip('warned', 20, 0, { worst: 'warning' })];
    const { shifts } = placeChips(pair, H);
    expect(shifts.has('down')).toBe(false);
    expect(shifts.has('quiet') && shifts.has('warned')).toBe(true);
    expect(overlaps(pair)).toEqual([]);
  });

  it('says the same for the same chips in any order', () => {
    const row = Array.from({ length: 8 }, (_, i) => chip(`d${i}`, i * 30, i % 2));
    expect([...placeChips([...row].reverse(), H).shifts].sort()).toEqual([...placeChips(row, H).shifts].sort());
  });
});
