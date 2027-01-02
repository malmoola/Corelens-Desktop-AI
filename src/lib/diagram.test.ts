import { describe, expect, it } from 'vitest';

import { fit, linkGeometry, renderDiagramSvg } from './diagram';
import { canvasShapeOf, layoutLinks } from './linkLayout';
import type { TopoEdge, TopoNode } from '../state/store';
import type { HealthStatus, ProjectMeta } from '../types/domain';
import { SHAPE_DEVICE_TYPES } from '../types/domain';
import { STATUS_COLOR_DARK, STATUS_COLOR_LIGHT } from '../theme';

const meta: ProjectMeta = {
  id: 'p1', name: 'Branch cutover', customer: 'Acme', site: 'HQ', ticket: 'CHG-1',
  engineer: 'Sam', description: '', createdAt: 0, updatedAt: 0, archived: false,
};

function device(id: string, x: number, y: number, over: Record<string, unknown> = {}): TopoNode {
  return {
    id, type: 'device', position: { x, y }, width: 176, height: 96,
    data: {
      label: `Device ${id}`, deviceType: 'access-switch', tags: [],
      addresses: [{ id: 'a', label: 'Mgmt', address: '10.0.0.1', isPrimary: true }],
      locked: false, maintenance: false, showDetails: true, ...over,
    },
  } as TopoNode;
}

const link: TopoEdge = {
  id: 'e1', source: 'n1', target: 'n2', sourceHandle: 'r', targetHandle: 'l',
  data: {
    sourcePortLabel: 'Gi1/0/1', targetPortLabel: 'Gi0/1', label: 'Uplink',
    pathType: 'smoothstep', direction: 'forward', width: 2, color: STATUS_COLOR_DARK.healthy,
    enabled: true, maintenance: false, healthRule: { type: 'both-endpoints' },
  },
} as TopoEdge;

const render = (
  nodes: TopoNode[],
  edges: TopoEdge[] = [],
  status: HealthStatus = 'healthy',
  nodeStyle: 'glyph' | 'card' = 'card',
) =>
  renderDiagramSvg({
    meta, nodes, edges,
    nodeStatus: () => status,
    linkStatus: () => status,
    includeTitleBlock: true,
    nodeStyle,
    now: new Date(0),
  });

describe('what counts as a plain shape rather than a device', () => {
  it('is one list, so the export draws a callout the way the canvas does', () => {
    // The canvas and the export each kept their own copy and the
    // copies differed — the canvas treated `callout` as a shape, the export
    // did not, so a callout was a box on screen and a device glyph in the
    // exported file. An export that does not show what the canvas shows is
    // the one thing an export must never do.
    for (const type of ['callout', 'zone', 'text', 'cloud', 'rectangle']) {
      expect(SHAPE_DEVICE_TYPES.has(type)).toBe(true);
    }
    // In glyph mode a device is drawn as its symbol with the name beneath and
    // no box; a plain shape keeps its box. So the box is the tell.
    // No title block, so the only boxes in the file are the node's own.
    const only = (deviceType: string) =>
      renderDiagramSvg({
        meta, edges: [], nodes: [device('n1', 0, 0, { deviceType, label: 'Note this' })],
        nodeStatus: () => 'healthy' as HealthStatus,
        linkStatus: () => 'healthy' as HealthStatus,
        includeTitleBlock: false, nodeStyle: 'glyph', now: new Date(0),
      });
    // A plain shape is drawn as a box the size of the node. A device glyph is
    // drawn as its symbol with the name beneath and no box at all — so the
    // node-sized box is the tell. (Not just any `<rect>`: the switch symbol
    // is itself drawn out of them.)
    const nodeBox = 'width="176" height="96"';
    expect(only('callout')).toContain(nodeBox);
    expect(only('access-switch')).not.toContain(nodeBox);
  });
});

describe('renderDiagramSvg', () => {
  it('draws every node, not just what a DOM scrape would find', () => {
    // The bug this replaced: React Flow lays nodes out as HTML divs, so
    // serialising its viewport produced a file with edges and no devices.
    const svg = render([device('n1', 0, 0), device('n2', 400, 0)], [link]);
    expect(svg).toContain('Device n1');
    expect(svg).toContain('Device n2');
    expect(svg).not.toContain('<div');
  });

  it('draws the link, its ports and its label', () => {
    const svg = render([device('n1', 0, 0), device('n2', 400, 0)], [link]);
    expect(svg).toContain('Gi1/0/1');
    expect(svg).toContain('Gi0/1');
    expect(svg).toContain('Uplink');
    // The arrow has to be referenced *and* defined. A reference to a marker
    // that is not in the file draws nothing, and it draws nothing silently.
    const ref = /marker-end="url\(#([^)]+)\)"/.exec(svg);
    expect(ref, 'no marker-end on the link').not.toBeNull();
    expect(svg).toContain(`<marker id="${ref![1]}"`);
  });

  it('draws what a link is into its stroke, as the canvas does', () => {
    const pair = [device('n1', 0, 0), device('n2', 400, 0)];
    const as = (over: Record<string, unknown>) => ({ ...link, data: { ...link.data, ...over } }) as TopoEdge;
    // A bundle: two thin lines side by side in one path, and its arrowhead
    // on a line of its own down the middle.
    const bundle = render(pair, [as({ linkKind: 'bundle' })]);
    expect(bundle).not.toContain('<mask');
    const [lines] = /<path data-kind="bundle"[^>]*>/.exec(bundle) ?? [''];
    expect((/ d="([^"]*)"/.exec(lines!)?.[1]!.match(/M/g) ?? []).length).toBe(2);
    expect(lines).not.toContain('marker-end');
    expect(bundle).toMatch(/marker-end="url\(#cv-cap-e1-end\)"/);
    // A tunnel dashed, a logical hop dotted, a transit circuit heavier.
    expect(render(pair, [as({ overlay: true })])).toContain('stroke-dasharray="6 4"');
    expect(render(pair, [as({ layer3: true })])).toContain('stroke-dasharray="1.5 3"');
    expect(render(pair, [as({ cableType: 'wan' })])).toMatch(/stroke-width="3\.25"/);
    // A plain cable is none of those.
    const plain = render(pair, [link]);
    expect(plain).not.toContain('data-kind="bundle"');
    expect(plain).not.toContain('stroke-dasharray');
  });

  it('paints the arrowhead in the link own colour', () => {
    // Markers used to be shared per status, and a marker in a shared defs
    // cannot see the colour of the path using it — every arrowhead stayed the
    // health colour however the link was painted.
    const painted = {
      ...link,
      data: { ...link.data, colorMode: 'fixed' as const, color: '#b76eff' },
    } as TopoEdge;
    const svg = render([device('n1', 0, 0), device('n2', 400, 0)], [painted]);
    const ref = /marker-end="url\(#([^)]+)\)"/.exec(svg);
    const marker = svg.slice(svg.indexOf(`<marker id="${ref![1]}"`));
    expect(marker.slice(0, 400).toLowerCase()).toContain('#b76eff');
  });

  it('draws the device glyph as real paths', () => {
    const svg = render([device('n1', 0, 0)]);
    // The icons are authored with stroke="currentColor", which no standalone
    // renderer resolves — they have to be tinted on the way out.
    expect(svg).not.toContain('currentColor');
    expect(svg).toContain('<path');
  });

  it('carries status as a glyph as well as a colour', () => {
    const down = render([device('n1', 0, 0)], [], 'down');
    expect(down).toContain('✕');
    expect(down).toContain(STATUS_COLOR_DARK.down);
    expect(down).toContain('Down');
  });

  it('sizes the canvas to the content, including nodes far off screen', () => {
    // A node at x=4000 is off screen at any zoom; the export still has to hold it.
    const svg = render([device('n1', 0, 0), device('n2', 4000, 2000)]);
    const [, w, h] = /width="(\d+)" height="(\d+)"/.exec(svg)!.map(Number);
    expect(w).toBeGreaterThan(4000);
    expect(h).toBeGreaterThan(2000);
  });

  it('shifts negative coordinates into view', () => {
    // React Flow allows negative positions; a viewBox starting at 0 would clip them.
    const svg = render([device('n1', -900, -500), device('n2', 0, 0)]);
    expect(svg).toContain('translate(948, 634)');
  });

  it('escapes text that would otherwise break the document', () => {
    const svg = render([device('n1', 0, 0, { label: 'Core & <edge> "A"' })]);
    expect(svg).toContain('Core &amp; &lt;edge&gt;');
    expect(svg).not.toContain('<edge>');
  });

  it('draws a link from a floating anchor point instead of the fixed side', () => {
    // n2 sits at x=400, 176x96 — the default left-middle anchor is (400, 48);
    // a floating anchor at the box's top-left corner is (400, 0) instead.
    const anchored: TopoEdge = {
      ...link,
      data: { ...link.data, pathType: 'straight', targetAnchor: { x: 0, y: 0 } },
    } as TopoEdge;
    const svg = render([device('n1', 0, 0), device('n2', 400, 0)], [anchored]);
    expect(svg).toContain('400,0');
    expect(svg).not.toContain('400,48');
  });

  it('leaves a shape from the side that faces the other device, not a fixed side', () => {
    // n1 is 176x96 at the origin; n2 is down and to the right, no further
    // across than down, so n1's bottom faces it. The old fixed right-hand
    // handle was (176,48) — a link that left sideways and then turned a
    // corner. A link on its own leaves the middle of the facing side.
    const diagonal: TopoEdge = { ...link, data: { ...link.data, pathType: 'straight' } } as TopoEdge;
    const svg = render([device('n1', 0, 0), device('n2', 400, 400)], [diagonal]);
    expect(svg).toContain('M88,96L488,400');
    expect(svg).not.toContain('176,48');
  });

  it('meets a glyph on the ring round it rather than on its box', () => {
    // Same two devices, drawn as glyphs: the icon is 46 wide at (65,4), and
    // the ring is 6 outside it — so its lowest point is (88, 4 + 46 + 6).
    const diagonal: TopoEdge = { ...link, data: { ...link.data, pathType: 'straight' } } as TopoEdge;
    const nodes = [device('n1', 0, 0), device('n2', 400, 400)];
    const asCard = render(nodes, [diagonal], 'healthy', 'card');
    const asGlyph = render(nodes, [diagonal], 'healthy', 'glyph');
    expect(asCard).toContain('M88,96');
    expect(asGlyph).toContain('M88,56');
  });

  it('gives two links between the same pair their own points and keeps them apart', () => {
    // Two cables, each on ports of its own: the same ports twice would be
    // one cable written twice, which is drawn as one line.
    const twin = (id: string, port: number): TopoEdge =>
      ({ ...link, id, data: { ...link.data, pathType: 'straight', sourcePortLabel: `Gi1/0/${port}`, targetPortLabel: `Gi0/${port}` } }) as TopoEdge;
    const svg = render([device('n1', 0, 0), device('n2', 0, 400)], [twin('a', 1), twin('b', 2)]);
    // Side by side on the facing sides, six either way of the middle — and
    // parallel, so they never touch.
    expect(svg).toContain('M82,96L82,400');
    expect(svg).toContain('M94,96L94,400');
  });

  it('lands a link labelled with a port on the ring, on the bearing of that port of the glyph', () => {
    // n1 is drawn as a 46-px icon at (65, 4) in its 176 × 96 box; an access
    // switch's tile spans 1.2..22.8 across and 7.2..16.8 down its 24-grid.
    // Port 3 of 4 on the bottom edge is at x = 65 + 46 * (1.2 + 21.6 * 2.5 / 4) / 24,
    // y = 4 + 46 * 16.8 / 24; the link meets the ring (radius 29 about the
    // icon's centre, (88, 27)) on the ray through that port.
    const straight: TopoEdge = { ...link, data: { ...link.data, pathType: 'straight', sourcePortLabel: 'Gi1/0/3' } } as TopoEdge;
    const nodes = [device('n1', 0, 0, { portCount: 4, portNaming: 'Gi1/0/{n}' }), device('n2', 0, 400)];
    const svg = render(nodes, [straight], 'healthy', 'glyph');
    // The link's own path: a 2-wide stroke with no fill, unlike the glyph's.
    const linkStart = (out: string) => /<path d="M ?(-?[\d.]+),(-?[\d.]+)[^"]*" fill="none" stroke="#[0-9a-f]{6}" stroke-width="2"/i.exec(out);
    const m = linkStart(svg);
    expect(m).not.toBeNull();
    const port = { x: 65 + 46 * (1.2 + 21.6 * 2.5 / 4) / 24, y: 4 + 46 * 16.8 / 24 };
    const reach = 29 / Math.hypot(port.x - 88, port.y - 27);
    expect(Number(m![1])).toBeCloseTo(88 + (port.x - 88) * reach, 0);
    expect(Number(m![2])).toBeCloseTo(27 + (port.y - 27) * reach, 0);
    expect(Math.hypot(Number(m![1]) - 88, Number(m![2]) - 27)).toBeCloseTo(29, 0);
    // A label naming no port it has falls back to the middle of the facing side.
    const plain: TopoEdge = { ...link, data: { ...link.data, pathType: 'straight', sourcePortLabel: 'Po1' } } as TopoEdge;
    const back = render(nodes, [plain], 'healthy', 'glyph');
    const b = linkStart(back);
    expect(Number(b![1])).toBeCloseTo(88, 0);
  });

  it('a hand-placed anchor still wins over the bearing', () => {
    const pinned: TopoEdge = {
      ...link,
      data: { ...link.data, pathType: 'straight', sourceAnchor: { x: 0, y: 0 } },
    } as TopoEdge;
    const svg = render([device('n1', 0, 0), device('n2', 400, 400)], [pinned]);
    // The top-left corner the anchor names, not the bearing's (136,96).
    expect(svg).toContain('M0,0');
  });

  it('keeps port labels clear of the link label on a short link', () => {
    // Two devices stacked with a small gap: placing the port label a fraction
    // along the line put it under the link label, which is drawn after and
    // opaque, so the port name vanished from the export.
    const short: TopoEdge = {
      ...link, sourceHandle: 'b', targetHandle: 't',
      data: { ...link.data, label: 'Primary ISP' },
    } as TopoEdge;
    const svg = render([device('n1', 0, 0), device('n2', 0, 150)], [short]);
    // Each label's own area, from where its text is written: the port's
    // name in the mono face at 10, the link's label at 11 with its dot.
    const port = /<text x="([\d.-]+)" y="([\d.-]+)"[^>]*>Gi1\/0\/1<\/text>/.exec(svg)!;
    const centre = /<text x="([\d.-]+)" y="([\d.-]+)"[^>]*>Primary ISP<\/text>/.exec(svg)!;
    const portW = 'Gi1/0/1'.length * 5.6 + 10;
    const centreW = 'Primary ISP'.length * 6.2 + 24;
    const apartAcross = Math.abs(Number(port[1]) - (Number(centre[1]) - 6)) >= (portW + centreW) / 2;
    const apartDown = Math.abs(Number(port[2]) - Number(centre[2])) >= 15;
    expect(apartAcross || apartDown).toBe(true);
    expect(svg).toContain('Gi1/0/1');
  });

  it('renders a note node with its own colours', () => {
    const note = {
      id: 'x', type: 'note', position: { x: 0, y: 0 }, width: 200, height: 120,
      data: {
        title: 'Rollback', body: '- [ ] Restore config\n- [x] Confirm', variant: 'change',
        fontSize: 12, textColor: '#f0e6d2', background: '#2a1f10', borderColor: '#8a6a2a',
        locked: false,
      },
    } as unknown as TopoNode;
    const svg = render([note]);
    expect(svg).toContain('Rollback');
    expect(svg).toContain('Restore config');
    expect(svg).toContain('#2a1f10');
  });

  it('produces a parsable document with no unclosed tags', () => {
    const svg = render([device('n1', 0, 0), device('n2', 400, 100)], [link]);
    const opens = (svg.match(/<g[ >]/g) ?? []).length;
    const closes = (svg.match(/<\/g>/g) ?? []).length;
    expect(opens).toBe(closes);
    expect(svg.trimEnd().endsWith('</svg>')).toBe(true);
  });

  it('still produces a document with nothing drawn', () => {
    const svg = render([]);
    expect(svg).toContain('Branch cutover');
    expect(svg).toContain('</svg>');
  });
});

