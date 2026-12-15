import { describe, expect, it } from 'vitest';

import { hangsOffLinks } from './hangsOff';
import type { TopoNode } from '../state/store';

const node = (id: string, label: string, over: Record<string, unknown> = {}): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'generic', tags: [], addresses: [], ...over } }) as never;
const from = (links: ReturnType<typeof hangsOffLinks>) => Object.fromEntries(links.map((l) => [l.target, l.source]));

describe('the device a host says it hangs off', () => {
  it('is the longest leading part of what it says that names a device on the page', () => {
    const nodes = [
      node('sw', 'SW1'),
      node('ap', 'AP Lobby'),
      node('core', '192.0.2.7', { hostname: 'LAB-CORE-SW1' }),
      node('h1', 'printer', { switchPort: 'SW1 Gi1/0/11' }),
      // A port name with a space in it.
      node('h2', 'camera', { switchPort: 'SW1 Port 4' }),
      // A device name alone, with a space in it: behind it, on no port anything named.
      node('h3', 'phone', { switchPort: 'AP Lobby' }),
      node('h4', 'laptop', { switchPort: 'sw1' }),
      // By the hostname a crawl learned, where the label is an address.
      node('h5', 'till', { switchPort: 'LAB-CORE-SW1 Gi0/3' }),
      node('h6', 'kiosk', { switchPort: 'AP Lobby wifi0' }),
    ];
    expect(from(hangsOffLinks(nodes))).toEqual({ h1: 'sw', h2: 'sw', h3: 'ap', h4: 'sw', h5: 'core', h6: 'ap' });
    expect(hangsOffLinks(nodes).every((l) => l.direction === 'reverse')).toBe(true);
  });

  it('is nothing where no part names a device, and never the host itself', () => {
    const nodes = [
      node('sw', 'SW1'),
      node('h1', 'printer', { switchPort: 'SW9 Gi0/1' }),
      node('h2', 'SW1 Gi0/2', { switchPort: 'SW1 Gi0/2' }),
      node('h3', 'server', { switchPort: '   ' }),
    ];
    // The second names itself whole and the switch by its first part: the switch it is.
    expect(from(hangsOffLinks(nodes))).toEqual({ h2: 'sw' });
  });

  it('prefers the longer name where one device is named by the start of another', () => {
    const nodes = [node('a', 'SW1'), node('b', 'SW1 Annex'), node('h', 'host', { switchPort: 'SW1 Annex Gi0/1' })];
    expect(from(hangsOffLinks(nodes))).toEqual({ h: 'b' });
  });
});
