import { describe, expect, it } from 'vitest';

import { canvasShapeOf } from './linkLayout';
import { bandDeviceAt, bandGesture, bodyAt, endTargetAt, linkEndAt, onBand, onResizer, outlinePointAt, type HitNode } from './ringHit';

const glyph = (id: string, x: number, y: number, extra: Record<string, unknown> = {}): HitNode => ({
  id, type: 'device', position: { x, y }, width: 76, height: 76,
  data: { label: id, deviceType: 'router', tags: [], addresses: [], ...extra },
});
const box = (id: string, deviceType: string, x: number, y: number, w = 200, h = 100): HitNode => ({
  id, type: 'device', position: { x, y }, width: w, height: h,
  data: { label: id, deviceType, tags: [], addresses: [] },
});
const shapeOf = canvasShapeOf('glyph') as (n: HitNode) => ReturnType<ReturnType<typeof canvasShapeOf>>;
// A glyph at (0, 0), 76 across: centre (38, 38), ring radius 44.
const C = { x: 38, y: 38 };
const R = 44;
const onRing = (deg: number, r = R) => ({ x: C.x + Math.cos((deg * Math.PI) / 180) * r, y: C.y + Math.sin((deg * Math.PI) / 180) * r });
const bearing = (p: { x: number; y: number }) => (Math.atan2(p.y - C.y, p.x - C.x) * 180) / Math.PI;

describe('what a point near a device lands on', () => {
  it('a port wins near a port', () => {
    const sw = glyph('sw', 0, 0, { portCount: 8 });
    const hit = endTargetAt([sw], { x: 20, y: 78 }, { zoom: 1, shapeOf });
    expect(hit?.port).toBeTruthy();
  });

  it('an imported icon offers its ports along the square it fills', () => {
    const art = 'data:image/svg+xml;base64,AAAA';
    // A router's glyph is a circle inside the square; an imported icon fills it.
    const plain = glyph('r', 0, 0, { portCount: 4 });
    const icon = glyph('r', 0, 0, { portCount: 4, imageDataUrl: art });
    // Just below the square's bottom edge, under port 3 of 4.
    const p = { x: 76 * (2.5 / 4), y: 79 };
    const hit = endTargetAt([icon], p, { zoom: 1, shapeOf });
    expect(hit?.port).toEqual({ k: 3, name: 'port 3' });
    // What is saved: a hair inside the square, under the port, so a drop on
    // a port is told from an end let go elsewhere, saved on the box's edge.
    expect(hit?.anchor.y).toBeLessThan(1);
    expect(hit?.anchor.y).toBeGreaterThan(0.99);
    expect(hit?.anchor.x).toBeCloseTo(2.5 / 4, 9);
    // The same press on the built-in glyph is measured against its circle.
    expect(endTargetAt([plain], p, { zoom: 1, shapeOf })?.anchor.y).toBeLessThan(1);
    // A new link from the icon's band starts on that port as well.
    expect(outlinePointAt(icon, shapeOf(icon), p, 1).port?.k).toBe(3);
  });

  it('a point of the ring is the bearing through it, eased onto the eighths within five degrees', () => {
    const r = glyph('r', 0, 0);
    const near45 = endTargetAt([r], onRing(48), { zoom: 1, shapeOf });
    expect(bearing(near45!.at)).toBeCloseTo(45, 5);
    const at30 = endTargetAt([r], onRing(30), { zoom: 1, shapeOf });
    expect(bearing(at30!.at)).toBeCloseTo(30, 5);
    expect(Math.hypot(at30!.at.x - C.x, at30!.at.y - C.y)).toBeCloseTo(R, 5);
    // What is saved is a point of the box's edge on that bearing.
    const a = at30!.anchor;
    expect(Math.min(a.x, 1 - a.x, a.y, 1 - a.y)).toBeCloseTo(0, 9);
  });

  it('a drawn box answers at its connection points', () => {
    const b = box('b', 'rectangle', 0, 0);
    const hit = endTargetAt([b], { x: 101, y: 2 }, { zoom: 1, shapeOf });
    expect(hit?.anchor).toEqual({ x: 0.5, y: 0 });
  });

  it('a section is joined at its edge, never in its body', () => {
    const z = box('z', 'zone', 0, 0, 400, 300);
    expect(endTargetAt([z], { x: 200, y: 150 }, { zoom: 1, shapeOf })).toBeNull();
    expect(endTargetAt([z], { x: 200, y: 150 }, { zoom: 1, shapeOf, outlineBand: 8 })).toBeNull();
    expect(endTargetAt([z], { x: 200, y: 1 }, { zoom: 1, shapeOf })?.nodeId).toBe('z');
    expect(bodyAt([z], { x: 200, y: 150 }, shapeOf)).toBeUndefined();
  });

  it('nothing is found beyond the tolerance, which is on screen', () => {
    const r = glyph('r', 0, 0);
    expect(endTargetAt([r], onRing(30, R + 12), { zoom: 1, shapeOf })).toBeNull();
    // At half zoom ten screen pixels are twenty units.
    expect(endTargetAt([r], onRing(30, R + 12), { zoom: 0.5, shapeOf })).not.toBeNull();
  });

  it('for a new link a drop on the middle is no target, and leaves that end to the layout', () => {
    const r = glyph('r', 0, 0);
    expect(endTargetAt([r], C, { zoom: 1, shapeOf, outlineBand: 8 })).toBeNull();
    expect(bodyAt([r], C, shapeOf)?.id).toBe('r');
    const card = box('c', 'rectangle', 200, 0);
    expect(endTargetAt([card], { x: 300, y: 50 }, { zoom: 1, shapeOf, outlineBand: 8 })).toBeNull();
    // Anywhere along a box's outline, not only its connection points.
    const along = endTargetAt([card], { x: 230, y: 3 }, { zoom: 1, shapeOf, outlineBand: 8 });
    expect(along?.nodeId).toBe('c');
    expect(along?.at.y).toBeCloseTo(0, 6);
  });

  it('a press on the band starts on the outline, on the bearing through it', () => {
    const r = glyph('r', 0, 0);
    const p = outlinePointAt(r, shapeOf(r), onRing(200, R - 3), 1);
    expect(bearing(p.at)).toBeCloseTo(-160, 4);
    expect(Math.hypot(p.at.x - C.x, p.at.y - C.y)).toBeCloseTo(R, 5);
  });
});

