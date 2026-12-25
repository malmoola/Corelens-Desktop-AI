import { describe, expect, it } from 'vitest';

import { checkedIds, countedByHealth, isContainer, isDevice, isShape } from './deviceKind';
import { PALETTE_GROUPS } from '../components/icons';
import { BOUNDARY_KINDS } from './boundaries';

const node = (id: string, deviceType: string, extra: Record<string, unknown> = {}) => ({ id, type: 'device', data: { label: id, deviceType, ...extra } });

describe('what is a device and what is a shape', () => {
  it('counts a switch, a firewall, a cloud service and a custom image as devices', () => {
    for (const cls of ['access-switch', 'firewall', 'internet', 'mpls-cloud', 'site', 'custom-image', 'generic']) {
      expect(isDevice(node('a', cls)), cls).toBe(true);
      expect(isShape(node('a', cls)), cls).toBe(false);
    }
  });

  it('counts a section, every boundary and every plain shape as none', () => {
    for (const cls of ['zone', 'rectangle', 'rounded', 'circle', 'diamond', 'cloud', 'callout', 'text']) {
      expect(isDevice(node('a', cls)), cls).toBe(false);
      expect(isShape(node('a', cls)), cls).toBe(true);
    }
    for (const kind of BOUNDARY_KINDS) {
      const boundary = node('b', 'zone', { boundaryKind: kind });
      expect(isDevice(boundary), kind).toBe(false);
      expect(isContainer(boundary), kind).toBe(true);
    }
    expect(isContainer(node('a', 'rectangle'))).toBe(false);
  });

  it('says of everything the palette lists under Shapes that it is a shape, but for a picture standing for a device', () => {
    const shapes = PALETTE_GROUPS.find((g) => g.title === 'Shapes')!.items;
    expect(shapes.length).toBeGreaterThan(5);
    for (const cls of shapes) expect(isShape(node('a', cls)), cls).toBe(cls !== 'custom-image');
  });

  it('takes a note for neither', () => {
    const note = { id: 'n', type: 'note', data: { text: 'spare' } };
    expect(isDevice(note)).toBe(false);
    expect(isShape(note)).toBe(false);
    expect(countedByHealth(note, new Set(['n']))).toBe(false);
  });

  it('counts a device by its health whether or not it is checked, and a shape only once a check is on it', () => {
    const checked = checkedIds([{ objectId: 'cloud' }, { objectId: 'sw' }]);
    expect(countedByHealth(node('sw', 'access-switch'), checked)).toBe(true);
    expect(countedByHealth(node('other', 'access-switch'), checked)).toBe(true);
    expect(countedByHealth(node('cloud', 'cloud'), checked)).toBe(true);
    expect(countedByHealth(node('section', 'zone'), checked)).toBe(false);
    expect(countedByHealth(node('vlan', 'zone', { boundaryKind: 'vlan' }), checked)).toBe(false);
  });
});
