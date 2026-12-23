import { describe, expect, it } from 'vitest';

import { type LinkEnd, type Shape, canvasShapeOf, endAt, layoutLinks, projectToOutline, sideAt } from './linkLayout';
import { linkPath, linkReach } from './linkPath';

/** The angle, in degrees, a drawn curve leaves its start at: from its start to
 *  its first control point. */
const leaves = (path: string) => {
  const n = (path.match(/-?\d*\.?\d+/g) ?? []).map(Number);
  return (Math.atan2(n[3]! - n[1]!, n[2]! - n[0]!) * 180) / Math.PI;
};
const arrives = (path: string) => {
  const n = (path.match(/-?\d*\.?\d+/g) ?? []).map(Number);
  return (Math.atan2(n[5]! - n[7]!, n[4]! - n[6]!) * 180) / Math.PI;
};

describe('a curve leaves along the outline\'s normal', () => {
  it('leaves a ring at 45° from an end at 45°', () => {
    const ring: Shape = { x: 0, y: 0, w: 76, h: 76, round: true };
    const p = projectToOutline(ring, { x: 300, y: 300 });
    const s = endAt(ring, p, sideAt(ring, p));
    const t: LinkEnd = { x: 400, y: 150, side: 'l' };
    const { path } = linkPath('bezier', { s, t, points: null });
    expect(Math.abs(leaves(path) - 45)).toBeLessThanOrEqual(1);
    // The other end, square to its side, arrives along it.
    expect(Math.abs(Math.abs(arrives(path)) - 180)).toBeLessThanOrEqual(1);
  });

  it('leaves a glyph placed by hand on its diagonal at 45°, whatever the curvature', () => {
    const glyph = (id: string, x: number, y: number) => ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType: 'access-switch' } });
    for (const curvature of [0.25, 0.5, 1.5]) {
      const lay = layoutLinks(
        [glyph('a', 0, 0), glyph('b', 300, 500)],
        [{ id: 'e', source: 'a', target: 'b', data: { pathType: 'bezier', sourceAnchor: { x: 1, y: 1 }, pinnedSides: true, curvature } }],
        { shapeOf: canvasShapeOf('glyph') },
      ).get('e')!;
      expect(Math.abs(leaves(linkPath('bezier', lay, [], curvature).path) - 45)).toBeLessThanOrEqual(1);
    }
  });

  it('leaves a side\'s middle square to it, exactly as before', () => {
    const s: LinkEnd = { x: 0, y: 0, side: 'b' };
    const t: LinkEnd = { x: 200, y: 300, side: 't' };
    expect(linkPath('bezier', { s, t, points: null }).path).toBe('M0,0 C0,150 200,150 200,300');
  });

  it('leaves along the slope of a diamond, not straight down', () => {
    const diamond: Shape = { x: 0, y: 0, w: 100, h: 100, round: false, outline: 'diamond' };
    const p = projectToOutline(diamond, { x: 50 + 300, y: 50 + 100 });
    const s = endAt(diamond, p, sideAt(diamond, p));
    const { path } = linkPath('bezier', { s, t: { x: 500, y: 300, side: 'l' }, points: null });
    // The turned box's lower-right edge faces down and to the right.
    expect(Math.abs(leaves(path) - 45)).toBeLessThanOrEqual(1);
  });
});

describe('the points a drawn link stays among', () => {
  const s: LinkEnd = { x: 38, y: 0, side: 't' };
  const t: LinkEnd = { x: 638, y: 0, side: 't' };
  const lay = { s, t, points: null };
  const box = (pts: { x: number; y: number }[]) => ({
    x1: Math.min(...pts.map((p) => p.x)), y1: Math.min(...pts.map((p) => p.y)), x2: Math.max(...pts.map((p) => p.x)), y2: Math.max(...pts.map((p) => p.y)),
  });

  it('are the corners of a link drawn in straight runs, bent by hand or not', () => {
    for (const kind of ['smoothstep', 'step', 'auto', 'straight'] as const) {
      for (const waypoints of [[], [{ x: 300, y: -250 }]]) {
        expect(linkReach(kind, lay, waypoints), `${kind} ${waypoints.length}`).toEqual(linkPath(kind, lay, waypoints).corners);
      }
    }
    expect(linkReach('bezier', lay, [{ x: 300, y: -250 }])).toEqual([s, { x: 300, y: -250 }, t]);
  });

  it('follow a curve along its bow', () => {
    // Both ends leave upward, one well below the other: the curve rises above the upper end.
    const low = { s, t: { x: 638, y: 300, side: 't' } as LinkEnd, points: null };
    for (const curvature of [0.25, 0.5, 1.5]) {
      const { path, labelX, labelY } = linkPath('bezier', low, [], curvature);
      const reach = linkReach('bezier', low, [], curvature);
      expect(reach[0]).toEqual({ x: 38, y: 0 });
      expect(reach[reach.length - 1]).toEqual({ x: 638, y: 300 });
      // The curve's middle, where its label hangs, is among them.
      expect(reach.some((p) => Math.abs(p.x - labelX) < 0.02 && Math.abs(p.y - labelY) < 0.02)).toBe(true);
      // The box round them is the box round the drawn curve, walked finely.
      const n = (path.match(/-?\d*\.?\d+/g) ?? []).map(Number);
      const along = Array.from({ length: 401 }, (_, i) => {
        const u = i / 400;
        const at = (a: number, b: number, c: number, d: number) => (1 - u) ** 3 * a + 3 * (1 - u) ** 2 * u * b + 3 * (1 - u) * u * u * c + u ** 3 * d;
        return { x: at(n[0]!, n[2]!, n[4]!, n[6]!), y: at(n[1]!, n[3]!, n[5]!, n[7]!) };
      });
      const [mine, drawn] = [box(reach), box(along)];
      expect(drawn.y1).toBeLessThan(-10);
      for (const k of ['x1', 'y1', 'x2', 'y2'] as const) expect(Math.abs(mine[k] - drawn[k]), `${k} at ${curvature}`).toBeLessThan(4);
    }
  });
});
