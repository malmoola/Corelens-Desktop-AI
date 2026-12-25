import { describe, expect, it } from 'vitest';

import { DEVICE_KINDS, colourForKey, groupColour, keyFor, keyForData, legendFor } from './tinting';
import { DEVICE_LABEL } from '../components/icons';
import { canvasPalette } from '../theme';
import { SHAPE_DEVICE_TYPES, type DeviceType } from '../types/domain';
import type { TopoNode } from '../state/store';

const device = (id: string, over: Record<string, unknown> = {}): TopoNode =>
  ({
    id, type: 'device', position: { x: 0, y: 0 },
    data: {
      label: id, deviceType: 'access-switch', tags: [], addresses: [],
      locked: false, maintenance: false, showDetails: true, ...over,
    },
  }) as TopoNode;

const withAddress = (id: string, ip: string) =>
  device(id, { addresses: [{ id: 'a', label: 'Mgmt', address: ip, isPrimary: true }] });

describe('keyFor', () => {
  it('groups by the /24 a device is on', () => {
    expect(keyFor(withAddress('a', '10.0.14.7'), 'subnet')).toBe('10.0.14.0/24');
  });

  it('says nothing for a device with no address', () => {
    expect(keyFor(device('a'), 'subnet')).toBeNull();
  });

  it('groups by what a device is', () => {
    expect(keyFor(device('a', { deviceType: 'firewall' }), 'role')).toBe('firewall');
  });

  it('groups by the first tag somebody chose', () => {
    // The crawler's own tags say how a device was found, not what it is or
    // where, and would colour the whole diagram one shade.
    const n = device('a', { tags: ['discovered', 'seen-only', 'site-hq', 'core'] });
    expect(keyFor(n, 'tag')).toBe('site-hq');
  });

  it('says nothing when every tag is the crawler own', () => {
    expect(keyFor(device('a', { tags: ['discovered', 'attached'] }), 'tag')).toBeNull();
  });

  it('says nothing at all when colouring by health', () => {
    expect(keyFor(withAddress('a', '10.0.0.1'), 'health')).toBeNull();
  });
});

describe('colourForKey', () => {
  it('gives the same key the same colour every time', () => {
    // Assigned from the key, not from a position in a list — otherwise adding
    // one device repaints every other one and the colours stop meaning
    // anything.
    const first = colourForKey('10.0.14.0/24', 'dark');
    expect(colourForKey('10.0.14.0/24', 'dark')).toBe(first);
  });

  it('gives different keys different colours, mostly', () => {
    const keys = ['10.0.1.0/24', '10.0.2.0/24', '10.0.3.0/24', '192.168.77.0/24'];
    const seen = new Set(keys.map((k) => colourForKey(k, 'dark')));
    expect(seen.size).toBeGreaterThan(2);
  });

  it('has a colour set for each ground', () => {
    expect(colourForKey('a', 'light')).not.toBe(colourForKey('a', 'dark'));
  });
});

describe('legendFor', () => {
  const nodes = [
    withAddress('a', '10.0.1.5'),
    withAddress('b', '10.0.1.9'),
    withAddress('c', '10.0.2.4'),
    device('d'),
  ];

  it('lists every group with how many are in it', () => {
    const legend = legendFor(nodes, 'subnet', 'dark');
    expect(legend.map((l) => [l.key, l.count])).toEqual([
      ['10.0.1.0/24', 2],
      ['10.0.2.0/24', 1],
    ]);
  });

  it('sorts by name so it does not reorder when a device is added', () => {
    const grown = legendFor([...nodes, withAddress('e', '10.0.0.1')], 'subnet', 'dark');
    expect(grown.map((l) => l.key)).toEqual(['10.0.0.0/24', '10.0.1.0/24', '10.0.2.0/24']);
  });

  it('sorts addresses the way a person reads them', () => {
    const many = [withAddress('a', '10.0.10.1'), withAddress('b', '10.0.2.1')];
    expect(legendFor(many, 'subnet', 'dark').map((l) => l.key)).toEqual([
      '10.0.2.0/24',
      '10.0.10.0/24',
    ]);
  });

  it('has nothing to show when colouring by health', () => {
    expect(legendFor(nodes, 'health', 'dark')).toEqual([]);
  });
});

describe('colour by VLAN', () => {
  const dev = (over: Record<string, unknown>) => ({
    label: 'x', deviceType: 'generic', tags: [], addresses: [],
    locked: false, maintenance: false, showDetails: true, ...over,
  }) as never;

  it('groups a device by the VLAN it was learned on', () => {
    expect(keyForData(dev({ vlan: '20' }), 'vlan')).toBe('VLAN 20');
  });

  it('a device with no VLAN is left uncoloured', () => {
    expect(keyForData(dev({}), 'vlan')).toBeNull();
  });
});