describe('the glyph presentation', () => {
  it('draws no box, but still the glyph, the name and the status', () => {
    // The canvas draws these as a symbol with its name beneath and no border.
    // An export that kept the card would be a different diagram.
    const svg = render([device('n1', 0, 0)], [], 'healthy', 'glyph');
    expect(svg).toContain('Device n1');
    expect(svg).toContain('10.0.0.1');
    expect(svg).toContain('Up');
    expect(svg).toContain('<path');
    // No node body box. Counting <rect> would not show this — the chassis
    // glyph is drawn from rects too — so look for the box at the node's own
    // geometry, which is what the card draws and the glyph does not.
    expect(svg).not.toMatch(/<rect x="0" y="0" width="176" height="96"/);
  });

  it('still draws the annotation shapes as shapes', () => {
    // A rectangle drawn as a glyph is not a rectangle.
    const svg = render([device('s1', 0, 0, { deviceType: 'rectangle' })], [], 'healthy', 'glyph');
    expect(svg).toMatch(/<rect[^>]*rx="8"/);
  });

  it('keeps the card presentation available', () => {
    const svg = render([device('n1', 0, 0)], [], 'healthy', 'card');
    expect(svg).toMatch(/<rect x="0" y="0" width="176" height="96"/);
  });
});

describe('fit', () => {
  it('leaves text that fits alone', () => {
    expect(fit('core-sw-01', 200, 12)).toBe('core-sw-01');
  });

  it('truncates text that would run past the node', () => {
    const out = fit('a-very-long-hostname-that-will-not-fit', 60, 12);
    expect(out.endsWith('…')).toBe(true);
    expect(out.length).toBeLessThan(12);
  });
});

describe('the ground the sheet is printed on', () => {
  const nodes = [
    {
      id: 'n1', type: 'device', position: { x: 0, y: 0 }, width: 176, height: 96,
      data: {
        label: 'CORE-SW', deviceType: 'core-switch', tags: [],
        addresses: [{ id: 'a', label: 'Mgmt', address: '10.0.0.1', isPrimary: true }],
        locked: false, maintenance: false, showDetails: true,
      },
    },
  ] as unknown as Parameters<typeof renderDiagramSvg>[0]['nodes'];

  const sheet = (ground?: 'dark' | 'light') =>
    renderDiagramSvg({
      meta, nodes, edges: [], nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: true, now: new Date(0), ground,
    });

  it('prints on white when the diagram is drawn on white', () => {
    // A diagram prepared for a document used to come out as a black rectangle
    // in the middle of a white page.
    expect(sheet('light')).toContain('fill="#ffffff"');
    expect(sheet('light')).not.toContain('fill="#0b0e12"');
  });

  it('still prints dark when that is what is on screen', () => {
    expect(sheet('dark')).toContain('fill="#0b0e12"');
  });

  it('stays dark for a caller that has not said', () => {
    // Every existing caller and test predates the option.
    expect(sheet()).toContain('fill="#0b0e12"');
  });

  it('uses the colours chosen for that ground, not the other one', () => {
    const light = sheet('light');
    const dark = sheet('dark');
    // Healthy has one value on white and another on black; each sheet
    // carries its own and not the other's.
    expect(light).toContain(STATUS_COLOR_LIGHT.healthy);
    expect(light).not.toContain(STATUS_COLOR_DARK.healthy);
    expect(dark).toContain(STATUS_COLOR_DARK.healthy);
  });

  it('writes text in ink that reads on the paper', () => {
    expect(sheet('light')).toContain('fill="#0d1722"');
    expect(sheet('dark')).toContain('fill="#e6f7ee"');
  });
});

