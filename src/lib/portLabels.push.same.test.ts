import { describe, expect, it } from 'vitest';

import { pushChips, type ChipAt, type ChipBox } from './portLabels';

// The pass that pushes port chips apart keeps what it has placed in a grid
// whose cells are named by a number. It has to put every chip where the pass
// did when a cell was named by text, which is kept here to be compared with.

const PUSH_STEP = 6;
const PUSH_STEPS = 16;
const PUSH_GAP = 2;
const CELL = 96;

function pushedBefore(
  chips: readonly ChipBox[],
  /** What chips keep off besides each other: the devices, by their middle
   *  and size, as the chips are given. */
  obstacles: readonly { x: number; y: number; w: number; h: number }[] = [],
): Map<string, ChipAt> {
  const order = [...chips].sort((a, b) => (a.fixed === b.fixed ? (a.key < b.key ? -1 : a.key > b.key ? 1 : 0) : a.fixed ? -1 : 1));
  const grid = new Map<string, { x: number; y: number; w: number; h: number }[]>();
  const cellsOf = (x: number, y: number, w: number, h: number) => {
    const out: string[] = [];
    for (let cx = Math.floor((x - w / 2) / CELL); cx <= Math.floor((x + w / 2) / CELL); cx += 1) {
      for (let cy = Math.floor((y - h / 2) / CELL); cy <= Math.floor((y + h / 2) / CELL); cy += 1) out.push(`${cx},${cy}`);
    }
    return out;
  };
  const hits = (x: number, y: number, w: number, h: number) => {
    for (const cell of cellsOf(x, y, w, h)) {
      for (const o of grid.get(cell) ?? []) {
        if (Math.abs(o.x - x) * 2 < o.w + w + PUSH_GAP * 2 && Math.abs(o.y - y) * 2 < o.h + h + PUSH_GAP * 2) return true;
      }
    }
    return false;
  };
  for (const o of obstacles) {
    for (const cell of cellsOf(o.x, o.y, o.w, o.h)) {
      const list = grid.get(cell);
      if (list) list.push(o);
      else grid.set(cell, [o]);
    }
  }
  const out = new Map<string, ChipAt>();
  for (const c of order) {
    let { x, y } = c;
    // A chip that is clear where it rests stays there, and its track is
    // never read: a track is worked out when it is first asked for.
    if (!c.fixed && hits(x, y, c.w, c.h)) {
      const track = c.track;
      if (track) {
        const free = track.find((p) => !hits(p.x, p.y, c.w, c.h));
        if (!free) {
          out.set(c.key, { x, y, hidden: true });
          continue;
        }
        ({ x, y } = free);
      } else {
        for (let i = 0; i < PUSH_STEPS && hits(x, y, c.w, c.h); i += 1) {
          x += c.ux * PUSH_STEP;
          y += c.uy * PUSH_STEP;
        }
      }
    }
    const placed = { x, y, w: c.w, h: c.h };
    for (const cell of cellsOf(x, y, c.w, c.h)) {
      const list = grid.get(cell);
      if (list) list.push(placed);
      else grid.set(cell, [placed]);
    }
    out.set(c.key, { x, y });
  }
  return out;
}


function seeded(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

describe('pushing chips apart', () => {
  it('puts every chip where it did before, on pages of crowded chips either side of the origin', () => {
    const rand = seeded(424242);
    let moved = 0;
    let hidden = 0;
    for (let page = 0; page < 60; page++) {
      const span = 200 + rand() * 1800;
      const at = () => Math.round((rand() - 0.5) * 2 * span * 10) / 10;
      const obstacles = Array.from({ length: 5 + Math.floor(rand() * 60) }, () => ({ x: at(), y: at(), w: 76, h: 76 + Math.round(rand() * 40) }));
      const chips: ChipBox[] = Array.from({ length: 10 + Math.floor(rand() * 300) }, (_, i) => {
        const angle = rand() * Math.PI * 2;
        const x = at();
        const y = at();
        const ux = Math.cos(angle);
        const uy = Math.sin(angle);
        const kind = rand();
        return {
          key: `e${i}:${i % 2 ? 's' : 't'}`, x, y, w: 30 + Math.round(rand() * 60), h: 14, ux, uy,
          ...(kind < 0.08 ? { fixed: true } : {}),
          ...(kind > 0.5 ? { track: Array.from({ length: Math.floor(rand() * 9) }, (_, k) => ({ x: x + ux * 8 * (k + 1), y: y + uy * 8 * (k + 1) })) } : {}),
        } as ChipBox;
      });
      const want = pushedBefore(chips, obstacles);
      const got = pushChips(chips, obstacles);
      expect([...got], `page ${page}`).toEqual([...want]);
      for (const [key, place] of got) {
        const c = chips.find((x) => x.key === key)!;
        if (place.hidden) hidden++;
        else if (place.x !== c.x || place.y !== c.y) moved++;
      }
    }
    // The pages are crowded enough to be worth comparing on.
    expect(moved).toBeGreaterThan(500);
    expect(hidden).toBeGreaterThan(20);
  });
});
