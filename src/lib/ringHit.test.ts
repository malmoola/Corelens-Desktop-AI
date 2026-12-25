import { describe, expect, it } from 'vitest';

import { canvasShapeOf } from './linkLayout';
import { bandDeviceAt, bandGesture, bandReach, bodyAt, drawnLinkEnds, endTargetAt, facingSides, inMiddle, linkEndAt, onResizer, outlinePointAt, sideMiddle, type HitNode } from './ringHit';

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
    // A press on the band, where a new link is drawn from, takes no port:
    // none is shown there, so the press chose none.
    expect(outlinePointAt(icon, shapeOf(icon), p).port).toBeUndefined();
    // Nor does a new link let go there.
    expect(endTargetAt([icon], p, { zoom: 1, shapeOf, drawing: true })?.port).toBeUndefined();
  });

  it('the middle of a device is not one of its ports, however near its ticks are', () => {
    // An access switch is drawn flat: its ports lie along its top and
    // bottom, some fifteen units from its middle, which at half zoom is
    // within reach of them.
    const sw = glyph('sw', 0, 0, { deviceType: 'access-switch', portCount: 48 });
    for (const zoom of [0.5, 0.65, 1, 2]) {
      expect(endTargetAt([sw], C, { zoom, shapeOf })).toBeNull();
      expect(endTargetAt([sw], { x: C.x + 3 / zoom, y: C.y + 2 / zoom }, { zoom, shapeOf })).toBeNull();
    }
    // At the tick itself, the port.
    const top = endTargetAt([sw], { x: 30, y: 38 - 15.2 }, { zoom: 1, shapeOf });
    expect(top?.port).toBeTruthy();
    expect(bodyAt([sw], C, shapeOf)?.id).toBe('sw');
  });

  it('an end moved on to another device answers along its ring, and in its middle is left to the layout', () => {
    const r = glyph('r', 0, 0);
    // Deeper inside than the band: no bearing is read from it.
    expect(endTargetAt([r], onRing(250, R - 14), { zoom: 1, shapeOf })).toBeNull();
    expect(endTargetAt([r], C, { zoom: 1, shapeOf })).toBeNull();
    // On the band, the ring at that bearing.
    expect(bearing(endTargetAt([r], onRing(250, R - 5), { zoom: 1, shapeOf })!.at)).toBeCloseTo(-110, 4);
    // Its own device answers from well inside its ring, so the end slides round.
    expect(endTargetAt([r], onRing(250, R - 20), { zoom: 1, shapeOf, own: 'r' })?.nodeId).toBe('r');
  });

  it('the middle of its own device is no target either: a bearing read there is chance', () => {
    const r = glyph('r', 0, 0);
    // At the very middle every bearing is the same one, the right-hand side.
    expect(endTargetAt([r], C, { zoom: 1, shapeOf, own: 'r' })).toBeNull();
    expect(endTargetAt([r], { x: C.x + 4, y: C.y - 3 }, { zoom: 1, shapeOf, own: 'r' })).toBeNull();
    expect(endTargetAt([r], onRing(120, R / 2 - 2), { zoom: 1, shapeOf, own: 'r' })).toBeNull();
    // Past half way out to the ring it is the ring again, at that bearing.
    expect(bearing(endTargetAt([r], onRing(120, R / 2 + 2), { zoom: 1, shapeOf, own: 'r' })!.at)).toBeCloseTo(120, 4);
    // The middle of a shape: its inner half, whatever its outline.
    expect(inMiddle(shapeOf(r), C)).toBe(true);
    expect(inMiddle(shapeOf(r), onRing(40, R - 6))).toBe(false);
    const card = shapeOf(box('b', 'rectangle', 0, 0));
    expect(inMiddle(card, { x: 100, y: 50 })).toBe(true);
    expect(inMiddle(card, { x: 140, y: 60 })).toBe(true);
    expect(inMiddle(card, { x: 190, y: 50 })).toBe(false);
    expect(inMiddle(card, { x: 100, y: 8 })).toBe(false);
  });

  it('a point inside one device is not taken by the ring of the device beside it', () => {
    const a = glyph('a', 0, 0);
    // Drawn over a, and close: this point, well inside a, is six units
    // outside b's ring, which answers from ten.
    const b = glyph('b', 80, 0);
    const p = { x: 68, y: 38 };
    expect(endTargetAt([b], p, { zoom: 1, shapeOf, drawing: true })?.nodeId).toBe('b');
    expect(endTargetAt([a, b], p, { zoom: 1, shapeOf, drawing: true })).toBeNull();
    expect(endTargetAt([a, b], p, { zoom: 1, shapeOf })).toBeNull();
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
    expect(endTargetAt([z], { x: 200, y: 150 }, { zoom: 1, shapeOf, drawing: true })).toBeNull();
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
    expect(endTargetAt([r], C, { zoom: 1, shapeOf, drawing: true })).toBeNull();
    expect(bodyAt([r], C, shapeOf)?.id).toBe('r');
    const card = box('c', 'rectangle', 200, 0);
    expect(endTargetAt([card], { x: 300, y: 50 }, { zoom: 1, shapeOf, drawing: true })).toBeNull();
    // Anywhere along a box's outline, not only its connection points.
    const along = endTargetAt([card], { x: 230, y: 3 }, { zoom: 1, shapeOf, drawing: true });
    expect(along?.nodeId).toBe('c');
    expect(along?.at.y).toBeCloseTo(0, 6);
  });

  it('a glyph is its box and all its ring goes round', () => {
    const r = glyph('r', 0, 0);
    // Between the box's side (38 from the middle) and the ring (44).
    expect(bodyAt([r], { x: C.x + 41, y: C.y }, shapeOf)?.id).toBe('r');
    // A corner of the box, outside the ring.
    expect(bodyAt([r], { x: 1, y: 1 }, shapeOf)?.id).toBe('r');
    expect(bodyAt([r], { x: C.x + 46, y: C.y }, shapeOf)).toBeUndefined();
  });

  it('a press on the band starts on the outline, on the bearing through it', () => {
    const r = glyph('r', 0, 0);
    const p = outlinePointAt(r, shapeOf(r), onRing(200, R - 3));
    expect(bearing(p.at)).toBeCloseTo(-160, 4);
    expect(Math.hypot(p.at.x - C.x, p.at.y - C.y)).toBeCloseTo(R, 5);
  });
});

