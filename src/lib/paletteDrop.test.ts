import { describe, expect, it } from 'vitest';

import { iconArtwork, iconClassOf, nodeForDrop, parseIconClasses, svgToDataUrl, type DropDeps } from './paletteDrop';
import { TIER_OF_TYPE, tiersFor } from './hierarchyLayout';
import type { DeviceNodeData, NoteNodeData } from '../types/domain';
import type { TopoNode } from '../state/store';

const deviceNode = (type: string, x: number, y: number): TopoNode =>
  ({
    id: `dev-${type}`,
    type: 'device',
    position: { x, y },
    data: {
      label: type,
      deviceType: type,
      addresses: [],
      tags: [],
      locked: false,
      maintenance: false,
      showDetails: true,
    } as unknown as DeviceNodeData,
  }) as unknown as TopoNode;

const noteNode = (x: number, y: number, variant: NoteNodeData['variant'] = 'plain'): TopoNode =>
  ({
    id: `note-${variant}`,
    type: 'note',
    position: { x, y },
    data: { variant } as unknown as NoteNodeData,
  }) as unknown as TopoNode;

const deps = (icons: DropDeps['iconLibrary'] = []): DropDeps => ({
  makeDeviceNode: deviceNode as DropDeps['makeDeviceNode'],
  makeNote: noteNode as DropDeps['makeNote'],
  iconLibrary: icons,
});

/** Decodes the base64 payload of a data: URL back to the original string. */
const decode = (url: string): string => {
  const b64 = url.split(',')[1] ?? '';
  const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
  return new TextDecoder().decode(bytes);
};

const LIBRARY = [
  { id: 'edge-router', name: 'Edge Router', category: 'Routing WAN', svg: '<svg><path d="M0 0"/></svg>' },
  { id: 'accents', name: 'Accénts ✓', category: 'Custom', svg: '<svg><text>café ✓</text></svg>' },
];

describe('nodeForDrop', () => {
  it('creates a plain note', () => {
    const n = nodeForDrop('note', 10, 20, deps());
    expect(n?.type).toBe('note');
    expect((n?.data as NoteNodeData).variant).toBe('plain');
  });

  it('creates a change note', () => {
    const n = nodeForDrop('change-note', 0, 0, deps());
    expect((n?.data as NoteNodeData).variant).toBe('change');
  });

  it('creates a built-in device for a bare type', () => {
    const n = nodeForDrop('firewall', 5, 6, deps());
    expect(n?.type).toBe('device');
    expect((n?.data as DeviceNodeData).deviceType).toBe('firewall');
    expect(n?.position).toEqual({ x: 5, y: 6 });
  });

  it('creates a library icon node with both a reference and an inlined copy', () => {
    const n = nodeForDrop('icon:edge-router', 40, 50, deps(LIBRARY));
    const data = n?.data as DeviceNodeData;
    expect(data.iconRef).toBe('edge-router');
    // The label comes from the library, not the slug.
    expect(data.label).toBe('Edge Router');
    // The inlined copy is what makes an export render without the library.
    expect(data.imageDataUrl).toMatch(/^data:image\/svg\+xml;base64,/);
    expect(decode(data.imageDataUrl as string)).toContain('<path');
  });

  it('keeps the reference when the icon is not currently loaded', () => {
    // A project built against a library folder that is not mounted right now
    // should still record which icon it wanted.
    const n = nodeForDrop('icon:not-loaded', 0, 0, deps(LIBRARY));
    const data = n?.data as DeviceNodeData;
    expect(data.iconRef).toBe('not-loaded');
    expect(data.label).toBe('not-loaded');
    expect(data.imageDataUrl).toBeUndefined();
  });

  it('makes a described stencil the class its manifest names, with its details', () => {
    const described = [{
      id: 'lab-lb', name: 'Lab LB', category: 'Lab', svg: '<svg><path d="M0 0"/></svg>',
      meta: { class: 'load-balancer', vendor: 'Example Networks', model: 'LB-2', ports: 4,
        portNaming: 'eth{n}', rackUnits: 2, licence: 'Drawn by the lab team' },
    }];
    const data = nodeForDrop('icon:lab-lb', 0, 0, deps(described))?.data as DeviceNodeData;
    expect(data.deviceType).toBe('load-balancer');
    expect(data.vendor).toBe('Example Networks');
    expect(data.model).toBe('LB-2');
    expect(data.portCount).toBe(4);
    expect(data.portNaming).toBe('eth{n}');
    expect(data.rackUnits).toBe(2);
    expect(data.stencilLicence).toBe('Drawn by the lab team');
    // Still its own artwork, inlined.
    expect(data.imageDataUrl).toMatch(/^data:image\/svg\+xml;base64,/);
  });

  it('falls back to a generic device for a class it does not know', () => {
    const odd = [{ id: 'odd', name: 'Odd', category: 'Lab', svg: '<svg/>', meta: { class: 'toaster', licence: 'x' } }];
    const data = nodeForDrop('icon:odd', 0, 0, deps(odd))?.data as DeviceNodeData;
    expect(data.deviceType).toBe('generic');
    expect(data.stencilLicence).toBe('x');
  });

  it('leaves an undescribed icon generic and with no licence', () => {
    const data = nodeForDrop('icon:edge-router', 0, 0, deps(LIBRARY))?.data as DeviceNodeData;
    expect(data.deviceType).toBe('generic');
    expect(data.stencilLicence).toBeUndefined();
  });

  it('makes a logical boundary a section that knows its kind', () => {
    const n = nodeForDrop('boundary:vlan', 3, 4, deps());
    const data = n?.data as DeviceNodeData;
    expect(data.deviceType).toBe('zone');
    expect(data.boundaryKind).toBe('vlan');
    expect(data.label).toBe('VLAN boundary');
    expect(nodeForDrop('boundary:toaster', 0, 0, deps())).toBeNull();
  });

  it('ignores an empty payload and a bare icon: prefix', () => {
    expect(nodeForDrop('', 0, 0, deps())).toBeNull();
    expect(nodeForDrop('   ', 0, 0, deps())).toBeNull();
    expect(nodeForDrop('icon:', 0, 0, deps(LIBRARY))).toBeNull();
  });
});

