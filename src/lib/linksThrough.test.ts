/**
 * The count a layout is held to: a link through a device that is not one
 * of its ends, whoever the device belongs to, by its symbol or its name.
 */
import { describe, expect, it } from 'vitest';

import { footprintOf } from './layoutFootprint';
import { linksThrough } from './linksThrough';

const foot = footprintOf({ width: 76, height: 76, label: 'ACC-01', address: '', links: 2, maintenance: false, under: true });
const at = (id: string, x: number, y: number) => ({ id, x, y, foot });

describe('links through a device', () => {
  it('counts a sibling in front of a device on the row behind it', () => {
    const over: string[] = [];
    const n = linksThrough([at('sw', 0, 0), at('front', 0, 240), at('behind', 0, 400)], [{ source: 'sw', target: 'front' }, { source: 'sw', target: 'behind' }], (a, b, by) => over.push(`${a}-${b} over ${by}`));
    expect(n).toBe(1);
    expect(over).toEqual(['sw-behind over front']);
  });

  it('counts a name as the device, and not a link’s own ends', () => {
    // Level with the name under the one in the middle, clear of its symbol.
    const row = [at('a', 0, 0), at('middle', 300, -54), at('b', 600, 0)];
    expect(linksThrough(row, [{ source: 'a', target: 'b' }])).toBe(1);
    expect(linksThrough(row, [{ source: 'a', target: 'middle' }, { source: 'middle', target: 'b' }])).toBe(0);
  });

  it('counts two cables between the same two devices once', () => {
    const three = [at('sw', 0, 0), at('front', 0, 240), at('behind', 0, 400)];
    expect(linksThrough(three, [{ source: 'sw', target: 'behind' }, { source: 'behind', target: 'sw' }])).toBe(1);
  });

  it('lets a link pass between two devices half a place either side of it, straight or curved', () => {
    const pair = [at('sw', 0, 0), at('left', -69, 420), at('right', 69, 420), at('behind', 0, 580)];
    expect(linksThrough(pair, [{ source: 'sw', target: 'behind' }])).toBe(0);
    expect(linksThrough(pair, [{ source: 'sw', target: 'behind' }], undefined, 'curved')).toBe(0);
  });

  it('finds what a long link passes anywhere along it', () => {
    const far = [at('a', -4000, 0), at('b', 4000, 900), at('on', 2000 - 38, 675 - 38), at('off', 2000 - 38, 900)];
    const over: string[] = [];
    expect(linksThrough(far, [{ source: 'b', target: 'a' }], (_a, _b, by) => over.push(by))).toBe(1);
    expect(over).toEqual(['on']);
  });
});
