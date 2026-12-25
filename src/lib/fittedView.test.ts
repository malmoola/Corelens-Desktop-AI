/** What a view does when the canvas changes size: see fittedView.ts. */
import { describe, expect, it } from 'vitest';

import type { View } from './farView';
import { anyInSight, fitOf, fittedInstead, keepMiddle, sameView, showFit } from './fittedView';

const flow = () => {
  let now: View = { x: 0, y: 0, zoom: 1 };
  return { setViewport: (v: View) => { now = v; }, get now() { return now; } };
};

describe('a fitted view', () => {
  it('is known as one until it is moved', () => {
    const rf = flow();
    let room = 400;
    const fit = () => ({ x: room / 2, y: 0, zoom: room / 800 });
    showFit(rf, fit);
    expect(rf.now).toEqual({ x: 200, y: 0, zoom: 0.5 });
    expect(fitOf(rf.now)).toBe(fit);
    room = 800;
    expect(fitOf(rf.now)!()).toEqual({ x: 400, y: 0, zoom: 1 });
    expect(fitOf({ ...rf.now, x: 203 })).toBeNull();
    expect(fitOf({ ...rf.now, zoom: 0.51 })).toBeNull();
  });

  it('with nothing to fit leaves the view and what is known of it alone', () => {
    const rf = flow();
    const fit = () => ({ x: 5, y: 5, zoom: 1 });
    showFit(rf, fit);
    expect(showFit(rf, () => null)).toBeNull();
    expect(rf.now).toEqual({ x: 5, y: 5, zoom: 1 });
    expect(fitOf(rf.now)).toBe(fit);
  });

  it('can be handed to another fit, and is still where it was', () => {
    const rf = flow();
    showFit(rf, () => ({ x: 5, y: 5, zoom: 1 }));
    const other = () => ({ x: 9, y: 9, zoom: 2 });
    fittedInstead(other);
    expect(fitOf(rf.now)).toBe(other);
  });
});

describe('a view somebody moved', () => {
  it('keeps the point in the middle of the canvas', () => {
    const v = { x: -120, y: 60, zoom: 2 };
    const to = keepMiddle(v, { width: 900, height: 600 }, { width: 400, height: 700 });
    expect(to.zoom).toBe(2);
    expect((200 - to.x) / 2).toBe((450 - v.x) / 2);
    expect((350 - to.y) / 2).toBe((300 - v.y) / 2);
    expect(sameView(keepMiddle(to, { width: 400, height: 700 }, { width: 900, height: 600 }), v)).toBe(true);
  });

  it('is out of sight where no object is in the canvas', () => {
    const boxes = [{ x: 0, y: 0, w: 76, h: 76 }];
    const size = { width: 400, height: 300 };
    expect(anyInSight(boxes, { x: 0, y: 0, zoom: 1 }, size)).toBe(true);
    expect(anyInSight(boxes, { x: -70, y: 0, zoom: 1 }, size)).toBe(true);
    expect(anyInSight(boxes, { x: -80, y: 0, zoom: 1 }, size)).toBe(false);
    expect(anyInSight(boxes, { x: 0, y: 301, zoom: 1 }, size)).toBe(false);
    expect(anyInSight([], { x: 0, y: 0, zoom: 1 }, size)).toBe(false);
  });
});