describe('the ring band', () => {
  it('belongs to the topmost device under the pointer, and lies along its outline', () => {
    const a = glyph('a', 0, 0);
    const b = glyph('b', 40, 0);
    expect(bandDeviceAt([a, b], { x: 60, y: 38 }, 1, shapeOf)?.id).toBe('b');
    expect(bandDeviceAt([a, b], onRing(180), 1, shapeOf)?.id).toBe('a');
    expect(bandDeviceAt([a], onRing(180, R + 10), 1, shapeOf)).toBeUndefined();
    expect(onBand(shapeOf(a), onRing(90, R - 6), 1)).toBe(true);
    expect(onBand(shapeOf(a), C, 1)).toBe(false);
  });

  it('is not drawn on text or on a section', () => {
    expect(bandDeviceAt([box('t', 'text', 0, 0)], { x: 1, y: 1 }, 1, shapeOf)).toBeUndefined();
    expect(bandDeviceAt([box('z', 'zone', 0, 0)], { x: 1, y: 1 }, 1, shapeOf)).toBeUndefined();
  });
});

describe('a press on the band', () => {
  it('takes hold of the end within eight screen pixels, the nearest first', () => {
    const ends = [
      { edgeId: 'a', which: 'source' as const, x: 0, y: 0 },
      { edgeId: 'b', which: 'target' as const, x: 6, y: 0 },
    ];
    expect(linkEndAt(ends, { x: 5, y: 0 }, 1)?.edgeId).toBe('b');
    expect(linkEndAt(ends, { x: -9, y: 0 }, 1)).toBeNull();
    expect(linkEndAt(ends, { x: -9, y: 0 }, 0.5)?.edgeId).toBe('a');
  });

  it('resizes at a selected device\'s corner, then grabs an end, then draws a link; Alt draws a link over an end', () => {
    expect(bandGesture({ resizer: true, end: true, alt: true })).toBe('resize');
    expect(bandGesture({ resizer: false, end: true, alt: false })).toBe('end');
    expect(bandGesture({ resizer: false, end: false, alt: false })).toBe('link');
    expect(bandGesture({ resizer: false, end: true, alt: true })).toBe('link');
    const b = { x: 0, y: 0, w: 76, h: 76 };
    expect(onResizer(b, { x: 76, y: 76 }, 1)).toBe(true);
    expect(onResizer(b, { x: 80, y: 38 }, 1)).toBe(false);
  });
});
