import { describe, expect, it } from 'vitest';

import type { TopoNode } from '../state/store';
import { addPoint, insideBox, insidePolygon, lassoed, linkLinesOf, linksAcrossBox, linksThrough } from './lasso';
import { readText } from './sourceText.fixture';
import { fileURLToPath } from 'url';

const square = [{ x: 0, y: 0 }, { x: 100, y: 0 }, { x: 100, y: 100 }, { x: 0, y: 100 }];
const node = (id: string, x: number, y: number) =>
  ({ id, position: { x, y }, width: 20, height: 20 }) as TopoNode;

describe('lasso selection', () => {
  it('knows inside from outside', () => {
    expect(insidePolygon({ x: 50, y: 50 }, square)).toBe(true);
    expect(insidePolygon({ x: 150, y: 50 }, square)).toBe(false);
  });

  it('follows a concave outline', () => {
    // An L shape: the notch at the top right is outside.
    const l = [{ x: 0, y: 0 }, { x: 50, y: 0 }, { x: 50, y: 50 }, { x: 100, y: 50 }, { x: 100, y: 100 }, { x: 0, y: 100 }];
    expect(insidePolygon({ x: 75, y: 25 }, l)).toBe(false);
    expect(insidePolygon({ x: 75, y: 75 }, l)).toBe(true);
  });

  it('selects by an object’s middle', () => {
    const nodes = [node('in', 30, 30), node('mostly-out', 95, 30), node('out', 300, 300)];
    // mostly-out's middle is at 105: outside, though its edge is inside.
    expect(lassoed(nodes, square)).toEqual(['in']);
  });

  it('encloses nothing with fewer than three points', () => {
    expect(lassoed([node('a', 0, 0)], [{ x: 0, y: 0 }, { x: 100, y: 100 }])).toEqual([]);
  });

  it('thins a slow drag', () => {
    let o = addPoint([], { x: 0, y: 0 });
    o = addPoint(o, { x: 1, y: 1 });
    o = addPoint(o, { x: 10, y: 0 });
    expect(o).toEqual([{ x: 0, y: 0 }, { x: 10, y: 0 }]);
  });
});

describe('the links a box or a lasso goes across', () => {
  // A link is the points along its line, in the page's coordinates.
  const across = { id: 'across', points: [{ x: 0, y: 50 }, { x: 50, y: 50 }, { x: 100, y: 50 }] };
  const away = { id: 'away', points: [{ x: 0, y: 500 }, { x: 100, y: 500 }] };
  const through = { id: 'through', points: [{ x: 40, y: 0 }, { x: 45, y: 55 }, { x: 50, y: 200 }] };

  it('a box catches every link whose line passes through it, device or no device', () => {
    expect(linksThrough([across, away, through], insideBox({ x: 30, y: 40, width: 40, height: 30 }))).toEqual(['across', 'through']);
  });

  it('and none of those that only pass by', () => {
    expect(linksThrough([across, away, through], insideBox({ x: 200, y: 200, width: 50, height: 50 }))).toEqual([]);
    expect(linksThrough([], insideBox({ x: 0, y: 0, width: 10, height: 10 }))).toEqual([]);
  });

  it('a lasso catches them the same way', () => {
    const outline = [{ x: 30, y: 40 }, { x: 70, y: 40 }, { x: 70, y: 70 }, { x: 30, y: 70 }];
    expect(linksThrough([across, away, through], (p) => insidePolygon(p, outline))).toEqual(['across', 'through']);
  });
});

