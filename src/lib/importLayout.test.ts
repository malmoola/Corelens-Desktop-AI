import { describe, expect, it } from 'vitest';

import { IMPORT_COLUMNS, IMPORT_STEP_X, IMPORT_STEP_Y, placeBySite } from './importLayout';

describe('where imported devices are put down', () => {
  it('is the plain grid when no row names a site', () => {
    const { positions, blocks } = placeBySite(Array.from({ length: 8 }, () => ({})), { x: 80, y: 200 });
    expect(blocks).toEqual([]);
    expect(positions[0]).toEqual({ x: 80, y: 200 });
    expect(positions[IMPORT_COLUMNS - 1]).toEqual({ x: 80 + (IMPORT_COLUMNS - 1) * IMPORT_STEP_X, y: 200 });
    expect(positions[IMPORT_COLUMNS]).toEqual({ x: 80, y: 200 + IMPORT_STEP_Y });
  });

  it('keeps each site in a block of its own, in the order the sheet names them', () => {
    const rows = [{ site: 'B' }, { site: 'A' }, { site: 'B' }, { site: 'A' }, { site: ' B ' }];
    const { positions, blocks } = placeBySite(rows, { x: 0, y: 0 });
    expect(blocks).toEqual([{ site: 'B', indexes: [0, 2, 4] }, { site: 'A', indexes: [1, 3] }]);
    // B's three side by side on one row; A's two on a row well below it.
    expect(new Set([0, 2, 4].map((i) => positions[i]!.y)).size).toBe(1);
    expect(positions[1]!.y).toBe(positions[3]!.y);
    expect(positions[1]!.y - positions[0]!.y).toBeGreaterThan(IMPORT_STEP_Y);
    expect([positions[0]!.x, positions[2]!.x, positions[4]!.x]).toEqual([0, IMPORT_STEP_X, 2 * IMPORT_STEP_X]);
  });

  /** The box round a set of places, each a symbol's size. */
  const box = (places: { x: number; y: number }[]) => {
    const xs = places.map((p) => p.x);
    const ys = places.map((p) => p.y);
    return { left: Math.min(...xs), top: Math.min(...ys), right: Math.max(...xs) + 76, bottom: Math.max(...ys) + 76 };
  };
  const shape = (places: { x: number; y: number }[]) => {
    const b = box(places);
    return (b.right - b.left) / (b.bottom - b.top);
  };

  it('puts a large inventory down about as wide as a page is, not in a strip', () => {
    // Six columns whatever the count made 640 devices a strip 107 rows long.
    const { positions } = placeBySite(Array.from({ length: 640 }, () => ({})), { x: 80, y: 80 });
    expect(new Set(positions.map((p) => `${p.x},${p.y}`)).size).toBe(640);
    expect(shape(positions)).toBeGreaterThan(1);
    expect(shape(positions)).toBeLessThan(2.2);
    // Still a grid read row by row from the top left.
    expect(positions[0]).toEqual({ x: 80, y: 80 });
    expect(positions[1]).toEqual({ x: 80 + IMPORT_STEP_X, y: 80 });
  });

  it('keeps a small one in the six columns it always had', () => {
    for (const count of [1, 6, 7, 24, 36]) {
      const { positions } = placeBySite(Array.from({ length: count }, () => ({})), { x: 0, y: 0 });
      expect(new Set(positions.map((p) => p.x)).size, `${count}`).toBe(Math.min(count, IMPORT_COLUMNS));
    }
  });

  it('puts many sites down in rows of blocks, about as wide as a page is, in the sheet\'s order', () => {
    const rows = Array.from({ length: 16 * 40 }, (_, i) => ({ site: `Site ${String(Math.floor(i / 40) + 1).padStart(2, '0')}` }));
    const { positions, blocks } = placeBySite(rows, { x: 0, y: 0 });
    expect(blocks).toHaveLength(16);
    expect(shape(positions)).toBeGreaterThan(0.8);
    expect(shape(positions)).toBeLessThan(2.4);
    // No block's devices among another's, with room between them for a frame each.
    const boxes = blocks.map((b) => box(b.indexes.map((i) => positions[i]!)));
    for (let a = 0; a < boxes.length; a++) {
      for (let b = a + 1; b < boxes.length; b++) {
        const apart = Math.max(boxes[b]!.left - boxes[a]!.right, boxes[a]!.left - boxes[b]!.right, boxes[b]!.top - boxes[a]!.bottom, boxes[a]!.top - boxes[b]!.bottom);
        expect(apart, `${blocks[a]!.site} and ${blocks[b]!.site}`).toBeGreaterThanOrEqual(100);
      }
    }
    // Read like a page: the next block is to the right, or starts a row below.
    for (let i = 1; i < boxes.length; i++) {
      const before = boxes[i - 1]!;
      const here = boxes[i]!;
      expect(here.left > before.right || here.top > before.bottom, blocks[i]!.site).toBe(true);
      expect(here.top).toBeGreaterThanOrEqual(before.top);
    }
  });

  it('never puts two devices in one place', () => {
    const rows = Array.from({ length: 40 }, (_, i) => ({ site: i % 3 ? `S${i % 3}` : undefined }));
    const { positions } = placeBySite(rows, { x: 0, y: 0 });
    expect(new Set(positions.map((p) => `${p.x},${p.y}`)).size).toBe(40);
  });
});