describe('sections in the export', () => {
  const zone = {
    id: 'z1', type: 'device', position: { x: -40, y: -40 }, width: 400, height: 300,
    data: { label: 'DMZ', deviceType: 'zone', tags: [], addresses: [],
      locked: false, maintenance: false, showDetails: true },
  } as unknown as Parameters<typeof renderDiagramSvg>[0]['nodes'][number];

  const dev = {
    id: 'n1', type: 'device', position: { x: 60, y: 60 }, width: 176, height: 96,
    data: { label: 'FW-1', deviceType: 'firewall', tags: [], addresses: [],
      locked: false, maintenance: false, showDetails: true },
  } as unknown as Parameters<typeof renderDiagramSvg>[0]['nodes'][number];

  it('never puts colour alpha in a hex literal', () => {
    // SVG 1.1 has no alpha in a colour, and a renderer that meets an
    // eight-digit hex falls back to black — which drew the section as a solid
    // slab over everything standing in it.
    const svg = renderDiagramSvg({
      meta, nodes: [zone, dev], edges: [], nodeStatus: () => 'unknown',
      linkStatus: () => 'unknown', includeTitleBlock: false, now: new Date(0),
    });
    expect(svg).not.toMatch(/#[0-9a-fA-F]{8}\b/);
    expect(svg).toContain('fill-opacity');
  });

  it('gives a section its name and no health of its own', () => {
    // A section is an area. Nothing probes it, and a badge on it would be
    // reporting on nothing.
    const svg = renderDiagramSvg({
      meta, nodes: [zone], edges: [], nodeStatus: () => 'unknown',
      linkStatus: () => 'unknown', includeTitleBlock: false, now: new Date(0),
    });
    expect(svg).toContain('DMZ');
    expect(svg).not.toContain('Unknown');
    expect(svg).not.toContain('Not checked');
  });

  it('draws a section behind what stands in it', () => {
    // Drawn in document order, so a section after its contents covers them
    // and the sheet is a set of empty boxes.
    const svg = renderDiagramSvg({
      meta, nodes: [dev, zone], edges: [], nodeStatus: () => 'unknown',
      linkStatus: () => 'unknown', includeTitleBlock: false, now: new Date(0),
    });
    expect(svg).toContain('DMZ');
    expect(svg).toContain('FW-1');
    expect(svg.indexOf('DMZ')).toBeLessThan(svg.indexOf('FW-1'));
  });

  it('draws a shape at the back of the stack under the links, and one brought forward over them', () => {
    const shape = (id: string, label: string) => ({
      id, type: 'device', position: { x: -40, y: -40 }, width: 600, height: 300,
      data: { label, deviceType: 'rounded', tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
    }) as unknown as typeof dev;
    const far = { ...dev, id: 'far', position: { x: 400, y: 0 }, data: { ...dev.data, label: 'SW-9' } } as typeof dev;
    const link = {
      id: 'e', source: dev.id, target: 'far',
      data: { sourcePortLabel: '', targetPortLabel: '', label: 'UPLINK-77', pathType: 'straight', direction: 'none', width: 2, color: '#2fbf6b', enabled: true, maintenance: false, healthRule: { type: 'manual' } },
    } as unknown as Parameters<typeof renderDiagramSvg>[0]['edges'][number];
    const svg = renderDiagramSvg({
      meta, nodes: [shape('back', 'BACK-BOX'), dev, far, shape('front', 'FRONT-BOX')], edges: [link], nodeStatus: () => 'unknown',
      linkStatus: () => 'unknown', includeTitleBlock: false, now: new Date(0),
    });
    const at = (text: string) => svg.indexOf(text);
    expect(at('BACK-BOX')).toBeGreaterThan(-1);
    expect(at('BACK-BOX')).toBeLessThan(at('UPLINK-77'));
    expect(at('UPLINK-77')).toBeLessThan(at('FW-1'));
    expect(at('FW-1')).toBeLessThan(at('FRONT-BOX'));
  });

  it('writes a name in ink that reads on the filled shape it stands on, and a shape\'s own text on its own fill', () => {
    const dark = {
      id: 'dark', type: 'device', position: { x: -40, y: -40 }, width: 400, height: 300,
      data: { label: 'DARK-BOX', deviceType: 'rounded', tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, style: { background: '#101820' } },
    } as unknown as typeof dev;
    const off = { ...dev, id: 'off', position: { x: 900, y: 0 }, data: { ...dev.data, label: 'OFF-BOX-1' } } as typeof dev;
    const svg = renderDiagramSvg({
      meta, nodes: [dark, dev, off], edges: [], nodeStatus: () => 'unknown',
      linkStatus: () => 'unknown', includeTitleBlock: false, now: new Date(0),
    });
    const fillOf = (text: string) => new RegExp(`<text[^>]* fill="([^"]+)"[^>]*>${text}<`).exec(svg)?.[1];
    // Light ink on the dark box, for the device on it and for the box's own name…
    expect(fillOf('FW-1')).toBe('#f2f5f8');
    expect(fillOf('DARK-BOX')).toBe('#f2f5f8');
    // …and the sheet's own ink for a device standing on the bare page.
    expect(fillOf('OFF-BOX-1')).not.toBe('#f2f5f8');
    expect(fillOf('OFF-BOX-1')).toBeTruthy();
  });
});

describe('putting the diagram on a sheet', () => {
  const nodes = [
    {
      id: 'n1', type: 'device', position: { x: 0, y: 0 }, width: 176, height: 96,
      data: { label: 'CORE-SW', deviceType: 'core-switch', tags: [], addresses: [],
        locked: false, maintenance: false, showDetails: true },
    },
  ] as unknown as Parameters<typeof renderDiagramSvg>[0]['nodes'];

  const render = (page?: { width: number; height: number }) =>
    renderDiagramSvg({
      meta, nodes, edges: [], nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: false, now: new Date(0), page,
    });

  it('is sized to the diagram when no sheet is asked for', () => {
    // The right default for the screen: nobody wants a screenshot with
    // margins round it.
    const svg = render();
    expect(svg).not.toContain('width="1123"');
  });

  it('takes the sheet dimensions when one is', () => {
    const svg = render({ width: 1123, height: 794 });
    expect(svg).toContain('width="1123"');
    expect(svg).toContain('height="794"');
  });

  it('scales and centres the whole drawing rather than each part', () => {
    // One transform round everything, so nothing inside has to know it is on
    // paper — and the geometry stays exactly what it was.
    const svg = render({ width: 1123, height: 794 });
    expect(svg).toMatch(/<g transform="translate\([\d.]+, [\d.]+\) scale\([\d.]+\)">/);
  });

  it('paints the whole sheet, not just the drawing', () => {
    // Otherwise the diagram sits on a transparent page, which prints as
    // whatever the printer feels like.
    const svg = render({ width: 1123, height: 794 });
    expect(svg).toContain('<rect width="100%" height="100%"');
  });

  it('does not enlarge a small diagram to fill the page', () => {
    const svg = render({ width: 1123, height: 794 });
    const scale = Number(/scale\(([\d.]+)\)/.exec(svg)![1]);
    expect(scale).toBe(1);
  });
});

describe('rendering exactly the on-screen page', () => {
  const nodes = [
    {
      id: 'n1', type: 'device', position: { x: 300, y: 200 }, width: 176, height: 96,
      data: { label: 'CORE-SW', deviceType: 'core-switch', tags: [], addresses: [],
        locked: false, maintenance: false, showDetails: true },
    },
  ] as unknown as Parameters<typeof renderDiagramSvg>[0]['nodes'];

  const sheetRect = { x: 0, y: 0, w: 2340, h: 1224 };
  const render = () =>
    renderDiagramSvg({
      meta, nodes, edges: [], nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: false, now: new Date(0), sheetRect,
    });

  it('is the sheet, not a shrink-wrap of the content', () => {
    // The page grew on screen; the file is that page, so what you see is
    // what whoever receives the file sees.
    const svg = render();
    expect(svg).toContain('width="2340"');
    expect(svg).toContain('height="1224"');
  });

  it('keeps the device where it sits on the sheet', () => {
    // One node at 300,200 on a sheet anchored at 0,0: shrink-wrapping would
    // slide it to the margin and every export would recompose the layout.
    const svg = render();
    const m = /<g transform="translate\((-?[\d.]+), (-?[\d.]+)\)">/.exec(svg)!;
    expect(Number(m[1])).toBeCloseTo(0);
  });

  it('carries no selection chrome and no minimap', () => {
    const svg = render();
    expect(svg).not.toContain('cv-minimap');
    expect(svg).not.toContain('is-selected');
    expect(svg).not.toContain('cv-guide');
  });
});

describe('multi-sheet tiling clips each sheet', () => {
  const base = {
    meta: { id: 'p', name: 'Net', customer: '', site: '', ticket: '', engineer: '', createdAt: 0, updatedAt: 0, archived: false },
    nodes: [
      { id: 'left', type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label: 'LEFT', deviceType: 'router', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } },
      { id: 'right', type: 'device', position: { x: 1400, y: 0 }, width: 76, height: 76, data: { label: 'RIGHT', deviceType: 'router', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } },
    ],
    edges: [],
    nodeStatus: () => 'healthy' as const,
    linkStatus: () => 'healthy' as const,
    includeTitleBlock: false,
    now: new Date(0),
  };

  it('a tile carries a clip-path and both sheets render', () => {
    const left = renderDiagramSvg({ ...base, page: { width: 800, height: 600 }, tile: { x: -20, y: -20, w: 728, h: 528 } } as never);
    const right = renderDiagramSvg({ ...base, page: { width: 800, height: 600 }, tile: { x: 708, y: -20, w: 728, h: 528 } } as never);
    expect(left).toContain('clip-path=');
    expect(right).toContain('clip-path=');
    // Both are valid single-sheet SVGs placed on the page.
    expect(left).toContain('<svg');
    expect(right).toContain('<svg');
    // The two tiles use different clip ids (different origins).
    const idOf = (svg: string) => /clipPath id="([^"]+)"/.exec(svg)![1];
    expect(idOf(left)).not.toBe(idOf(right));
  });
});

describe('the export hops and stacks as the canvas does', () => {
  const curve = (id: string, source: string, target: string, sourceHandle: string, targetHandle: string) =>
    ({
      ...link, id, source, target, sourceHandle, targetHandle,
      data: { ...link.data, pathType: 'bezier', label: '', sourcePortLabel: '', targetPortLabel: '' },
    }) as TopoEdge;
  // One link down the middle, one across it: two bezier links that cross.
  const nodes = [device('n1', 400, 0), device('n2', 400, 500), device('n3', 0, 250), device('n4', 800, 250)];
  const edges = [curve('v', 'n1', 'n2', 'b', 't'), curve('h', 'n3', 'n4', 'r', 'l')];
  const hopped = (svg: string) => (svg.match(/<path d="[^"]*A\d[^"]*"/g) ?? []).length;

  it('a bezier link hops where it crosses another, once', () => {
    expect(hopped(render(nodes, edges))).toBe(1);
  });

  it('draws no hop when line jumps are off for the page', () => {
    const svg = renderDiagramSvg({
      meta, nodes, edges, nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: true, nodeStyle: 'card', lineJumps: false, now: new Date(0),
    });
    expect(hopped(svg)).toBe(0);
  });

  it('draws a stack or an HA device stacked, and a single switch plain', () => {
    for (const style of ['glyph', 'card'] as const) {
      const svg = render(
        [device('s', 0, 0, { stackKind: 'StackWise' }), device('h', 300, 0, { deviceType: 'firewall', ha: true }), device('one', 600, 0)],
        [], 'healthy', style,
      );
      expect((svg.match(/data-stacked/g) ?? []).length, style).toBe(2);
    }
  });
});

