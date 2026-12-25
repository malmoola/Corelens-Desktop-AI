import { describe, expect, it } from 'vitest';

import { captionPlace } from './areaCaption';
import { chipObstacles } from './portLabels';

const area = { x: 0, y: 0, w: 480, h: 300 };
const device = (x: number, y: number, label = 'AP-1') => ({ x, y, w: 76, h: 76, round: true, nameH: 22, label });

describe("an area's caption", () => {
  it('is in the bottom left corner where nothing stands there', () => {
    expect(captionPlace(area, 'VLAN 20 Users', [])).toBe('bottom-left');
    expect(captionPlace(area, 'VLAN 20 Users', chipObstacles([device(200, 60)]))).toBe('bottom-left');
  });

  it('is not written over a device at the foot of the area, nor over its name', () => {
    // The symbol above the corner, its name in it.
    expect(captionPlace(area, 'VLAN 20 Users', chipObstacles([device(20, 200)]))).toBe('bottom-right');
    // A row of them along the foot.
    const row = [20, 130, 240, 350].map((x) => device(x, 215));
    expect(captionPlace(area, 'VLAN 20 Users', chipObstacles(row))).toBe('top-left');
    // And along the top as well.
    expect(captionPlace(area, 'VLAN 20 Users', chipObstacles([...row, ...[20, 130, 240, 350].map((x) => device(x, 10))]))).toBe('above');
  });
});