describe('the two ends of a link drawn by hand', () => {
  const a = glyph('a', 0, 0);
  const below = glyph('below', 0, 220);
  const beside = glyph('beside', 220, 0);
  const sa = shapeOf(a);
  const press = (deg: number) => outlinePointAt(a, sa, onRing(deg, R - 2));
  const dropOn = (n: HitNode, deg: number) => {
    const c = { x: n.position.x + 38, y: n.position.y + 38 };
    const p = { x: c.x + Math.cos((deg * Math.PI) / 180) * (R - 2), y: c.y + Math.sin((deg * Math.PI) / 180) * (R - 2) };
    return endTargetAt([n], p, { zoom: 1, shapeOf, drawing: true });
  };

  it('a link left to the layout leaves by the side facing the other device and arrives opposite it', () => {
    expect(facingSides(sa, shapeOf(below))).toEqual({ source: 'b', target: 't' });
    expect(facingSides(sa, shapeOf(beside))).toEqual({ source: 'r', target: 'l' });
    const m = sideMiddle(sa, 'b');
    expect(m.x).toBeCloseTo(C.x, 6);
    expect(m.y).toBeCloseTo(C.y + R, 6);
    expect(m.side).toBe('b');
  });

  it('pressed on the side that does not face the other device, the end is left to the layout', () => {
    // From the top, the right and the left of the ring to a device below.
    for (const deg of [-90, 0, 180]) {
      const ends = drawnLinkEnds(sa, press(deg), shapeOf(below), null);
      expect(ends.source.anchor).toBeUndefined();
      expect(ends.source.at.y).toBeCloseTo(C.y + R, 6);
      expect(ends.target.anchor).toBeUndefined();
      expect(ends.target.at.y).toBeCloseTo(220 + 38 - R, 6);
    }
  });

  it('pressed on the facing side, the end is left to the layout all the same', () => {
    // A link has to be pressed out of some point of the ring: nobody placed
    // the end there. Kept, it stayed on that side when its device was moved
    // to the other side of its neighbour.
    for (const deg of [70, 90, 110]) {
      const ends = drawnLinkEnds(sa, press(deg), shapeOf(below), null);
      expect(ends.source.anchor).toBeUndefined();
      expect(bearing(ends.source.at)).toBeCloseTo(90, 4);
    }
  });

  it('let go on the band, the far end stays there only on the side facing back', () => {
    const facing = dropOn(below, -110);
    expect(drawnLinkEnds(sa, press(90), shapeOf(below), facing).target.anchor).toEqual(facing!.anchor);
    // The far side and a side: the device is meant, not that point of it.
    for (const deg of [90, 0, 180]) {
      const hit = dropOn(below, deg);
      expect(hit?.nodeId).toBe('below');
      expect(drawnLinkEnds(sa, press(90), shapeOf(below), hit).target.anchor).toBeUndefined();
    }
  });

  it('a device and the section it stands in have no far side: both ends stay where they were put', () => {
    const zone = box('z', 'zone', -100, -100, 400, 300);
    const edge = endTargetAt([zone], { x: 100, y: -99 }, { zoom: 1, shapeOf, drawing: true });
    expect(edge?.nodeId).toBe('z');
    const ends = drawnLinkEnds(sa, press(180), shapeOf(zone), edge);
    expect(ends.source.anchor).toEqual(press(180).anchor);
    expect(ends.target.anchor).toEqual(edge!.anchor);
  });
});

describe('the ring band', () => {
  it('has its width on screen at any zoom, until the device is too small to spare it', () => {
    const s = shapeOf(glyph('a', 0, 0));
    for (const k of [4, 1, 0.75]) {
      expect(bandReach(s, k).inner * k).toBeCloseTo(8, 9);
      expect(bandReach(s, k).outer * k).toBeCloseTo(4, 9);
    }
    // Drawn very small, the device keeps the greater part of itself.
    for (const k of [0.35, 0.1]) {
      expect(bandReach(s, k).inner).toBeCloseTo(R * 0.3, 9);
      expect(bandReach(s, k).outer).toBeCloseTo(R * 0.15, 9);
    }
  });

  it('belongs to the topmost device under the pointer, and lies along its outline', () => {
    const a = glyph('a', 0, 0);
    const b = glyph('b', 40, 0);
    expect(bandDeviceAt([a, b], { x: 60, y: 38 }, 1, shapeOf)?.id).toBe('b');
    expect(bandDeviceAt([a, b], onRing(180), 1, shapeOf)?.id).toBe('a');
    expect(bandDeviceAt([a], onRing(180, R + 10), 1, shapeOf)).toBeUndefined();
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