describe('a logical boundary in the export', () => {
  it('leads with its chip and draws its own dash', () => {
    const vlan = device('z', 0, 0, { deviceType: 'zone', label: 'Users', boundaryKind: 'vlan', boundaryId: '20' });
    const svg = render([vlan]);
    expect(svg).toContain('VLAN 20  Users');
    expect(svg).toContain('stroke-dasharray="6 4"');
    const area = render([device('a', 0, 0, { deviceType: 'zone', label: 'Core', boundaryKind: 'ospf-area', boundaryId: '0' })]);
    expect(area).toContain('Area 0  Core');
    expect(area).toContain('stroke-dasharray="4 2 4 6"');
  });
});

describe('a cable type in the export', () => {
  it('tags the link, with or without a label of its own', () => {
    const nodes = [device('n1', 0, 0), device('n2', 400, 0)];
    const tagged = { ...link, data: { ...link.data, cableType: 'fiber-sm' } } as TopoEdge;
    expect(render(nodes, [tagged])).toContain('SMF · Uplink');
    const bare = { ...link, data: { ...link.data, label: '', cableType: 'copper' } } as TopoEdge;
    expect(render(nodes, [bare])).toMatch(/<text[^>]*>[^<]*Cu<\/text>/);
  });
});

describe('a link routed round devices in the export', () => {
  it('draws the same route the canvas does, clear of the device in the way', () => {
    const top = device('top', 0, 0);
    const bottom = device('bottom', 0, 500);
    const wall = device('wall', -60, 230);
    const around = { ...link, source: 'top', target: 'bottom', sourceHandle: 'b', targetHandle: 't',
      data: { ...link.data, label: '', pathType: 'avoid' } } as TopoEdge;
    const svg = render([top, bottom, wall], [around]);
    const d = /<path d="(M[^"]*)" fill="none"/.exec(svg)?.[1] ?? '';
    expect(d).toContain('Q');
    const pts = [...d.matchAll(/[ML](-?[\d.]+),(-?[\d.]+)/g)].map((m) => ({ x: +m[1]!, y: +m[2]! }));
    const box = { x: -60, y: 230, w: 176, h: 96 };
    const cuts = pts.slice(1).some((b, i) => {
      const a = pts[i]!;
      return Math.max(a.x, b.x) > box.x && Math.min(a.x, b.x) < box.x + box.w && Math.max(a.y, b.y) > box.y && Math.min(a.y, b.y) < box.y + box.h;
    });
    expect(cuts).toBe(false);
  });
});

describe('every arrowhead and line style in the export', () => {
  const caps = ['none', 'arrow', 'open-arrow', 'circle', 'square', 'diamond'] as const;
  const styles = { solid: null, dashed: '10 6', dotted: '2 5', 'dash-dot': '12 5 2 5' } as const;
  const nodes = [device('n1', 0, 0), device('n2', 400, 0)];

  it('draws each cap at each end', () => {
    for (const start of caps) {
      for (const end of caps) {
        const svg = render(nodes, [{ ...link, data: { ...link.data, startCap: start, endCap: end } } as TopoEdge]);
        expect(svg.includes('marker-start='), `start ${start}`).toBe(start !== 'none');
        expect(svg.includes('marker-end='), `end ${end}`).toBe(end !== 'none');
      }
    }
  });

  it('draws each line style', () => {
    for (const [style, dash] of Object.entries(styles)) {
      const svg = render(nodes, [{ ...link, data: { ...link.data, lineStyle: style } } as TopoEdge]);
      const path = /<path d="M[^"]*" fill="none"[^>]*>/.exec(svg)?.[0] ?? '';
      if (dash) expect(path, style).toContain(`stroke-dasharray="${dash}"`);
      else expect(path, style).not.toContain('stroke-dasharray');
    }
  });
});

