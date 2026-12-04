import { describe, expect, it } from 'vitest';

import { type LinkEnd, type Shape, canvasShapeOf, endAt, layoutLinks, projectToOutline, sideAt } from './linkLayout';
import { linkPath } from './linkPath';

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
