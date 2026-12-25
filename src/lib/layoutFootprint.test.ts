/**
 * The room a device takes on the page with its name under it, and the
 * counts the layouts' rules are written in.
 */
import { describe, expect, it } from 'vitest';

import { leftTheView, shownPart } from './arrangeView';
import { footprintBox, footprintOf, footprintOfNode, labelBox, NAME_MAX } from './layoutFootprint';
import { layoutReport } from './layoutRules';

const glyph = (label: string, over: Partial<Parameters<typeof footprintOf>[0]> = {}) =>
  footprintOf({ width: 76, height: 76, label, address: '', links: 0, maintenance: false, under: true, ...over });

describe('a device’s footprint', () => {
  it('is 172 by 137 for a 76 px symbol with a short name and its address under it', () => {
    const f = glyph('SW-1', { address: '192.0.2.1' });
    expect(f.slotW).toBe(172);
    // The symbol, 6 px, the name, the address, room for one line more, 12 px.
    expect(f.slotH).toBeCloseTo(137.2, 1);
    const bare = glyph('SW-1');
    expect(bare.slotW).toBe(172);
    expect(bare.labelH).toBeCloseTo(16.2, 1);
    expect(bare.slotH).toBeCloseTo(123.7, 1);
  });

  it('grows with a long name, and wraps one too long for a line at a space or after a hyphen', () => {
    const long = glyph('DISTRIBUTION-SWITCH-A1');
    expect(long.labelW).toBeGreaterThan(76);
    expect(long.slotW).toBeCloseTo(long.labelW + 16, 5);
    const wrapped = glyph('BUILDING-NORTH-DISTRIBUTION-SWITCH-NUMBER-ONE');
    expect(wrapped.labelW).toBe(NAME_MAX);
    expect(wrapped.labelH).toBeGreaterThan(long.labelH * 1.9);
    // `ROW-04` is not broken before its number.
    expect(glyph('ROW-04').labelH).toBeCloseTo(16.2, 1);
  });

  it('has a line for the count of links on a crowded device, and for an address that is shown', () => {
    const plain = glyph('CORE-1');
    expect(glyph('CORE-1', { links: 9 }).labelH).toBeGreaterThan(plain.labelH);
    expect(glyph('CORE-1', { address: '192.0.2.1' }).labelH).toBeGreaterThan(plain.labelH);
    // Room for that line is kept under every device, crowded or not.
    expect(glyph('CORE-1', { links: 9 }).slotH).toBe(plain.slotH);
  });

  it('has nothing under a shape or a card', () => {
    const card = footprintOfNode({ width: 180, height: 64, data: { label: 'CORE-1', deviceType: 'core-switch' } }, 0, 'card');
    expect([card.labelW, card.labelH]).toEqual([0, 0]);
    const shape = footprintOfNode({ width: 168, height: 92, data: { label: 'Servers', deviceType: 'rectangle' } }, 0, 'glyph');
    expect([shape.labelW, shape.labelH]).toEqual([0, 0]);
    expect(labelBox({ x: 0, y: 0 }, shape)).toBeNull();
  });

  it('is one box on the page: the symbol, and the name centred 6 px under it', () => {
    const f = glyph('DISTRIBUTION-SWITCH-A1');
    const box = footprintBox({ x: 100, y: 50 }, f);
    expect(box.x).toBeCloseTo(100 + (76 - f.labelW) / 2, 5);
    expect(box.y).toBe(50);
    expect(box.h).toBeCloseTo(76 + 6 + f.labelH, 5);
    expect(labelBox({ x: 100, y: 50 }, f)!.y).toBe(50 + 76 + 6);
  });
});

describe('what the rules count', () => {
  const foot = glyph('SW-1');
  const dev = (id: string, x: number, y: number) => ({ id, x, y, foot });

  it('counts links that cross, and a link through a device that is not one of its ends', () => {
    const r = layoutReport({
      devices: [dev('a', 0, 0), dev('b', 600, 600), dev('c', 600, 0), dev('d', 0, 600), dev('m', 300, 300)],
      links: [{ source: 'a', target: 'b' }, { source: 'c', target: 'd' }],
    });
    expect(r.crossings).toBe(1);
    // Both run through the device in the middle.
    expect(r.throughInBlock + r.throughPartner + r.throughForeign).toBe(2);
    expect([r.deviceOverlaps, r.labelOnLabel, r.labelOnDevice]).toEqual([0, 0, 0]);
  });

  it('counts a device on a device, a name on a name, and a name on a device', () => {
    expect(layoutReport({ devices: [dev('a', 0, 0), dev('b', 40, 10)], links: [] }).deviceOverlaps).toBe(1);
    const wide = glyph('DISTRIBUTION-SWITCH-A1');
    const names = layoutReport({ devices: [{ id: 'a', x: 0, y: 0, foot: wide }, { id: 'b', x: 100, y: 0, foot: wide }], links: [] });
    expect(names.deviceOverlaps).toBe(0);
    expect(names.labelOnLabel).toBe(1);
    expect(layoutReport({ devices: [dev('a', 0, 0), dev('b', 0, 86)], links: [] }).labelOnDevice).toBe(1);
  });

  it('counts a pair that is not side by side, a link that does not point down, and a locked device that moved', () => {
    const r = layoutReport({
      devices: [dev('fw', 0, 300), dev('core-1', 0, 0), dev('core-2', 200, 100)],
      links: [{ source: 'fw', target: 'core-1' }],
      pairs: [['core-1', 'core-2']],
      level: { fw: 0, 'core-1': 1, 'core-2': 1 },
      before: new Map([['fw', { x: 0, y: 290 }]]),
      fixed: ['fw'],
    });
    expect([r.pairs, r.pairsSideBySide]).toEqual([1, 0]);
    expect([r.fedLinks, r.wrongFeeds]).toEqual([1, 1]);
    expect(r.fixedMoved).toBe(10);
  });
});

describe('whether a layout’s result is still in the window', () => {
  it('reads the part of the drawing a window shows from where it is moved to and how far it is zoomed', () => {
    expect(shownPart({ x: -200, y: -100, zoom: 0.5 }, { width: 800, height: 600 })).toEqual({ x: 400, y: 200, width: 1600, height: 1200 });
  });

  it('says a box that is not wholly inside has left, and none has when all are', () => {
    const shown = { x: 0, y: 0, width: 1000, height: 800 };
    expect(leftTheView([{ x: 10, y: 10, width: 76, height: 76 }], shown)).toBe(false);
    expect(leftTheView([{ x: 10, y: 10, width: 76, height: 76 }, { x: 960, y: 10, width: 76, height: 76 }], shown)).toBe(true);
    expect(leftTheView([{ x: -5, y: 10, width: 76, height: 76 }], shown)).toBe(true);
    // A window with no size yet shows nothing to compare with.
    expect(leftTheView([{ x: 5000, y: 10, width: 76, height: 76 }], { x: 0, y: 0, width: 0, height: 0 })).toBe(false);
  });
});