describe('styled labels in the export', () => {
  it('writes a device name and a link label as they are styled', () => {
    const styled = device('n1', 0, 0, { labelStyle: { bold: true, italic: true, size: 18, color: '#aa0000', background: '#ffee88', align: 'left' } });
    const plain = device('n2', 400, 0);
    const edge = { ...link, data: { ...link.data, label: 'Uplink', labelStyle: { italic: true, color: '#0000aa', background: '#ddeeff' }, portLabelStyle: { bold: true } } } as TopoEdge;
    for (const style of ['glyph', 'card'] as const) {
      const svg = render([styled, plain], [edge], 'healthy', style);
      const name = new RegExp('<text[^>]*fill="#aa0000"[^>]*font-size="18"[^>]*font-weight="700"[^>]*font-style="italic"[^>]*>Device n1</text>');
      expect(svg, style).toMatch(name);
      expect(svg, style).toContain('fill="#ffee88"');
      expect(svg, style).toMatch(/<text[^>]*fill="#0000aa"[^>]*font-style="italic"[^>]*>[^<]*Uplink<\/text>/);
      expect(svg, style).toContain('fill="#ddeeff"');
      expect(svg, style).toMatch(/<text[^>]*font-weight="700"[^>]*font-family="ui-monospace[^>]*>Gi1\/0\/1<\/text>/);
      // The unstyled device keeps its defaults.
      expect(svg, style).toMatch(/<text[^>]*font-size="12" font-weight="600"[^>]*>Device n2<\/text>/);
    }
  });

  it('writes a chosen face, once, on a name, a port label and a note, and keeps the size a shape was given', () => {
    const styled = { ...device('n1', 0, 0, { labelStyle: { font: 'serif', size: 20 } }), width: 240, height: 120 } as TopoNode;
    const plain = device('n2', 400, 0);
    const edge = { ...link, data: { ...link.data, portLabelStyle: { font: 'sans' } } } as TopoEdge;
    const memo = { id: 'm', type: 'note', position: { x: 0, y: 300 }, width: 300, height: 120, data: { title: 'Window', body: 'Saturday', variant: 'plain', fontSize: 16, font: 'mono', locked: false } } as TopoNode;
    for (const style of ['glyph', 'card'] as const) {
      const svg = render([styled, plain, memo], [edge], 'healthy', style);
      expect(svg, style).toMatch(/<text[^>]*font-size="20"[^>]*font-family="'Times New Roman', 'Liberation Serif', Times, serif"[^>]*>Device n1<\/text>/);
      // A port label in a chosen face is not also given the monospace one.
      const port = svg.match(/<text[^>]*>Gi1\/0\/1<\/text>/)![0];
      expect(port.match(/font-family=/g), port).toHaveLength(1);
      expect(port).toContain("font-family=\"Arial, 'Liberation Sans', Helvetica, sans-serif\"");
      expect(svg, style).toMatch(/<text[^>]*font-size="16" font-family="Consolas, 'Liberation Mono', 'Courier New', monospace"[^>]*>Saturday<\/text>/);
      expect(svg, style).toContain('<rect x="0" y="300" width="300" height="120"');
      // The device without a face keeps the drawing's own.
      const n2 = svg.match(/<text[^>]*>Device n2<\/text>/)![0];
      expect(n2, style).toContain('font-size="12" font-weight="600"');
      expect(n2, style).not.toContain('font-family');
    }
    const card = render([styled], [], 'healthy', 'card');
    expect(card).toMatch(/<rect x="0" y="0" width="240" height="120"/);
  });

  it('left-aligns a styled name in the glyph export against the edge of its text box', () => {
    const svg = render([device('n1', 0, 0, { labelStyle: { align: 'left' } })], [], 'healthy', 'glyph');
    expect(svg).toMatch(/<text[^>]*text-anchor="start"[^>]*>Device n1<\/text>/);
  });
});

describe('a text box in the export', () => {
  it('keeps its line breaks, each line its own row', () => {
    const box = device('t', 0, 0, { deviceType: 'text', label: 'First line\nSecond line\nThird', labelStyle: { italic: true } });
    const svg = render([box], [], 'healthy', 'card');
    const rows = [...svg.matchAll(/<text x="[^"]*" y="([^"]*)"[^>]*font-style="italic"[^>]*>([^<]*)<\/text>/g)];
    expect(rows.map((r) => r[2])).toEqual(['First line', 'Second line', 'Third']);
    const ys = rows.map((r) => Number(r[1]));
    expect(ys[1]! - ys[0]!).toBeGreaterThan(10);
    expect(ys[2]! - ys[1]!).toBe(ys[1]! - ys[0]!);
  });

  it('is written whole, broken where its box ends, at its left, in every look and way of drawing', () => {
    const said = 'Cutover on Saturday, starting with the access switches of the west wing';
    for (const deviceType of ['text', 'callout']) {
      const box = { ...device('t', 0, 0, { deviceType, label: said }), width: 140, height: 44 };
      for (const theme of ['standard', 'blueprint-classic'] as const) {
        for (const nodeStyle of ['glyph', 'card'] as const) {
          const svg = renderDiagramSvg({ meta, nodes: [box], edges: [], nodeStatus: () => 'unknown', linkStatus: () => 'unknown', includeTitleBlock: false, nodeStyle, theme, now: new Date(0) });
          const rows = [...svg.matchAll(/<text x="([^"]*)" y="[^"]*" text-anchor="start"[^>]*>([^<]*)<\/text>/g)].map((r) => ({ x: Number(r[1]), text: r[2]! }));
          const what = `${deviceType} ${theme} ${nodeStyle}`;
          expect(rows.map((r) => r.text).join(' ').toLowerCase(), what).toBe(said.toLowerCase());
          expect(rows.length, what).toBeGreaterThan(3);
          expect(svg, what).not.toContain('…');
          expect(new Set(rows.map((r) => r.x)).size, what).toBe(1);
        }
      }
    }
  });
});


describe('freehand ink in the export', () => {
  it('is drawn over the diagram, and only what was passed in', () => {
    const ink = [{ id: 's1', points: [0, 0, 40, 10], color: '#4ea8f0', width: 3 }];
    const withInk = renderDiagramSvg({
      meta, nodes: [device('n1', 0, 0)], edges: [], nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: false, ink, now: new Date(0),
    });
    expect(withInk).toContain('<path d="M0,0L40,10" fill="none" stroke="#4ea8f0" stroke-width="3"');
    expect(withInk.indexOf('stroke="#4ea8f0"')).toBeGreaterThan(withInk.indexOf('Device n1'));
    expect(render([device('n1', 0, 0)])).not.toContain('stroke="#4ea8f0"');
  });
});

describe('the title block of a narrow drawing', () => {
  it('keeps the subtitle clear of the status legend', () => {
    const long = { ...meta, customer: 'Example Customer Group', site: 'Headquarters Building North', ticket: 'CHG-004211', engineer: 'Sam Example' };
    const svg = renderDiagramSvg({
      meta: long, nodes: [device('n1', 0, 0)], edges: [],
      nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: true, now: new Date(0),
    });
    const width = Number(/<svg[^>]*\swidth="(\d+)"/.exec(svg)![1]);
    const legendStart = width - 520 - 6;
    const subtitle = /<text x="18" y="52"[^>]*font-size="12">([^<]*)<\/text>/.exec(svg)![1]!;
    // The same width estimate `fit` uses: 0.55em a character.
    expect(18 + subtitle.length * 12 * 0.55).toBeLessThanOrEqual(legendStart);
  });
});

// An export is the page as the canvas draws it. These are the places it was
// not: text cut short where the canvas wraps it, and link labels drawn as
// boxes under the drawing where the canvas writes them over it.
describe('text in the export is whole, as the canvas writes it', () => {
  /** Every run of text the document holds, without its markup. */
  const texts = (svg: string) => [...svg.matchAll(/<(?:text|tspan)[^>]*>([^<]*)<\/(?:text|tspan)>/g)].map((m) => m[1]!);
  const note = (over: Record<string, unknown>, w = 300, h = 230): TopoNode =>
    ({ id: 'note', type: 'note', position: { x: 0, y: 0 }, width: w, height: h, data: { title: 'Core', body: '', variant: 'plain', fontSize: 12, locked: false, ...over } }) as unknown as TopoNode;

  it('wraps a note\'s long line onto the next, and cuts nothing', () => {
    const svg = render([note({ body: 'The same list is redistributed into the campus routing protocols at the core and nowhere else\nStatic kept as a fallback for the summary' })]);
    const all = texts(svg).join(' ');
    expect(all).not.toContain('…');
    expect(all).toContain('nowhere else');
    expect(all).toContain('for the summary');
    // On more lines than the two that were typed, each inside the note.
    const lines = [...svg.matchAll(/<text x="([\d.]+)" y="([\d.]+)"[^>]*font-size="12"[^>]*>([^<]*)<\/text>/g)].filter((m) => /list|campus|nowhere|Static|summary/.test(m[3]!));
    expect(lines.length).toBeGreaterThan(2);
    for (const m of lines) expect(m[3]!.length * 12 * 0.5).toBeLessThan(300 - 22 + 12);
    const ys = lines.map((m) => Number(m[2]));
    expect([...ys].sort((a, b) => a - b)).toEqual(ys);
    expect(Math.max(...ys)).toBeLessThan(230);
  });

  it('holds a full line to the note\'s width whatever face the file is opened with', () => {
    // The widths are the window's own face. Opened where the sans face is
    // a wider one, a full line ran past the note's edge: each is given the
    // length it was measured at, which a viewer keeps it to.
    const svg = render([note({ body: 'The same list is redistributed into the campus routing protocols at the core and nowhere else' })]);
    const full = [...svg.matchAll(/<text x="[\d.]+" y="[\d.]+"[^>]*textLength="([\d.]+)" lengthAdjust="spacingAndGlyphs"[^>]*>([^<]*)<\/text>/g)];
    expect(full.length).toBeGreaterThan(0);
    for (const m of full) expect(Number(m[1])).toBeLessThanOrEqual(300 - 22);
    // A short line is left to the face it is drawn in.
    expect(/<text[^>]*>Core<\/text>/.exec(svg)![0]).not.toContain('textLength');
  });

  it('hangs a bullet\'s further lines beside its text, under the first', () => {
    const svg = render([note({ body: '- Exact matches into the firewall and into the core, and nothing new is advertised until a line is added on both sides' })]);
    const lines = [...svg.matchAll(/<text x="([\d.]+)" y="([\d.]+)"[^>]*>([^<]*)<\/text>/g)].filter((m) => /Exact|advertised|both sides|nothing new/.test(m[3]!));
    expect(lines.length).toBeGreaterThan(1);
    expect(lines[0]![3]!.startsWith('• ')).toBe(true);
    expect(Number(lines[1]![1])).toBeGreaterThan(Number(lines[0]![1]));
    expect(texts(svg).join(' ')).toContain('both sides');
  });

  it('says there is more where a note is too small for its text', () => {
    const svg = render([note({ title: '', body: Array.from({ length: 12 }, (_, i) => `Line number ${i + 1}`).join('\n') }, 200, 80)]);
    const drawn = texts(svg).filter((t) => /Line number/.test(t));
    expect(drawn.length).toBeLessThan(12);
    expect(drawn.at(-1)!.endsWith('…')).toBe(true);
    // And nothing is written below the note's own box.
    const ys = [...svg.matchAll(/<text x="[\d.]+" y="([\d.]+)"[^>]*>Line number[^<]*<\/text>/g)].map((m) => Number(m[1]));
    expect(Math.max(...ys)).toBeLessThan(80);
  });

  it('gives a device\'s name the halo it has on the canvas, so a line that runs through it is cut behind the letters', () => {
    const svg = render([device('n1', 0, 0)], [], 'healthy', 'glyph');
    const name = /<text[^>]*>Device n1<\/text>/.exec(svg)![0];
    expect(name).toMatch(/paint-order="stroke"/);
    // A name given a background of its own stands on that instead.
    const boxed = render([device('n1', 0, 0, { labelStyle: { background: '#ffee88' } })], [], 'healthy', 'glyph');
    expect(/<text[^>]*>Device n1<\/text>/.exec(boxed)![0]).not.toMatch(/paint-order/);
  });

  it('writes a long device name on two lines, with the address under the last', () => {
    const long = device('n1', 0, 0, { label: 'EXAMPLE-DC-9600-CORE-R2 (AS 65100)' });
    const svg = render([long], [], 'healthy', 'glyph');
    const all = texts(svg);
    expect(all.join(' ')).not.toContain('…');
    const name = [...svg.matchAll(/<text x="([\d.]+)" y="([\d.]+)"[^>]*font-weight="600"[^>]*>([^<]*)<\/text>/g)].filter((m) => /EXAMPLE|65100/.test(m[3]!));
    expect(name.map((m) => m[3])).toEqual(['EXAMPLE-DC-9600-CORE-R2 (AS', '65100)']);
    expect(Number(name[1]![2])).toBeGreaterThan(Number(name[0]![2]));
    const address = /<text x="[\d.]+" y="([\d.]+)"[^>]*>10\.0\.0\.1<\/text>/.exec(svg)!;
    expect(Number(address[1])).toBeGreaterThan(Number(name[1]![2]));
    // A name that fits is one line, where it was.
    const short = render([device('n1', 0, 0)], [], 'healthy', 'glyph');
    expect([...short.matchAll(/>Device n1</g)]).toHaveLength(1);
  });
});

describe('a link\'s label in the export is the canvas\'s', () => {
  const pair = [device('n1', 0, 0), device('n2', 400, 0)];

  it('is text with a halo in the page\'s colour, and no box', () => {
    const svg = render(pair, [link]);
    const label = /<text[^>]*>[^<]*Uplink<\/text>/.exec(svg)![0];
    expect(label).toMatch(/paint-order="stroke"/);
    expect(label).toMatch(/stroke="#[0-9a-f]{6}"/);
    // The 18-high box the label used to be written in is gone.
    expect(svg).not.toMatch(/<rect[^>]*height="18" rx="4"/);
    // Its status dot is still before it.
    expect(svg).toMatch(/<circle[^>]*r="3"[^>]*\/><text[^>]*>[^<]*Uplink<\/text>/);
  });

  it('keeps the background a label was given', () => {
    const filled = { ...link, data: { ...link.data, labelStyle: { background: '#ddeeff' } } } as TopoEdge;
    expect(render(pair, [filled])).toMatch(/<rect[^>]*fill="#ddeeff"[^>]*\/>(<circle[^>]*\/>)?<text[^>]*>[^<]*Uplink<\/text>/);
  });

  it('is written over every link\'s line and under the devices and notes, where the canvas has it', () => {
    // A note lying across the middle of the link, where its label is: on
    // the canvas the note covers the label, and so it does here.
    const across = { id: 'note', type: 'note', position: { x: 180, y: 0 }, width: 220, height: 96, data: { title: 'Across', body: '', variant: 'plain', fontSize: 12, locked: false } } as unknown as TopoNode;
    const other = { ...link, id: 'e2', data: { ...link.data, label: 'Second', sourcePortLabel: '', targetPortLabel: '' } } as TopoEdge;
    const svg = render([...pair, across], [link, other]);
    expect(svg.search(/>[^<]*Uplink</)).toBeLessThan(svg.indexOf('>Across<'));
    // No line is drawn after a label: the second link's line used to follow
    // the first link's label, and could run through it.
    expect(svg.lastIndexOf('marker-end=')).toBeLessThan(svg.search(/>[^<]*Uplink</));
  });

  it('two labels that would lie on one another are set apart, each whole', () => {
    // Two links between one pair, there and back, each with a long label:
    // both labels sat at the middle, one written through the other.
    const there = { ...link, data: { ...link.data, label: 'Outbound list: permit the six site prefixes and deny the rest', sourcePortLabel: '', targetPortLabel: '' } } as TopoEdge;
    const back = { ...link, id: 'e2', source: 'n2', target: 'n1', sourceHandle: 'l', targetHandle: 'r', data: { ...link.data, label: 'Inbound list: deny everything from the far side', sourcePortLabel: '', targetPortLabel: '' } } as TopoEdge;
    const svg = render(pair, [there, back]);
    const at = (text: string) => {
      const m = new RegExp(`<text x="([\\d.-]+)" y="([\\d.-]+)"[^>]*>${text}[^<]*</text>`).exec(svg)!;
      return { x: Number(m[1]), y: Number(m[2]) };
    };
    const [one, two] = [at('Outbound list'), at('Inbound list')];
    // On different lines of text, or side by side with nothing shared.
    const widths = (62 * 6.2 + 24 + 47 * 6.2 + 24) / 2;
    expect(Math.abs(one.y - two.y) >= 14 || Math.abs(one.x - two.x) >= widths).toBe(true);
    // Nothing opaque is drawn over either.
    expect(svg).not.toMatch(/<rect[^>]*height="18" rx="4"/);
  });

  it('a label somebody placed by hand stays where it was put', () => {
    const placed = { ...link, data: { ...link.data, label: 'Placed by hand', labelAt: 0.5, sourcePortLabel: '', targetPortLabel: '' } } as TopoEdge;
    const alone = render(pair, [placed]);
    const other = { ...link, id: 'e0', data: { ...link.data, label: 'Another label at the middle', sourcePortLabel: '', targetPortLabel: '' } } as TopoEdge;
    const crowded = render(pair, [other, placed]);
    const y = (svg: string) => Number(/<text x="[\d.-]+" y="([\d.-]+)"[^>]*>Placed by hand<\/text>/.exec(svg)![1]);
    expect(Math.abs(y(crowded) - y(alone))).toBeLessThan(8);
  });
});

describe('what was put on a link by hand is exported where it was put', () => {
  const pair = [device('n1', 0, 0), device('n2', 600, 0)];
  const xOf = (svg: string, text: string) => Number(new RegExp(`<text x="([\\d.-]+)" y="[\\d.-]+"[^>]*>${text}</text>`).exec(svg)?.[1]);
  const bare = { ...link.data, sourcePortLabel: '', targetPortLabel: '', label: '' };

  it('a label\'s typed breaks are its lines, centred where the one line was', () => {
    const one = render(pair, [{ ...link, data: { ...bare, label: 'To the core' } } as TopoEdge]);
    const three = render(pair, [{ ...link, data: { ...bare, label: 'To the core\n10 the site prefixes\n30 the rest' } } as TopoEdge]);
    const lines = [...three.matchAll(/<text x="([\d.-]+)" y="([\d.-]+)"[^>]*>(To the core|10 the site prefixes|30 the rest)<\/text>/g)];
    expect(lines.map((m) => m[3])).toEqual(['To the core', '10 the site prefixes', '30 the rest']);
    expect(new Set(lines.map((m) => m[1])).size).toBe(1);
    const ys = lines.map((m) => Number(m[2]));
    expect([ys[1]! - ys[0]!, ys[2]! - ys[1]!]).toEqual([14, 14]);
    // The middle line is where the single line is written.
    expect(ys[1]).toBe(Number(/<text x="[\d.-]+" y="([\d.-]+)"[^>]*>To the core<\/text>/.exec(one)![1]));
    expect(three).not.toContain('To the core 10');
  });

  it('a label dragged along its link is there, not at the middle', () => {
    const middle = xOf(render(pair, [{ ...link, data: { ...bare, label: 'Moved' } } as TopoEdge]), 'Moved');
    const dragged = xOf(render(pair, [{ ...link, data: { ...bare, label: 'Moved', labelAt: 0.2 } } as TopoEdge]), 'Moved');
    expect(middle - dragged).toBeGreaterThan(80);
  });

  it('a port\'s name dragged along its link is there', () => {
    const resting = xOf(render(pair, [{ ...link, data: { ...bare, sourcePortLabel: 'Gi1/0/9' } } as TopoEdge]), 'Gi1/0/9');
    const dragged = xOf(render(pair, [{ ...link, data: { ...bare, sourcePortLabel: 'Gi1/0/9', sourcePortAt: 0.7 } } as TopoEdge]), 'Gi1/0/9');
    expect(dragged - resting).toBeGreaterThan(80);
  });

  it('text written on the line is in the file, where it was put along it', () => {
    const svg = render(pair, [{ ...link, data: { ...bare, texts: [{ id: 't1', at: 0.8, text: 'VLAN 30' }, { id: 't2', at: 0.3, text: 'Te1/1/1' }] } } as TopoEdge]);
    expect(xOf(svg, 'VLAN 30')).toBeGreaterThan(xOf(svg, 'Te1/1/1') + 80);
    expect(/<text[^>]*>VLAN 30<\/text>/.exec(svg)![0]).toMatch(/paint-order="stroke"/);
  });
});

describe('a hand-placed end in the export', () => {
  it('leaves a glyph on the bearing the canvas draws it on', () => {
    // The canvas meets a glyph on the ring round its node's box; the export
    // draws the glyph 46 wide near the top of the box. A hand-placed end is a
    // bearing from the centre, so both leave the device at the same angle.
    for (const anchor of [{ x: 1, y: 0.25 }, { x: 0, y: 0.8 }, { x: 0.3, y: 1 }, { x: 1.08, y: 0.5 }]) {
      const n1 = device('n1', 0, 0);
      const n2 = device('n2', 600, 300);
      const e = { ...link, data: { ...link.data, pathType: 'straight', sourceAnchor: anchor, pinnedSides: true } } as TopoEdge;
      const canvas = layoutLinks([n1, n2], [e], { shapeOf: canvasShapeOf('glyph') }).get('e1')!.s;
      const drawn = linkGeometry(e, new Map([['n1', n1], ['n2', n2]]), 'glyph')!.a;
      const canvasAngle = Math.atan2(canvas.y - 48, canvas.x - 88);
      const exportAngle = Math.atan2(drawn.y - 27, drawn.x - 88);
      expect(Math.abs(exportAngle - canvasAngle) * 180 / Math.PI, JSON.stringify(anchor)).toBeLessThan(0.1);
      // On the export's ring, 6 outside the 46-wide icon.
      expect(Math.hypot(drawn.x - 88, drawn.y - 27)).toBeCloseTo(29, 1);
    }
  });

  it('is the canvas\'s own point on a card', () => {
    const n1 = device('n1', 0, 0);
    const n2 = device('n2', 600, 300);
    const e = { ...link, data: { ...link.data, pathType: 'straight', sourceAnchor: { x: 1, y: 0.25 }, pinnedSides: true } } as TopoEdge;
    const canvas = layoutLinks([n1, n2], [e], { shapeOf: canvasShapeOf('card') }).get('e1')!.s;
    expect(linkGeometry(e, new Map([['n1', n1], ['n2', n2]]), 'card')!.a).toEqual(canvas);
  });
});

describe('drawn shapes in the export', () => {
  const shape = (id: string, x: number, y: number, deviceType: string) => device(id, x, y, { deviceType });

  it('meets a circle, a diamond, a rounded box and a cloud where the canvas does', () => {
    for (const deviceType of ['circle', 'diamond', 'rounded', 'cloud']) {
      const n1 = shape('n1', 0, 0, deviceType);
      const n2 = device('n2', 500, 400);
      for (const data of [{ pathType: 'straight' }, { pathType: 'bezier', sourceAnchor: { x: 1, y: 0.1 }, pinnedSides: true }]) {
        const e = { ...link, data: { ...link.data, ...data } } as TopoEdge;
        for (const style of ['glyph', 'card'] as const) {
          const canvas = layoutLinks([n1, n2], [e], { shapeOf: canvasShapeOf(style) }).get('e1')!.s;
          const drawn = linkGeometry(e, new Map([['n1', n1], ['n2', n2]]), style)!;
          expect(drawn.a, `${deviceType} ${style} ${data.pathType}`).toEqual(canvas);
        }
      }
    }
  });

  it('draws a diamond as the canvas does: its box turned a quarter of a right angle', () => {
    const svg = render([shape('n1', 0, 0, 'diamond')]);
    // 176 × 96 about (88, 48): the corners of the box, turned clockwise.
    const r = Math.SQRT1_2;
    const corner = (u: number, v: number) => `${Math.round((88 + (u - v) * r) * 100) / 100},${Math.round((48 + (u + v) * r) * 100) / 100}`;
    expect(svg).toContain(`points="${[corner(-88, -48), corner(88, -48), corner(88, 48), corner(-88, 48)].join(' ')}"`);
  });
});

describe('a diamond in a drawing export', () => {
  it('is drawn whole: its tips, which reach outside its box, are inside the picture', () => {
    for (const [w, h, x, y] of [[200, 130, 0, 0], [600, 400, 0, 0], [240, 160, -300, 900]] as const) {
      const d = { ...device('d', x, y, { deviceType: 'diamond' }), width: w, height: h } as TopoNode;
      const other = device('o', x + 1200, y + 700);
      const svg = render([d, other], [], 'healthy', 'card');
      const size = /<svg[^>]* width="([\d.]+)" height="([\d.]+)"/.exec(svg)!;
      const move = /<g[^>]*transform="translate\((-?[\d.]+), (-?[\d.]+)\)">/.exec(svg)!;
      // The title block across the top: the drawing is below it.
      const top = Number(/<rect x="0" y="0" width="[\d.]+" height="([\d.]+)"/.exec(svg)![1]);
      const pts = /<polygon points="([^"]+)"/.exec(svg)![1]!.split(' ').map((p) => p.split(',').map(Number) as [number, number]);
      for (const [px, py] of pts) {
        const sx = px + Number(move[1]);
        const sy = py + Number(move[2]);
        expect(sx, `${w}x${h} at ${x},${y}`).toBeGreaterThanOrEqual(0);
        expect(sx).toBeLessThanOrEqual(Number(size[1]));
        expect(sy).toBeGreaterThanOrEqual(top);
        expect(sy).toBeLessThanOrEqual(Number(size[2]));
      }
    }
  });
});

