import { describe, expect, it } from 'vitest';

import { PAPERS, describePage, fitOnSheet, layoutSheet, paperById, sheetSize, sheetsFor, tileRects } from './paper';

const a4 = paperById('a4');

describe('paper sizes', () => {
  it('knows A4 at 96 dpi', () => {
    // 210x297mm. An SVG width is CSS pixels, and a browser prints at 96 dpi.
    expect(a4.width).toBe(794);
    expect(a4.height).toBe(1123);
  });

  it('turns a page on its side for landscape', () => {
    expect(sheetSize(a4, 'landscape')).toEqual({ w: 1123, h: 794 });
    expect(sheetSize(a4, 'portrait')).toEqual({ w: 794, h: 1123 });
  });

  it('falls back to fitting the diagram for anything it does not know', () => {
    expect(paperById('foolscap').id).toBe('fit');
    expect(paperById(undefined).id).toBe('fit');
  });

  it('offers a real range of sizes', () => {
    expect(PAPERS.map((p) => p.id)).toContain('a3');
    expect(PAPERS.map((p) => p.id)).toContain('tabloid');
  });
});

describe('fitOnSheet', () => {
  const sheet = sheetSize(a4, 'landscape'); // 1123 x 794

  it('shrinks a large diagram to fit inside the margins', () => {
    const p = fitOnSheet({ width: 3000, height: 1000 }, sheet, 36)!;
    expect(p.scale).toBeCloseTo((1123 - 72) / 3000, 4);
    expect(p.width).toBe(1123);
  });

  it('never enlarges a small one', () => {
    // A diagram with four devices blown up to fill A3 is four devices with
    // enormous text on a big sheet.
    const p = fitOnSheet({ width: 200, height: 120 }, sheet, 36)!;
    expect(p.scale).toBe(1);
  });

  it('centres what it places', () => {
    const p = fitOnSheet({ width: 200, height: 120 }, sheet, 36)!;
    expect(p.x).toBeCloseTo((1123 - 200) / 2, 4);
    expect(p.y).toBeCloseTo((794 - 120) / 2, 4);
  });

  it('fits by whichever side runs out first', () => {
    const tall = fitOnSheet({ width: 100, height: 4000 }, sheet, 36)!;
    expect(tall.scale).toBeCloseTo((794 - 72) / 4000, 4);
  });

  it('has nothing to say when the page is the diagram', () => {
    expect(fitOnSheet({ width: 500, height: 500 }, { w: 0, h: 0 })).toBeNull();
  });
});

describe('sheetsFor', () => {
  const sheet = sheetSize(a4, 'landscape');

  it('is one sheet for something that fits', () => {
    expect(sheetsFor({ width: 800, height: 500 }, sheet)).toEqual({ across: 1, down: 1, total: 1 });
  });

  it('counts the sheets a wide diagram covers at its own size', () => {
    // For the case the fit does not serve: printed across pages and taped
    // together, rather than shrunk until the port labels cannot be read.
    const s = sheetsFor({ width: 3000, height: 700 }, sheet, 36);
    expect(s.across).toBe(3);
    expect(s.down).toBe(1);
    expect(s.total).toBe(3);
  });

  it('counts both ways for something large in both', () => {
    const s = sheetsFor({ width: 3000, height: 2000 }, sheet, 36);
    expect(s.total).toBe(s.across * s.down);
    expect(s.total).toBeGreaterThan(3);
  });

  it('is always at least one sheet', () => {
    expect(sheetsFor({ width: 1, height: 1 }, { w: 0, h: 0 }).total).toBe(1);
  });
});

describe('describePage', () => {
  it('reads the way someone would say it', () => {
    expect(describePage(a4, 'landscape')).toBe('A4 landscape');
    expect(describePage(paperById('fit'), 'portrait')).toBe('sized to the diagram');
  });
});

describe('tileRects', () => {
  it('a diagram that fits is one sheet', () => {
    const t = tileRects({ x: 0, y: 0, width: 500, height: 400 }, { w: 800, h: 600 }, 36);
    expect(t).toHaveLength(1);
    expect(t[0]).toMatchObject({ row: 0, col: 0 });
  });

  it('splits a wide diagram into a row of full-size tiles', () => {
    // usable width = 800 - 72 = 728; 1600 wide -> 3 columns.
    const t = tileRects({ x: 0, y: 0, width: 1600, height: 400 }, { w: 800, h: 600 }, 36);
    expect(t).toHaveLength(3);
    expect(t.map((s) => s.col)).toEqual([0, 1, 2]);
    expect(t[1]!.x).toBeCloseTo(728, 0);
    expect(t[0]!.w).toBeCloseTo(728, 0);
  });

  it('tiles a grid row-major', () => {
    const t = tileRects({ x: 10, y: 20, width: 1600, height: 1200 }, { w: 800, h: 600 }, 36);
    // 3 across (1600/728) x 3 down (1200/528) = 9
    expect(t).toHaveLength(9);
    expect(t[0]).toMatchObject({ row: 0, col: 0, x: 10, y: 20 });
  });

  it('the diagram-sized paper is a single tile of the whole content', () => {
    const t = tileRects({ x: 5, y: 5, width: 900, height: 700 }, { w: 0, h: 0 });
    expect(t).toHaveLength(1);
    expect(t[0]).toMatchObject({ w: 900, h: 700 });
  });
});