describe('the lines a selection box is tested against', () => {
  // A curve from one device down to another far off, a straight run, and a
  // right-angled route with rounded corners: the paths links are drawn with.
  const paths: [string, string][] = [
    ['curve', 'M 0 0 C 0 400 1200 200 1200 600'],
    ['straight', 'M 0 1000 L 3000 1000'],
    ['elbow', 'M 100 100 L 100 290 Q 100 300 110 300 L 500 300'],
  ];

  it('come from the paths themselves, with no page to ask', () => {
    // No document here at all: nothing can have been measured by an engine.
    expect(typeof document).toBe('undefined');
    const lines = linkLinesOf(paths);
    expect(lines.map((l) => l.id)).toEqual(['curve', 'straight', 'elbow']);
    const curve = lines[0]!;
    expect(curve.points[0]).toEqual({ x: 0, y: 0 });
    expect(curve.points[curve.points.length - 1]).toEqual({ x: 1200, y: 600 });
    expect(curve.bounds).toEqual({ minX: 0, minY: 0, maxX: 1200, maxY: 600 });
    // Each point of the curve is on it: x and y both rise along this one.
    for (let i = 1; i < curve.points.length; i++) expect(curve.points[i]!.y).toBeGreaterThan(curve.points[i - 1]!.y);
  });

  it('a path of no length is no line', () => {
    expect(linkLinesOf([['empty', ''], ['dot', 'M 5 5']])).toEqual([]);
  });

  it('a box catches a line it crosses however small it is and wherever it lies between two points', () => {
    const lines = linkLinesOf(paths);
    // Two units wide, far from either end of a three-thousand-unit run.
    expect(linksAcrossBox(lines, { x: 1501, y: 999, width: 2, height: 2 })).toEqual(['straight']);
    // The same box a few units off the line catches nothing.
    expect(linksAcrossBox(lines, { x: 1501, y: 1004, width: 2, height: 2 })).toEqual([]);
    // Across the rounded corner of the elbow.
    expect(linksAcrossBox(lines, { x: 98, y: 296, width: 6, height: 2 })).toEqual(['elbow']);
    // Inside the bend of the corner, touching neither run.
    expect(linksAcrossBox(lines, { x: 108, y: 280, width: 10, height: 10 })).toEqual([]);
  });

  it('a box round everything catches everything, one that only has a height or a width still catches', () => {
    const lines = linkLinesOf(paths);
    expect(linksAcrossBox(lines, { x: -10, y: -10, width: 4000, height: 2000 })).toEqual(['curve', 'straight', 'elbow']);
    expect(linksAcrossBox(lines, { x: 2000, y: 900, width: 0, height: 200 })).toEqual(['straight']);
  });

  it('agrees with walking the line point by point', () => {
    const lines = linkLinesOf(paths);
    for (const box of [
      { x: 500, y: 250, width: 200, height: 120 },
      { x: 50, y: 50, width: 100, height: 100 },
      { x: 2000, y: 0, width: 500, height: 500 },
      { x: 300, y: 280, width: 40, height: 40 },
    ]) {
      expect(linksAcrossBox(lines, box)).toEqual(linksThrough(lines, insideBox(box), 0.5));
    }
  });

  it('is fast on a large page: a box over a few thousand links is found in a few passes of arithmetic', () => {
    const many: [string, string][] = [];
    for (let i = 0; i < 6000; i++) {
      const x = (i % 100) * 210;
      const y = Math.floor(i / 100) * 200;
      many.push([`l${i}`, `M ${x} ${y} C ${x} ${y + 300} ${x + 900} ${y + 100} ${x + 900} ${y + 400}`]);
    }
    const lines = linkLinesOf(many);
    let runs = 0;
    for (const line of lines) runs += line.points.length - 1;
    // What a move of the pointer costs is bounded by the runs of the lines,
    // not by their length: a few hundred thousand comparisons at most.
    expect(runs).toBeLessThan(6000 * 40);
    expect(linksAcrossBox(lines, { x: 1000, y: 1000, width: 600, height: 400 }).length).toBeGreaterThan(10);
  });
});

describe('the canvas asks the engine for no point along a link', () => {
  it('neither for a selection box nor for a lasso', () => {
    const canvas = readText(fileURLToPath(new URL('../components/Canvas.tsx', import.meta.url)));
    expect(canvas).not.toMatch(/getPointAtLength|getTotalLength/);
    expect(canvas).toMatch(/linkLinesOf\(allPaths\(\)\)/);
  });
});