describe('parallel links folded in a picture export', () => {
  const plain = (id: string): TopoEdge => ({
    ...link, id, data: { ...link.data!, sourcePortLabel: '', targetPortLabel: '', label: '' },
  } as TopoEdge);
  const nodes = [device('n1', 0, 0), device('n2', 400, 0)];
  const edges = [plain('e1'), plain('e2'), plain('e3')];
  const draw = (foldParallel: boolean, status: (id: string) => HealthStatus = () => 'healthy') =>
    renderDiagramSvg({ meta, nodes, edges, nodeStatus: () => 'healthy', linkStatus: status, includeTitleBlock: false, nodeStyle: 'card', foldParallel, now: new Date(0) });
  const lines = (svg: string) => (svg.match(/<path[^>]*stroke-width="2"[^>]*fill="none"|<path[^>]*fill="none"[^>]*stroke-width="2"/g) ?? []).length;

  it('draws one line labelled with the count when the page folds them', () => {
    const svg = draw(true);
    expect(svg).toContain('3 links');
    expect(lines(svg)).toBeLessThan(lines(draw(false)));
  });

  it('draws every link when the page does not', () => {
    expect(draw(false)).not.toContain('3 links');
  });

  it('colours the folded line by the worst of its links', () => {
    const svg = draw(true, (id) => (id === 'e3' ? 'down' : 'healthy'));
    expect(svg).toContain(STATUS_COLOR_DARK.down);
  });

  // As the canvas draws them: a fold opened by hand, one with a member
  // selected, and one a shown diagnosis's path runs over are drawn link by
  // link, so the picture is what is on the screen.
  const drawWith = (over: Record<string, unknown>, onPage: TopoEdge[] = edges, on: TopoNode[] = nodes) =>
    renderDiagramSvg({ meta, nodes: on, edges: onPage, nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: false, nodeStyle: 'card', foldParallel: true, now: new Date(0), ...over });

  it('writes the count where the canvas has it, at the fold\'s own place, not moved off what lies there', () => {
    const at = (svg: string) => /<text[^>]*x="([\d.-]+)"[^>]*y="([\d.-]+)"[^>]*>3 links</.exec(svg)?.slice(1, 3);
    const clear = at(drawWith({}));
    expect(clear).toBeTruthy();
    // A drawn box lying over the middle of the line (past a device there the
    // line itself would go another way): the canvas's count is a button at
    // the fold's place, which nothing moves.
    const over = { ...device('x', 284, 44, { deviceType: 'rectangle' }), width: 20, height: 16 } as TopoNode;
    const moved = at(drawWith({}, edges, [...nodes, over]));
    expect(moved).toEqual(clear);
  });

  it('draws a fold opened by hand link by link', () => {
    expect(drawWith({ openFolds: new Set(['fold:n1|n2']) })).not.toContain('3 links');
    expect(drawWith({ openFolds: new Set(['fold:x|y']) })).toContain('3 links');
  });

  it('draws a fold with a member selected link by link', () => {
    expect(drawWith({}, [plain('e1'), { ...plain('e2'), selected: true }, plain('e3')])).not.toContain('3 links');
  });

  it('draws a fold a shown diagnosis runs over link by link, the path on the link it takes', () => {
    const on = [device('n1', 0, 0, { label: 'SW1' }), device('n2', 400, 0, { label: 'SW2' })];
    const diagnosis = {
      id: 'd1', findings: [], causes: [], devices: [], notChecked: [], tables: {},
      path: { src: 'SW1', dst: 'SW2', hops: [{ device: 'SW1', inPort: '', outPort: '', checks: [], faults: [] }, { device: 'SW2', inPort: '', outPort: '', checks: [], faults: [] }], firstBreak: null, probe: [], note: '' },
    };
    const svg = drawWith({ diagnosis }, edges, on);
    expect(svg).toContain('class="cv-diag-step"');
    expect(svg).not.toContain('3 links');
  });

  it('draws a fold a shown finding is on link by link, the mark on the link it is about', () => {
    // Ports named in a way the devices' own naming does not read: the links
    // fold, and a finding names the port of one of them.
    const naming = { portCount: 8, portNaming: 'Gi1/0/{n}' };
    const on = [device('n1', 0, 0, { label: 'SW1', ...naming }), device('n2', 400, 0, { label: 'SW2', ...naming })];
    const port = (id: string, p: string): TopoEdge => ({ ...plain(id), data: { ...plain(id).data!, sourcePortLabel: p, targetPortLabel: p } } as TopoEdge);
    const onPage = [port('e1', 'Gi0/1'), port('e2', 'Gi0/2'), port('e3', 'Gi0/3')];
    expect(drawWith({}, onPage, on)).toContain('3 links');
    const diagnosis = {
      id: 'd1', devices: [], notChecked: [], tables: {}, path: null,
      findings: [{ id: 'port|sw1', check: 'port', title: 'Port', layer: 'l2', severity: 'critical', device: 'SW1', says: 'SW1 Gi0/1 is down', fields: { interface: 'Gi0/1' }, evidence: [] }],
      causes: [{ id: 'c', title: 'Port', severity: 'critical', confidence: 0.9, why: '', findings: ['port|sw1'], supporting: [], rulingOut: [] }],
    };
    const svg = drawWith({ diagnosis }, onPage, on);
    expect(svg).toMatch(/class="cv-diag-linkmark" data-edge="e1"/);
    expect(svg).not.toContain('3 links');
  });
});

