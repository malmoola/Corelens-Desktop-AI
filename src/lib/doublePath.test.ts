import { readdirSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { withJumps } from './lineJumps';
import { doublePath } from './doublePath';
import { flattenPath, measurePath } from './pathMeasure';
import { readText } from './sourceText.fixture';

/** Both lines of a doubled path, as points along them. */
const lines = (d: string) => d.split(/(?=M)/).filter(Boolean).map((l) => {
  const n = flattenPath(l);
  return Array.from({ length: n.length / 2 }, (_, i) => ({ x: n[i * 2]!, y: n[i * 2 + 1]! }));
});
/** How far a point is from a path. */
const away = (p: { x: number; y: number }, d: string) => {
  const { pts } = measurePath(d);
  let best = Infinity;
  for (let i = 2; i < pts.length; i += 2) {
    const [ax, ay, bx, by] = [pts[i - 2]!, pts[i - 1]!, pts[i]!, pts[i + 1]!];
    const len2 = (bx - ax) ** 2 + (by - ay) ** 2 || 1;
    const t = Math.min(1, Math.max(0, ((p.x - ax) * (bx - ax) + (p.y - ay) * (by - ay)) / len2));
    best = Math.min(best, Math.hypot(ax + (bx - ax) * t - p.x, ay + (by - ay) * t - p.y));
  }
  return best;
};

describe('the two lines of a bundle', () => {
  it('run beside a straight link, one each side, the way it goes', () => {
    expect(doublePath('M 0,50L 400,50', 1.5)).toBe('M0,51.5L400,51.5M0,48.5L400,48.5');
  });

  it('keep their distance all along a curve', () => {
    const d = 'M100,100 C100,300 700,300 700,500';
    // The curve itself, cut far finer than a link is measured.
    const at = (t: number, p: number[]) => (1 - t) ** 3 * p[0]! + 3 * (1 - t) ** 2 * t * p[1]! + 3 * (1 - t) * t * t * p[2]! + t ** 3 * p[3]!;
    const curve = Array.from({ length: 1001 }, (_, i) => `${i ? 'L' : 'M'}${at(i / 1000, [100, 100, 700, 700])},${at(i / 1000, [100, 300, 300, 500])}`).join('');
    const [a, b] = lines(doublePath(d, 1.5));
    for (const p of [...a!, ...b!]) expect(Math.abs(away(p, curve) - 1.5), JSON.stringify(p)).toBeLessThan(0.06);
    expect(a!.length).toBeGreaterThan(50);
  });

  it('go round a squared route with its corners, rounded or not', () => {
    const d = 'M0,0L100,0Q110,0 110,10L110,200L300,200';
    const corner = Array.from({ length: 101 }, (_, i) => i / 100).map((t) => `L${100 + 20 * (1 - t) * t + 10 * t * t},${10 * t * t}`).join('');
    const drawn = `M0,0${corner}L110,200L300,200`;
    for (const line of lines(doublePath(d, 1.5))) {
      for (const p of line) {
        const off = away(p, drawn);
        // At a sharp corner the parallel line turns further out than its distance.
        expect(off, JSON.stringify(p)).toBeGreaterThan(1.4);
        expect(off, JSON.stringify(p)).toBeLessThan(1.5 * Math.SQRT2 + 0.01);
      }
    }
  });

  it('hop with their link over a crossing', () => {
    const hopped = withJumps('M0,50L400,50', [{ x: 200, y: 50 }], 5.2);
    expect(hopped).toContain('A');
    const [a, b] = lines(doublePath(hopped, 1.5));
    const top = (l: { y: number }[]) => Math.min(...l.map((p) => p.y));
    // One line over the arc's outside and one inside it, as far apart as elsewhere.
    expect([top(a!), top(b!)].sort((x, y) => x - y).map((y) => Math.round(y * 10) / 10)).toEqual([43.3, 46.3]);
  });

  it('are nothing for a path with no length', () => {
    expect(doublePath('', 1.5)).toBe('');
    expect(doublePath('M10,10L10,10', 1.5)).toBe('');
  });
});

describe('nothing on the canvas is drawn through a mask', () => {
  // WebKit keeps a mask as a picture made at the zoom it was first asked
  // for, and lays it as it was over what it masks at another zoom.
  it('in the links, the devices, their glyphs and the theme', () => {
    const src = fileURLToPath(new URL('..', import.meta.url));
    const files = ['components/edges', 'components/nodes', 'themes/blueprint-classic']
      .flatMap((dir) => readdirSync(join(src, dir)).map((f) => `${dir}/${f}`))
      .filter((f) => f.endsWith('.tsx'))
      .concat('components/icons.tsx', 'components/Page.tsx', 'lib/diagram.ts');
    expect(files.length).toBeGreaterThan(8);
    for (const f of files) expect(readText(join(src, f)), f).not.toMatch(/<mask|mask=/);
  });
});
