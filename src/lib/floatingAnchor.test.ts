import { describe, expect, it } from 'vitest';

import {
  anchorPoint,
  bearingAnchor,
  centreOf,
  nearestAnchorOnBox,
  nearestSide,
  CONNECTION_POINTS,
  snapToConnection,
} from './floatingAnchor';
import { RING_GAP, anchorOnOutline, outlineAnchor, ringSnap } from './linkLayout';

const box = { x: 100, y: 200, w: 80, h: 40 };

describe('anchorPoint', () => {
  it('places the top-left corner at the box origin', () => {
    expect(anchorPoint(box, { x: 0, y: 0 })).toEqual({ x: 100, y: 200 });
  });

  it('places the bottom-right corner at the box extent', () => {
    expect(anchorPoint(box, { x: 1, y: 1 })).toEqual({ x: 180, y: 240 });
  });

  it('places the middle of the right edge halfway down', () => {
    expect(anchorPoint(box, { x: 1, y: 0.5 })).toEqual({ x: 180, y: 220 });
  });
});

describe('bearingAnchor', () => {
  // A square, so a 45° bearing is unambiguous between the two outlines.
  const sq = { x: 0, y: 0, w: 100, h: 100 };

  it('meets a shape on the side the other device is actually on', () => {
    expect(bearingAnchor(sq, { x: 500, y: 50 }, false)).toEqual({ x: 1, y: 0.5 });
    expect(bearingAnchor(sq, { x: -500, y: 50 }, false)).toEqual({ x: 0, y: 0.5 });
    expect(bearingAnchor(sq, { x: 50, y: -500 }, false)).toEqual({ x: 0.5, y: 0 });
    expect(bearingAnchor(sq, { x: 50, y: 500 }, false)).toEqual({ x: 0.5, y: 1 });
  });

  it('answers a diagonal with a diagonal, which four fixed handles cannot', () => {
    // Down and to the left — the case reproduced from the Core switch, where
    // the old behaviour left sideways out of the fixed left handle.
    const a = bearingAnchor(sq, { x: -500, y: 500 }, false);
    expect(a.x).toBeLessThan(0.5);
    expect(a.y).toBeGreaterThan(0.5);
    // Measured from the box's own centre (50,50), so exactly 45° down-left is
    // (-450, 550) — and only that meets the corner.
    expect(bearingAnchor(sq, { x: -450, y: 550 }, false)).toEqual({ x: 0, y: 1 });
  });

  it('keeps a round glyph on its circle rather than out at the box corner', () => {
    const box = bearingAnchor(sq, { x: 500, y: 500 }, false);
    const round = bearingAnchor(sq, { x: 500, y: 500 }, true);
    // The rectangle sends a 45° link to the corner; the ellipse keeps it on
    // the drawn circle, which is nearer the centre in both axes.
    expect(box).toEqual({ x: 1, y: 1 });
    expect(round.x).toBeCloseTo(0.5 + Math.SQRT1_2 / 2, 6);
    expect(round.y).toBeCloseTo(0.5 + Math.SQRT1_2 / 2, 6);
    expect(round.x).toBeLessThan(box.x);
  });

  it('follows the bearing round the shape as the other end moves', () => {
    // The point is not chosen once and kept — it is a function of where the
    // far end is, which is the whole of "anywhere I move the link it moves".
    const seen = [
      bearingAnchor(sq, { x: 500, y: 50 }, true),
      bearingAnchor(sq, { x: 400, y: 300 }, true),
      bearingAnchor(sq, { x: 50, y: 500 }, true),
    ];
    const ys = seen.map((a) => a.y);
    expect(ys[0]!).toBeLessThan(ys[1]!);
    expect(ys[1]!).toBeLessThan(ys[2]!);
  });

  it('lands on the outline it was given, not somewhere inside it', () => {
    for (const toward of [
      { x: 900, y: 20 },
      { x: -40, y: 700 },
      { x: 12, y: -300 },
    ]) {
      const r = bearingAnchor(sq, toward, true);
      // On the unit ellipse: the normalised radius is 1 from the centre.
      expect(Math.hypot((r.x - 0.5) * 2, (r.y - 0.5) * 2)).toBeCloseTo(1, 6);
    }
  });

  it('does not divide by zero on concentric shapes or a zero-sized box', () => {
    expect(bearingAnchor(sq, centreOf(sq), true)).toEqual({ x: 1, y: 0.5 });
    expect(bearingAnchor({ x: 0, y: 0, w: 0, h: 0 }, { x: 9, y: 9 }, true)).toEqual({ x: 1, y: 0.5 });
  });

  it('handles a non-square box without distorting the bearing', () => {
    // Wide box, target straight down: still the bottom middle.
    const wide = { x: 0, y: 0, w: 200, h: 40 };
    expect(bearingAnchor(wide, { x: 100, y: 900 }, false)).toEqual({ x: 0.5, y: 1 });
  });
});

describe('nearestSide', () => {
  it('picks top for a point pinned to y=0', () => {
    expect(nearestSide({ x: 0.5, y: 0 })).toBe('t');
  });
  it('picks bottom for a point pinned to y=1', () => {
    expect(nearestSide({ x: 0.5, y: 1 })).toBe('b');
  });
  it('picks left for a point pinned to x=0', () => {
    expect(nearestSide({ x: 0, y: 0.5 })).toBe('l');
  });
  it('picks right for a point pinned to x=1', () => {
    expect(nearestSide({ x: 1, y: 0.5 })).toBe('r');
  });
});