describe('layoutSheet: the title block, the legend and the diagram on one sheet', () => {
  type Box = { x: number; y: number; w: number; h: number };
  const inside = (b: Box, sheet: { w: number; h: number }, m: number) =>
    b.x >= m - 0.01 && b.y >= m - 0.01 && b.x + b.w <= sheet.w - m + 0.01 && b.y + b.h <= sheet.h - m + 0.01;
  const apart = (a: Box, b: Box) => a.x + a.w <= b.x + 0.01 || b.x + b.w <= a.x + 0.01 || a.y + a.h <= b.y + 0.01 || b.y + b.h <= a.y + 0.01;
  /** A legend of eight entries laid out in as many columns of 190 as fit. */
  const legend = (maxWidth: number) => {
    const cols = Math.max(1, Math.min(8, Math.floor((maxWidth - 16) / 190)));
    return { w: cols * 190 + 16, h: Math.ceil(8 / cols) * 18 + 28 };
  };
  const drawn = (l: NonNullable<ReturnType<typeof layoutSheet>>, content: { width: number; height: number }): Box =>
    ({ x: l.x, y: l.y, w: content.width * l.scale, h: content.height * l.scale });

  for (const [name, sheet] of [
    ['A4 landscape', sheetSize(a4, 'landscape')],
    ['A4 portrait', sheetSize(a4, 'portrait')],
    ['A3 landscape', sheetSize(paperById('a3'), 'landscape')],
    ['Letter portrait', sheetSize(paperById('letter'), 'portrait')],
  ] as const) {
    for (const content of [{ width: 6000, height: 1400 }, { width: 900, height: 5000 }, { width: 400, height: 300 }]) {
      it(`keeps everything inside the margins on ${name} for a ${content.width} by ${content.height} drawing`, () => {
        const l = layoutSheet(content, sheet, 36, { header: 86, legend })!;
        const d = drawn(l, content);
        expect(inside(d, sheet, 36)).toBe(true);
        expect(inside(l.header!, sheet, 36)).toBe(true);
        expect(inside(l.legend!, sheet, 36)).toBe(true);
        expect(apart(d, l.header!)).toBe(true);
        expect(apart(d, l.legend!)).toBe(true);
        expect(apart(l.header!, l.legend!)).toBe(true);
        expect(l.scale).toBeLessThanOrEqual(1);
      });
    }
  }

  it('keeps the title block and the legend at their own size while a large drawing is shrunk', () => {
    const sheet = sheetSize(a4, 'landscape');
    const l = layoutSheet({ width: 8000, height: 3000 }, sheet, 36, { footer: 40, legend })!;
    expect(l.blockScale).toBe(1);
    expect(l.footer).toEqual({ x: 36, y: 794 - 36 - 40, w: 1123 - 72, h: 40 });
    expect(l.scale).toBeLessThan(0.15);
    // The drawing is fitted to what the blocks leave, not to the whole sheet.
    const whole = fitOnSheet({ width: 8000, height: 3000 }, sheet, 36)!;
    expect(l.scale).toBeLessThanOrEqual(whole.scale);
    expect(l.y + 3000 * l.scale).toBeLessThanOrEqual(l.footer!.y);
  });

  it('runs the title block across the foot and the header across the top, the width of the margins', () => {
    const sheet = sheetSize(a4, 'portrait');
    const l = layoutSheet({ width: 500, height: 500 }, sheet, 36, { header: 104, footer: 40 })!;
    expect(l.header).toEqual({ x: 36, y: 36, w: 794 - 72, h: 104 });
    expect(l.footer).toEqual({ x: 36, y: 1123 - 36 - 40, w: 794 - 72, h: 40 });
    expect(l.legend).toBeNull();
  });

  it('puts the legend in the bottom-right corner of what the blocks leave', () => {
    const sheet = sheetSize(a4, 'landscape');
    const l = layoutSheet({ width: 3000, height: 1000 }, sheet, 36, { footer: 40, legend })!;
    expect(l.legend!.x + l.legend!.w).toBeCloseTo(1123 - 36, 4);
    expect(l.legend!.y + l.legend!.h).toBeLessThanOrEqual(l.footer!.y);
  });

  it('shrinks the blocks on a sheet too small to hold them at their size, and still keeps them inside', () => {
    const sheet = { w: 400, h: 300 };
    const l = layoutSheet({ width: 1000, height: 1000 }, sheet, 20, { header: 86, footer: 40, legend })!;
    expect(l.blockScale).toBeLessThan(1);
    for (const b of [l.header!, l.footer!, l.legend!, drawn(l, { width: 1000, height: 1000 })]) expect(inside(b, sheet, 20)).toBe(true);
  });

  it('has nothing to say when the page is the diagram', () => {
    expect(layoutSheet({ width: 500, height: 500 }, { w: 0, h: 0 }, 36, { header: 86 })).toBeNull();
  });
});
