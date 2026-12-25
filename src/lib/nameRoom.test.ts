import { describe, expect, it } from 'vitest';

import { nameScale, namesWithRoom, NAME_GROWTH, type NamedGlyph } from './nameRoom';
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