describe('nearestAnchorOnBox', () => {
  it('projects a point above the box onto its top edge', () => {
    expect(nearestAnchorOnBox(box, { x: 140, y: 150 })).toEqual({ x: 0.5, y: 0 });
  });

  it('projects a point to the right of the box onto its right edge', () => {
    expect(nearestAnchorOnBox(box, { x: 300, y: 220 })).toEqual({ x: 1, y: 0.5 });
  });

  it('projects a point inside the box onto its nearest edge, not the middle', () => {
    // Closer to the left edge (40px away) than the top (30px) or bottom (10px) —
    // wait, pick a point unambiguously closest to one edge.
    const p = { x: 105, y: 220 }; // 5px from left, 20px from top/bottom
    expect(nearestAnchorOnBox(box, p)).toEqual({ x: 0, y: 0.5 });
  });

  it('clamps a point beyond a corner to that corner', () => {
    expect(nearestAnchorOnBox(box, { x: 300, y: 500 })).toEqual({ x: 1, y: 1 });
  });

  it('round-trips through anchorPoint back to a point on the box', () => {
    const a = nearestAnchorOnBox(box, { x: 140, y: 150 });
    const p = anchorPoint(box, a);
    expect(p.y).toBe(box.y);
  });
});

describe('connection points', () => {
  const box = { x: 100, y: 100, w: 80, h: 40 };

  it('offers three along each side and the centre', () => {
    expect(CONNECTION_POINTS).toHaveLength(13);
    expect(CONNECTION_POINTS).toContainEqual({ x: 0.5, y: 0.5 });
    for (const a of CONNECTION_POINTS.filter((p) => !(p.x === 0.5 && p.y === 0.5))) {
      expect(a.x === 0 || a.x === 1 || a.y === 0 || a.y === 1, JSON.stringify(a)).toBe(true);
    }
  });

  it('snaps to the nearest point within the tolerance', () => {
    expect(snapToConnection(box, { x: 141, y: 103 }, 6)).toEqual({ x: 0.5, y: 0 });
    expect(snapToConnection(box, { x: 139, y: 121 }, 6)).toEqual({ x: 0.5, y: 0.5 });
    expect(snapToConnection(box, { x: 181, y: 111 }, 6)).toEqual({ x: 1, y: 0.25 });
  });

  it('does not snap from beyond the tolerance', () => {
    expect(snapToConnection(box, { x: 128, y: 100 }, 6)).toBeNull();
  });
});

describe('what dragging a link end saves', () => {
  /** On the box's own edge: what an older copy of the app reads, as a point
   *  of the box, and this one as a bearing. */
  const onEdge = (a: { x: number; y: number }) =>
    a.x >= 0 && a.x <= 1 && a.y >= 0 && a.y <= 1 && [a.x, a.y].some((v) => v === 0 || v === 1);
  const ring = { x: 0, y: 0, w: 76, h: 76, round: true };
  const card = { x: 0, y: 0, w: 168, h: 92, round: false };
  const pointer: { x: number; y: number }[] = [];
  for (let deg = 0; deg < 360; deg += 7) {
    const r = (deg * Math.PI) / 180;
    for (const reach of [20, 44, 120]) pointer.push({ x: 38 + Math.cos(r) * reach, y: 38 + Math.sin(r) * reach });
  }

  it('is a point of the box\'s edge, slid round a ring or let go anywhere', () => {
    for (const p of pointer) {
      const a = outlineAnchor(ring, ringSnap(ring, p));
      expect(onEdge(a), JSON.stringify([p, a])).toBe(true);
      expect(onEdge(outlineAnchor(ring, p)), JSON.stringify(p)).toBe(true);
      expect(onEdge(outlineAnchor(card, p)), JSON.stringify(p)).toBe(true);
      expect(onEdge(nearestAnchorOnBox(card, p)), JSON.stringify(p)).toBe(true);
    }
    // Ring points lie outside the box; the anchor does not.
    expect(onEdge(outlineAnchor(ring, { x: 76 + RING_GAP, y: 38 }))).toBe(true);
  });

  it('is a point of the box\'s edge at every connection point but the centre', () => {
    for (const a of CONNECTION_POINTS) {
      if (a.x === 0.5 && a.y === 0.5) continue;
      expect(onEdge(a), JSON.stringify(a)).toBe(true);
    }
  });
});

describe('connection points on a drawn outline', () => {
  const circle = { x: 0, y: 0, w: 168, h: 92, round: false, outline: 'ellipse' as const };
  const placeOf = (a: { x: number; y: number }) => anchorOnOutline(circle, circle, a);

  it('are where the outline is drawn, and are found there', () => {
    // A quarter along the top of the box is inside a circle's corner; the
    // point is drawn on the ellipse on that bearing.
    const at = placeOf({ x: 0.25, y: 0 });
    expect(Math.hypot((at.x - 84) / 84, (at.y - 46) / 46)).toBeCloseTo(1, 6);
    expect(snapToConnection(circle, at, 2, placeOf)).toEqual({ x: 0.25, y: 0 });
    // The box's corner of it is not a connection point of a circle.
    expect(snapToConnection(circle, { x: 42, y: 0 }, 2, placeOf)).toBeNull();
    // The centre stays the centre.
    expect(placeOf({ x: 0.5, y: 0.5 })).toEqual({ x: 84, y: 46 });
  });

  it('are the box\'s own when no outline is given', () => {
    expect(snapToConnection(circle, { x: 42, y: 0 }, 2)).toEqual({ x: 0.25, y: 0 });
  });
});
