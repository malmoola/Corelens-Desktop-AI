import { describe, expect, it } from 'vitest';

import { NAME_CUT_MIN, NAME_GROWTH, cutName, nameRooms, nameScale, namesWithRoom, type NamedGlyph } from './nameRoom';
import { nameWidth } from './layoutFootprint';
import { portLabelScale } from './portLabels';

const at = (id: string, x: number, y: number, label = id): NamedGlyph => ({ id, x, y, w: 76, h: 76, label });

describe('names zoomed out', () => {
  it('are as tall as the port labels beside them at every zoom', () => {
    for (const zoom of [0.1, 0.33, 0.42, 0.6, 0.75, 0.89, 1, 2]) {
      const k = portLabelScale(zoom);
      expect(12 * nameScale(k), String(zoom)).toBeGreaterThanOrEqual(10 * k - 0.06);
      expect(nameScale(k)).toBeLessThanOrEqual(NAME_GROWTH);
    }
    expect(nameScale(1)).toBe(1);
  });

  it('grow where a layout has set the devices', () => {
    expect([...namesWithRoom([at('ACC-1', 0, 0), at('ACC-2', 110, 0), at('AP-1', 0, 150)])].sort()).toEqual(['ACC-1', 'ACC-2', 'AP-1']);
  });

  it('do not grow onto the next name, nor onto another device', () => {
    // Two names that are just clear of each other at their own size.
    const long = 'CAMPUS-DIST-WEST-01';
    const row = namesWithRoom([at('a', 0, 0, long), at('b', 170, 0, long), at('c', 600, 0, long)]);
    expect([...row]).toEqual(['c']);
    // One device close under another, whose symbol starts where the name ends.
    expect([...namesWithRoom([at('top', 0, 0), at('under', 0, 99)])]).toEqual(['under']);
    // Whichever of them comes first on the page.
    expect([...namesWithRoom([at('under', 0, 99), at('top', 0, 0)])]).toEqual(['under']);
  });

  it('without a name there is nothing to grow', () => {
    expect(namesWithRoom([at('x', 0, 0, '')]).size).toBe(0);
  });
});

describe('a name without the room to grow whole', () => {
  const long = 'CAMPUS-DIST-WEST-01';

  it('grows on one line as wide as the room between it and the next name', () => {
    // Just clear of each other at their own size, as a layout sets a row.
    const rooms = nameRooms([at('a', 0, 0, long), at('b', 170, 0, long), at('c', 600, 0, long)]);
    expect(rooms.get('c')).toBe(Infinity);
    const a = rooms.get('a')!;
    const b = rooms.get('b')!;
    expect(a).toBeGreaterThanOrEqual(NAME_CUT_MIN);
    expect(a).toBeLessThan(170);
    expect(b).toBe(a);
    // The two lines do not meet: each is centred under its device.
    expect(38 + a / 2).toBeLessThan(170 + 38 - b / 2);
    // And both names say which device it is.
    const shown = cutName(long, a, 12 * NAME_GROWTH);
    expect(shown).not.toBe(long);
    expect(shown.startsWith('CAMPUS')).toBe(true);
    expect(shown.endsWith('01')).toBe(true);
    expect(shown).toContain('\u2026');
    expect(nameWidth(shown, 12 * NAME_GROWTH)).toBeLessThanOrEqual(a);
  });

  it('takes what a short name beside it leaves', () => {
    const rooms = nameRooms([at('a', 0, 0, 'CAMPUS-DISTRIBUTION-WEST-BUILDING-01'), at('b', 125, 0, 'FW1')]);
    // More than half of what is between the two, and clear of the short name.
    const a = rooms.get('a')!;
    expect(a).toBeGreaterThan(125);
    expect(a).toBeLessThan(Infinity);
    expect(a / 2 + nameWidth('FW1', 12 * NAME_GROWTH) / 2).toBeLessThan(125);
    // The short one is written whole.
    expect(cutName('FW1', rooms.get('b')!, 12 * NAME_GROWTH)).toBe('FW1');
  });

  it('keeps off a device beside it', () => {
    // A device with no name stands a little lower, beside where the name is written.
    const rooms = nameRooms([at('a', 0, 0, 'CAMPUS-DISTRIBUTION-WEST-BUILDING-01'), at('x', 120, 60, '')]);
    const a = rooms.get('a')!;
    expect(a).toBeLessThanOrEqual(2 * (120 - 38));
    expect(a).toBeGreaterThanOrEqual(NAME_CUT_MIN);
  });

  it('stays its own size where a device stands right under it, or there is no room worth a name', () => {
    expect(nameRooms([at('top', 0, 0), at('under', 0, 99)]).has('top')).toBe(false);
    const packed = nameRooms([at('a', 0, 0, long), at('b', 80, 0, long)]);
    expect(packed.size).toBe(0);
  });

  it('is written whole on one line where one line has the room and its own lines have not', () => {
    // Two lines at its own size, with a device close under them.
    const two = 'CAMPUS DISTRIBUTION WEST BUILDING-01';
    const rooms = nameRooms([at('a', 0, 0, two), at('under', 0, 76 + 6 + 2 * 16.2 * NAME_GROWTH - 4, 'U')]);
    const a = rooms.get('a')!;
    expect(a).toBeGreaterThan(190);
    expect(cutName(two, a, 12 * NAME_GROWTH)).toBe(two);
  });

  it('nothing grows where the port labels are their own size', () => {
    expect(nameRooms([at('a', 0, 0), at('b', 400, 0)], 1).size).toBe(0);
  });

  it('counts the lines of a theme that writes names narrower', () => {
    // One line at 190, two at 132: with a device where the second line would be.
    const name = 'CAMPUS-CORE WEST-01';
    const devices = [at('a', 0, 0, name), at('under', 0, 76 + 6 + 16.2 * NAME_GROWTH + 2, 'U')];
    expect(nameRooms(devices).get('a')).toBe(Infinity);
    expect(nameRooms(devices, NAME_GROWTH, { wrap: 132 }).get('a')).not.toBe(Infinity);
  });
});

describe('a name cut to its room', () => {
  it('is whole where it goes in', () => {
    expect(cutName('  ACC-1 ', 100)).toBe('ACC-1');
  });

  it('keeps its start and its end', () => {
    const shown = cutName('HQ-BLDG-A-FLOOR1-ACCESS-07', 110);
    expect(shown).toMatch(/^HQ-.+\u2026.*07$/);
    expect(nameWidth(shown)).toBeLessThanOrEqual(110);
    // And as much of it as goes in: one more letter would not.
    expect(nameWidth(`${shown}S`)).toBeGreaterThan(110 - 12);
  });

  it('comes to a mark alone where nothing goes in', () => {
    expect(cutName('CORE', 4)).toBe('\u2026');
  });
});