describe('colour by site, vendor, model and software version', () => {
  const dev = (over: Record<string, unknown>) => ({
    label: 'x', deviceType: 'access-switch', tags: [], addresses: [],
    locked: false, maintenance: false, showDetails: true, ...over,
  }) as never;
  const full = { site: 'Site A', vendor: 'Contoso', model: 'CS-9000', osVersion: 'Contoso OS Software, Version 4.1(2), RELEASE' };

  it('groups by the site a device is in', () => {
    expect(keyForData(dev(full), 'site')).toBe('Site A');
  });

  it('groups by vendor', () => {
    expect(keyForData(dev(full), 'vendor')).toBe('Contoso');
  });

  it('groups by model, with its vendor so two vendors are not confused', () => {
    expect(keyForData(dev(full), 'model')).toBe('Contoso CS-9000');
    expect(keyForData(dev({ model: 'CS-9000' }), 'model')).toBe('CS-9000');
  });

  it('groups by the release a device runs, within its vendor and model', () => {
    expect(keyForData(dev(full), 'version')).toBe('Contoso CS-9000 4.1(2)');
    // The same release on another model is another group.
    expect(keyForData(dev({ ...full, model: 'CS-2000' }), 'version')).toBe('Contoso CS-2000 4.1(2)');
  });

  it('leaves a device with no answer uncoloured', () => {
    for (const by of ['site', 'vendor', 'model', 'version'] as const) {
      expect(keyForData(dev({ site: '  ' }), by)).toBeNull();
    }
    // A model but no version is not a version.
    expect(keyForData(dev({ vendor: 'Contoso', model: 'CS-9000' }), 'version')).toBeNull();
  });

  it('lists each distinct key once in the legend, with its count', () => {
    const nodes = [
      device('a', full), device('b', full),
      device('c', { ...full, osVersion: 'Contoso OS Software, Version 4.0(9), RELEASE' }),
      device('d', { vendor: 'Contoso', model: 'CS-9000' }),
    ];
    expect(legendFor(nodes, 'version', 'dark').map((l) => [l.key, l.count])).toEqual([
      ['Contoso CS-9000 4.0(9)', 1],
      ['Contoso CS-9000 4.1(2)', 2],
    ]);
    expect(legendFor(nodes, 'vendor', 'dark').map((l) => [l.key, l.count])).toEqual([['Contoso', 4]]);
  });
});

describe('colour by what a device is', () => {
  const kinds = (Object.keys(DEVICE_LABEL) as DeviceType[]).filter((k) => !SHAPE_DEVICE_TYPES.has(k));

  it('every kind of device has a colour of its own, on either ground', () => {
    expect([...DEVICE_KINDS].sort()).toEqual([...kinds].sort());
    for (const ground of ['dark', 'light'] as const) {
      const colours = kinds.map((k) => groupColour('role', k, ground));
      expect(new Set(colours).size, ground).toBe(kinds.length);
      expect(colours).not.toContain(canvasPalette(ground).neutralNode);
    }
  });

  it('no two of them are close enough to be taken for each other', () => {
    // Distance in OKLab, where 0.02 is about the least that can be told apart.
    const lab = (hex: string) => {
      const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)) as [number, number, number];
      const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
      const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
      const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
      return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s] as const;
    };
    for (const ground of ['dark', 'light'] as const) {
      const all = kinds.map((k) => ({ k, c: lab(groupColour('role', k, ground)) }));
      for (const [i, a] of all.entries()) {
        for (const b of all.slice(i + 1)) {
          expect(Math.hypot(a.c[0] - b.c[0], a.c[1] - b.c[1], a.c[2] - b.c[2]), `${ground}: ${a.k} and ${b.k}`).toBeGreaterThan(0.08);
        }
      }
    }
  });

  it('the key names a kind as the shapes panel does, and leaves out what is only drawn', () => {
    const nodes = [device('a', { deviceType: 'access-point' }), device('h', { deviceType: 'vm-host' }), device('z', { deviceType: 'zone' }), device('t', { deviceType: 'text' })];
    expect(legendFor(nodes, 'role', 'dark', (k) => DEVICE_LABEL[k as DeviceType]).map((l) => [l.name, l.count])).toEqual([['VM host', 1], ['Wireless AP', 1]]);
  });
});