describe('svgToDataUrl', () => {
  it('round-trips ASCII', () => {
    const url = svgToDataUrl('<svg><path d="M0 0"/></svg>');
    expect(decode(url)).toBe('<svg><path d="M0 0"/></svg>');
  });

  it('handles non-ASCII, which plain btoa cannot', () => {
    // btoa('café') throws InvalidCharacterError; encoding to UTF-8 first is the
    // reason this helper exists rather than calling btoa directly.
    const svg = '<svg><text>café ✓</text></svg>';
    const url = svgToDataUrl(svg);
    expect(decode(url)).toBe(svg);
  });

  it('does not throw on an icon with accented characters from the library', () => {
    expect(() => svgToDataUrl(LIBRARY[1]!.svg)).not.toThrow();
  });
});

describe('a class given to an imported icon', () => {
  // An invented shape, drawn here: a plain box.
  const BOX = { id: 'plain-box', name: 'Plain box', category: 'Example', svg: '<svg viewBox="0 0 10 10"><rect width="10" height="10"/></svg>' };
  const classed = { ...BOX, id: 'classed-box', meta: { class: 'router', licence: 'Example licence' } } as unknown as DropDeps['iconLibrary'][number];

  it('drops the icon as that class, the person\'s choice over a manifest\'s', () => {
    const plain = nodeForDrop('icon:plain-box', 0, 0, deps([BOX]));
    expect((plain?.data as DeviceNodeData).deviceType).toBe('generic');
    const chosen = nodeForDrop('icon:plain-box', 0, 0, { ...deps([BOX]), iconClasses: { 'plain-box': 'access-switch' } });
    expect((chosen?.data as DeviceNodeData).deviceType).toBe('access-switch');
    expect((chosen?.data as DeviceNodeData).imageDataUrl).toBe(svgToDataUrl(BOX.svg));
    // A manifest's class stands until the person chooses another.
    expect(iconClassOf('classed-box', classed, {})).toBe('router');
    expect(iconClassOf('classed-box', classed, { 'classed-box': 'core-switch' })).toBe('core-switch');
    // A stored value that is no device class is not a class.
    expect(iconClassOf('plain-box', undefined, { 'plain-box': 'toaster' })).toBe('generic');
  });

  it('puts a device drawn with a classed icon in that class\'s tier', () => {
    const dropped = nodeForDrop('icon:plain-box', 0, 0, { ...deps([BOX]), iconClasses: { 'plain-box': 'core-switch' } })!;
    const d = dropped.data as DeviceNodeData;
    // With nothing connected only its class can place it: in the tier of a
    // built-in core switch, above an access switch.
    const page = (type: DeviceNodeData['deviceType']) => [
      { id: 'x', deviceType: type, width: 76, height: 76 },
      { id: 'core', deviceType: 'core-switch' as const, width: 76, height: 76 },
      { id: 'access', deviceType: 'access-switch' as const, width: 76, height: 76 },
    ];
    const tiers = tiersFor(page(d.deviceType), []);
    expect(tiers.get('x')).toBe(tiers.get('core'));
    expect(tiers.get('x')!).toBeLessThan(tiers.get('access')!);
    // The same icon unclassed is generic, which has no tier of its own and,
    // linked to nothing, goes below every typed device.
    expect(TIER_OF_TYPE.generic).toBeUndefined();
    const generic = tiersFor(page('generic'), []);
    expect(generic.get('x')!).toBeGreaterThan(generic.get('access')!);
  });

  it('reads the stored classes, keeping only real device classes', () => {
    expect(parseIconClasses(undefined)).toEqual({});
    expect(parseIconClasses('not json')).toEqual({});
    expect(parseIconClasses('[1,2]')).toEqual({});
    expect(parseIconClasses(JSON.stringify({ a: 'router', b: 'toaster', c: 7 }))).toEqual({ a: 'router' });
  });

  it('gives a device everything of the icon\'s and nothing of the one before', () => {
    expect(iconArtwork(classed)).toEqual({
      imageDataUrl: svgToDataUrl(BOX.svg),
      iconRef: 'classed-box',
      ownArtwork: undefined,
      stencilLicence: 'Example licence',
    });
    const own = iconArtwork({ ...BOX, own: true });
    expect(own.ownArtwork).toBe(true);
    expect('stencilLicence' in own && own.stencilLicence === undefined).toBe(true);
  });
});