describe('a cable written into the page several times, in a picture export', () => {
  const nodes = [device('n1', 0, 0), device('n2', 400, 0)];
  // The same two ports of the same two devices, five times; one of them
  // written from the other end.
  const copy = (id: string): TopoEdge => ({ ...link, id } as TopoEdge);
  const turned = { ...link, id: 'e4', source: 'n2', target: 'n1', sourceHandle: 'l', targetHandle: 'r', data: { ...link.data!, sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi1/0/1' } } as TopoEdge;
  const many = [copy('e1'), copy('e2'), copy('e3'), turned, copy('e5')];
  const draw = (edges: TopoEdge[], over: Record<string, unknown> = {}) =>
    renderDiagramSvg({ meta, nodes, edges, nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: false, legend: false, nodeStyle: 'card', now: new Date(0), ...over });
  const lines = (svg: string) => (svg.match(/<path[^>]*stroke-width="2"[^>]*fill="none"|<path[^>]*fill="none"[^>]*stroke-width="2"/g) ?? []).length;
  const written = (svg: string, text: string) => svg.split(`>${text}<`).length - 1;

  it('draws the one line, with what is written on it once and the count of its links', () => {
    const once = draw([copy('e1')]);
    const svg = draw(many);
    expect(lines(once)).toBe(1);
    expect(lines(svg)).toBe(1);
    expect(written(svg, 'Gi1/0/1')).toBe(1);
    expect(written(svg, 'Gi0/1')).toBe(1);
    expect(written(svg, 'Uplink')).toBe(1);
    expect(written(svg, '5 links')).toBe(1);
    expect(once).not.toContain(' links<');
  });

  it('writes the count under the link\'s own label, and at its place on a link with none', () => {
    const at = (svg: string, text: string) =>
      [...svg.matchAll(/<text[^>]*x="([\d.-]+)"[^>]*y="([\d.-]+)"[^>]*>([^<]*)</g)].find((m) => m[3] === text)?.slice(1, 3).map(Number);
    const svg = draw(many);
    const [labelX, labelY] = at(svg, 'Uplink')!;
    const [countX, countY] = at(svg, '5 links')!;
    expect(Math.abs(countX! - labelX!)).toBeLessThan(8);
    expect(countY! - labelY!).toBeGreaterThan(10);
    expect(countY! - labelY!).toBeLessThan(24);
    const bare = (e: TopoEdge) => ({ ...e, data: { ...e.data!, label: '' } } as TopoEdge);
    const [x, y] = at(draw(many.map(bare)), '5 links')!;
    expect(x).toBeCloseTo(countX!, 0);
    expect(y!).toBeLessThan(countY!);
  });

  it('colours the line by the worst of the links it stands for', () => {
    const svg = draw(many, { linkStatus: (id: string) => (id === 'e3' ? 'down' : 'healthy') });
    expect(/<path[^>]*stroke="([^"]+)"[^>]*stroke-width="2"/.exec(svg)?.[1]).toBe(STATUS_COLOR_DARK.down);
  });

  it('lets a link crossing it hop once, and counts its hops once toward the page', () => {
    const cross = { ...link, id: 'x', source: 'n3', target: 'n4', sourceHandle: 'b', targetHandle: 't', data: { ...link.data!, pathType: 'straight', label: '', sourcePortLabel: '', targetPortLabel: '' } } as TopoEdge;
    const on = [...nodes, device('n3', 200, -300), device('n4', 200, 300)];
    const hopped = (svg: string) => (svg.match(/<path d="[^"]*A\d[^"]*"/g) ?? []).length;
    const one = renderDiagramSvg({ meta, nodes: on, edges: [copy('e1'), cross], nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: false, nodeStyle: 'card', now: new Date(0) });
    const five = renderDiagramSvg({ meta, nodes: on, edges: [...many, cross], nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: false, nodeStyle: 'card', now: new Date(0) });
    expect(hopped(one)).toBe(1);
    expect(hopped(five)).toBe(1);
  });

  it('draws each of two links between the same devices that name no port', () => {
    const bare = (id: string) => ({ ...link, id, data: { ...link.data!, sourcePortLabel: '', targetPortLabel: '', label: '' } } as TopoEdge);
    const svg = draw([bare('e1'), bare('e2')]);
    expect(lines(svg)).toBe(2);
    expect(svg).not.toContain(' links<');
  });

  it('draws the fold when the page folds parallel links, with every link counted', () => {
    const svg = draw(many, { foldParallel: true });
    expect(lines(svg)).toBe(1);
    expect(written(svg, '5 links')).toBe(1);
  });
});

describe('a diagnosis drawn into the export', () => {
  const n1 = device('n1', 0, 0, { label: 'SW1' });
  const n2 = device('n2', 400, 0, { label: 'SW2' });
  const n3 = device('n3', 800, 0, { label: 'SW3' });
  const other: TopoEdge = { ...link, id: 'e2', source: 'n2', target: 'n3', data: { ...link.data!, sourcePortLabel: 'Gi0/2', targetPortLabel: 'Gi0/3' } } as TopoEdge;
  const report = {
    id: 'd1',
    findings: [{ id: 'trunk|sw2', check: 'trunk', title: 'Trunk', layer: 'l2', severity: 'critical', device: 'SW2', says: 'SW2 Gi0/1 does not carry VLAN 20', fields: { interface: 'Gi0/1' }, evidence: [] }],
    causes: [{ id: 'c', title: 'Trunk', severity: 'critical', confidence: 0.9, why: '', findings: ['trunk|sw2'], supporting: [], rulingOut: [] }],
    devices: [],
    notChecked: [],
    path: null,
    tables: {},
  } as never;
  const draw = (diagnosis: unknown) =>
    renderDiagramSvg({
      meta, nodes: [n1, n2, n3], edges: [link, other],
      nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: true, nodeStyle: 'card', now: new Date(0),
      diagnosis: diagnosis as never,
    });

  it('is drawn only when given', () => {
    expect(draw(undefined)).not.toContain('cv-diag');
    expect(draw(null)).not.toContain('cv-diag');
    expect(draw(undefined)).toBe(render([n1, n2, n3], [link, other]));
    const svg = draw(report);
    expect(svg).toContain('<g class="cv-diag" data-run="d1" data-kind="findings"');
    expect(svg).toMatch(/class="cv-diag-linkmark" data-edge="e1"/);
    // Over the devices, under nothing but the ink.
    expect(svg.indexOf('class="cv-diag"')).toBeGreaterThan(svg.lastIndexOf('SW3'));
  });

  it('fades what the diagnosis is not about, as the map does', () => {
    const svg = draw(report);
    // SW3 and the link to it fade; SW1, SW2 and the trunk between them do not.
    const fadedText = [...svg.matchAll(/<g opacity="0.3">([\s\S]*?)<\/g>(?=<g opacity|<g class|<rect|<path|<text|<line|$)/g)].map((m) => m[1]).join('');
    expect(fadedText).toContain('SW3');
    expect(svg.match(/<g opacity="0.3">/g)!.length).toBeGreaterThanOrEqual(2);
    expect(draw(undefined)).not.toContain('<g opacity="0.3">');
  });

  it('leaves the document it reads as it was', () => {
    const nodes = [n1, n2, n3];
    const before = JSON.stringify({ nodes, edges: [link, other] });
    draw(report);
    expect(JSON.stringify({ nodes, edges: [link, other] })).toBe(before);
  });
});

// The title block and the legend belong on the paper with the drawing, at a
// size that can be read, and nothing of either is pushed off the sheet.
describe('the title block and the legend on the sheet', () => {
  /** How much the groups around a place in the file scale what is there. */
  const scaleAt = (svg: string, at: number) => {
    const stack: number[] = [];
    for (const m of svg.slice(0, at).matchAll(/<g\b([^>]*)>|<\/g>/g)) {
      if (m[0] === '</g>') stack.pop();
      else stack.push(Number(/scale\(([\d.]+)\)/.exec(m[1] ?? '')?.[1] ?? 1));
    }
    return stack.reduce((a, b) => a * b, 1);
  };
  const met = (id: string, source: string, target: string, media: 'ethernet' | 'sfp'): TopoEdge =>
    ({ ...link, id, source, target, data: { ...link.data, drawnCheck: 'met', media } }) as TopoEdge;
  const wide = [device('wa', 0, 0), device('wb', 400, 0), device('xa', 7000, 2600), device('xb', 7400, 2600)];
  const wideEdges = [met('l1', 'wa', 'wb', 'sfp'), met('l2', 'xa', 'xb', 'ethernet')];
  const a4 = { width: 1123, height: 794 };

  it('keeps the title block and the legend at their own size while a large drawing is shrunk onto A4', () => {
    const svg = renderDiagramSvg({
      meta, nodes: wide, edges: wideEdges, nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: true, nodeStyle: 'card', page: a4, now: new Date(0),
    });
    const name = svg.indexOf('>Branch cutover<');
    const legendEntry = svg.indexOf('>Ethernet (copper)<');
    const drawn = svg.indexOf('>Device wa<');
    expect(name).toBeGreaterThan(0);
    expect(legendEntry).toBeGreaterThan(0);
    expect(scaleAt(svg, name)).toBe(1);
    expect(scaleAt(svg, legendEntry)).toBe(1);
    expect(scaleAt(svg, drawn)).toBeLessThan(0.2);
  });

  it('keeps the status key on a page narrower than it', () => {
    const svg = renderDiagramSvg({
      meta, nodes: [device('n1', 0, 0)], edges: [], nodeStatus: () => 'healthy', linkStatus: () => 'healthy',
      includeTitleBlock: true, nodeStyle: 'card', sheetRect: { x: -48, y: -48, w: 420, h: 300 }, now: new Date(0),
    });
    const width = Number(/<svg[^>]*\swidth="(\d+)"/.exec(svg)![1]);
    const keys = [...svg.matchAll(/<circle cx="(-?[\d.]+)" cy="[\d.]+" r="6"/g)].map((m) => Number(m[1]));
    expect(keys).toHaveLength(5);
    for (const x of keys) {
      expect(x).toBeGreaterThanOrEqual(6);
      expect(x).toBeLessThanOrEqual(width - 6);
    }
  });

  it('writes the legend the canvas shows, and none when it is hidden', () => {
    const base = { meta, nodes: wide, edges: wideEdges, nodeStatus: () => 'healthy' as const, linkStatus: () => 'healthy' as const, includeTitleBlock: true, nodeStyle: 'card' as const, now: new Date(0) };
    for (const page of [a4, undefined]) {
      const shown = renderDiagramSvg({ ...base, page });
      expect(shown).toContain('>Ethernet (copper)<');
      expect(shown).toContain('>SFP<');
      expect(shown).not.toContain('>QSFP<');
      const hidden = renderDiagramSvg({ ...base, page, legend: false });
      expect(hidden).not.toContain('>Ethernet (copper)<');
      expect(hidden).not.toContain('>SFP<');
    }
  });

  it('draws Blueprint Classic\'s legend from the roles the links have', () => {
    const fw = device('fw', 0, 0, { deviceType: 'firewall' });
    const rt = device('rt', 500, 0, { deviceType: 'router' });
    const svg = renderDiagramSvg({
      meta, nodes: [fw, rt], edges: [{ ...link, source: 'fw', target: 'rt' } as TopoEdge],
      nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: true, nodeStyle: 'glyph',
      theme: 'blueprint-classic', page: a4, now: new Date(0),
    });
    expect(svg).toContain('>Untrust<');
    for (const absent of ['>Trust<', '>Fabric<', '>Access<', '>Boundary<', '>Down<']) expect(svg).not.toContain(absent);
  });
});

describe('a device named by its address', () => {
  const named = (style: 'glyph' | 'card') =>
    render([device('n1', 0, 0, { label: '203.0.113.5', addresses: [{ id: 'a', label: 'Mgmt', address: '203.0.113.5', isPrimary: true }] })], [], 'healthy', style);
  const times = (svg: string, text: string) => svg.split(`>${text}<`).length - 1;

  it('has the address written once, as the canvas writes it, drawn as a glyph or as a card', () => {
    expect(times(named('glyph'), '203.0.113.5')).toBe(1);
    expect(times(named('card'), '203.0.113.5')).toBe(1);
  });

  it('and a device with a name of its own still has its address under it', () => {
    const svg = render([device('n1', 0, 0)], [], 'healthy', 'glyph');
    expect(times(svg, 'Device n1')).toBe(1);
    expect(times(svg, '10.0.0.1')).toBe(1);
  });
});

describe('a file sized to the diagram', () => {
  const sized = (nodes: TopoNode[], edges: TopoEdge[] = [], more: Record<string, unknown> = {}) => {
    const svg = renderDiagramSvg({
      meta, nodes, edges,
      nodeStatus: () => 'healthy' as HealthStatus,
      linkStatus: () => 'healthy' as HealthStatus,
      includeTitleBlock: false,
      nodeStyle: 'glyph',
      legend: false,
      now: new Date(0),
      ...more,
    } as never);
    const size = /<svg[^>]* width="([\d.]+)" height="([\d.]+)"/.exec(svg)!;
    const shift = /<g transform="translate\((-?[\d.]+), (-?[\d.]+)\)">/.exec(svg)!;
    return { svg, w: Number(size[1]), h: Number(size[2]), dx: Number(shift[1]), dy: Number(shift[2]) };
  };
  const glyph = (id: string, x: number, y: number, over: Record<string, unknown> = {}) => ({ ...device(id, x, y, over), width: 76, height: 76 }) as TopoNode;
  // A row of devices wide enough that the least width a file has is not what is measured.
  const row = (over: Record<string, unknown> = {}) => [glyph('n1', 0, 0, over), glyph('n2', 400, 0), glyph('n3', 800, 0)];

  it('is the drawing and a margin on every side', () => {
    const out = sized(row());
    // 876 across, 48 each side.
    expect(out.w).toBe(876 + 96);
    expect(out.dx).toBe(48);
    expect(out.dy).toBe(48);
  });

  it('leaves the margin under the names, which hang below the devices', () => {
    // Tall enough that the least height a file has is not what is measured.
    const column = (showDetails: boolean) => [glyph('n1', 0, 0), glyph('n2', 800, 0), glyph('n3', 400, 400, { showDetails })];
    const plain = sized(column(false));
    expect(plain.h).toBeGreaterThanOrEqual(476 + 96);
    // The address and status lines of the lowest device end below its own
    // box, and the margin begins under them.
    expect(sized(column(true)).h).toBeGreaterThan(plain.h);
  });

  it('is wide enough for a name wider than the device at its edge', () => {
    const short = sized(row());
    const long = sized(row({ label: 'EDGE-ROUTER-WITH-A-LONG-NAME' }));
    expect(long.w).toBeGreaterThan(short.w);
    // The device at the left edge is further in by as much as its name overhangs it.
    expect(long.dx).toBeGreaterThan(48);
  });

  it('holds ink drawn outside every device', () => {
    const inked = sized(row(), [], { ink: [{ id: 'i1', points: [900, -300, 1100, 500], color: '#ff0000', width: 2 }] });
    expect(inked.w).toBe(1100 + 96);
    expect(inked.dy).toBe(48 + 300);
  });

  it('is the page on screen instead when that is what was asked for', () => {
    const out = sized(row(), [], { sheetRect: { x: -500, y: -400, w: 3000, h: 2000 } });
    expect(out.w).toBe(3000);
    expect(out.h).toBe(2000);
  });
});

describe('the heading of a page of several', () => {
  const heading = (pageInfo?: { name: string; index: number; count: number }, name = meta.name) => {
    const svg = renderDiagramSvg({
      meta: { ...meta, name }, nodes: [device('n1', 0, 0)], edges: [],
      nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: true, now: new Date(0), pageInfo,
    });
    return /font-size="18" font-weight="600">([^<]*)</.exec(svg)![1]!;
  };

  it('names the page, so the sheets of one file can be told apart', () => {
    expect(heading({ name: 'Head office', index: 2, count: 5 })).toBe('Branch cutover · Head office');
    // One page has nothing to be told from.
    expect(heading({ name: 'Page 1', index: 1, count: 1 })).toBe('Branch cutover');
    expect(heading()).toBe('Branch cutover');
  });

  it('keeps the page where the project has a long name', () => {
    const said = heading({ name: 'Head office', index: 2, count: 5 }, 'A project with a name '.repeat(9));
    expect(said).toMatch(/^A project .*… · Head office$/);
  });
});

describe('a colour that is not one', () => {
  it('is never written into the exported drawing', () => {
    const bad = '#"/><img src=x onerror=alert(1)>';
    const svg = render(
      [device('n1', 0, 0), device('n2', 400, 0)],
      [{ ...link, data: { ...link.data!, colorMode: 'fixed', color: bad } } as TopoEdge],
    );
    expect(svg).not.toContain('<img');
    expect(svg).toContain('Gi1/0/1');
  });

  it('nor into one drawn as a blueprint', () => {
    const bad = '#"/><img src=x onerror=alert(1)>';
    const svg = renderDiagramSvg({
      meta, nodes: [device('n1', 0, 0), device('n2', 400, 0)],
      edges: [{ ...link, data: { ...link.data!, colorMode: 'fixed', color: bad } } as TopoEdge],
      nodeStatus: () => 'healthy', linkStatus: () => 'healthy', includeTitleBlock: true, nodeStyle: 'glyph',
      theme: 'blueprint-classic', now: new Date(0),
    });
    expect(svg).not.toContain('<img');
  });
});
