import { describe, expect, it } from 'vitest';

import { linkGeometry } from './diagram';
import { effectivePage } from './pageRect';
import { visioExport, type VisioSourcePage } from './visioExport';
import { visioDrawing } from './ipcPayloads';
import type { ProjectPage, TopoEdge, TopoNode } from '../state/store';

function device(id: string, x: number, y: number, over: Record<string, unknown> = {}): TopoNode {
  return {
    id, type: 'device', position: { x, y }, width: 76, height: 76,
    data: {
      label: `SW-${id}`, deviceType: 'access-switch', tags: [],
      addresses: [{ id: `${id}-a`, label: 'Management', address: '192.0.2.10', isPrimary: true }],
      locked: false, maintenance: false, showDetails: true, ...over,
    },
  } as TopoNode;
}

function link(id: string, source: string, target: string, over: Record<string, unknown> = {}): TopoEdge {
  return {
    id, source, target, type: 'live',
    data: {
      sourcePortLabel: 'Gi1/0/1', targetPortLabel: 'Gi0/1', label: 'Uplink',
      pathType: 'smoothstep', direction: 'none', width: 2, color: '#0070c0',
      enabled: true, maintenance: false, healthRule: { type: 'both-endpoints' }, ...over,
    },
  } as TopoEdge;
}

const canvas = { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: 'glyph' as const, sheet: false };
const pageOf = (nodes: TopoNode[], edges: TopoEdge[], extra: Partial<ProjectPage['canvas']> = {}): VisioSourcePage =>
  ({ name: 'Core', nodes, edges, canvas: { ...canvas, ...extra } }) as VisioSourcePage;

/** The distance from `p` to the nearest piece of the polyline. */
function offLine(p: { x: number; y: number }, line: [number, number][]): number {
  let best = Infinity;
  for (let i = 1; i < line.length; i++) {
    const [ax, ay] = line[i - 1]!;
    const [bx, by] = line[i]!;
    const dx = bx - ax;
    const dy = by - ay;
    const len2 = dx * dx + dy * dy;
    const t = len2 === 0 ? 0 : Math.max(0, Math.min(1, ((p.x - ax) * dx + (p.y - ay) * dy) / len2));
    best = Math.min(best, Math.hypot(p.x - (ax + dx * t), p.y - (ay + dy * t)));
  }
  return best;
}

describe('the Visio export sends what the screen draws', () => {
  it('sends each device with its type, the address under its name, its colours and Shape Data', () => {
    const a = device('a', 0, 0, { deviceType: 'core-switch', serial: 'FOC0000X0AA', style: { border: '#123456', background: '#fafafa' } });
    const out = visioExport('Lab', [pageOf([a], [])]);
    const shape = out.pages[0]!.shapes[0]!;
    expect(shape.deviceType).toBe('core-switch');
    expect(shape.caption).toEqual(['192.0.2.10']);
    expect(shape.line).toBe('#123456');
    expect(shape.fill).toBe('#fafafa');
    expect(shape.data).toContainEqual({ label: 'Serial number', value: 'FOC0000X0AA' });
    expect(shape.data).toContainEqual({ label: 'Addresses', value: '192.0.2.10' });
  });

  it('writes under the name only what the screen writes there', () => {
    const hidden = device('a', 0, 0, { showDetails: false, maintenance: true });
    const shown = device('b', 400, 0, { showDetails: true, maintenance: true });
    const plain = device('c', 800, 0, { showDetails: true });
    const shapes = visioExport('Lab', [pageOf([hidden, shown, plain], [])]).pages[0]!.shapes;
    expect(shapes.map((s) => s.caption)).toEqual([[], ['192.0.2.10', 'In maintenance'], ['192.0.2.10']]);
    // What is known about it is still there, as Shape Data.
    expect(shapes[0]!.data).toContainEqual({ label: 'Addresses', value: '192.0.2.10' });
  });

  it('sends a square link through the corners the export draws it with, and its two ends', () => {
    const a = device('a', 0, 0);
    const b = device('b', 400, 300);
    const e = link('ab', 'a', 'b');
    const out = visioExport('Lab', [pageOf([a, b], [e])]);
    const sent = out.pages[0]!.links[0]!;
    const g = linkGeometry(e, new Map([[a.id, a], [b.id, b]]), 'glyph', [e])!;
    expect(g.corners!.length).toBeGreaterThan(2);
    expect(sent.points).toEqual(g.corners!.slice(1, -1).map((p) => [p.x, p.y]));
    expect(sent.sourcePoint).toEqual([g.a.x, g.a.y]);
    expect(sent.targetPoint).toEqual([g.b.x, g.b.y]);
    expect(sent.route).toBe('step');
  });

  it('glues a link to the edge of the box Visio draws a drawn shape as', () => {
    // Visio draws every page shape as its box, a diamond and a circle too, so
    // a link's ends are on that box, not on the outline the canvas has.
    const onEdge = (p: [number, number], b: { x: number; y: number; w: number; h: number }) =>
      p[0] >= b.x - 0.01 && p[0] <= b.x + b.w + 0.01 && p[1] >= b.y - 0.01 && p[1] <= b.y + b.h + 0.01 &&
      Math.min(Math.abs(p[0] - b.x), Math.abs(p[0] - b.x - b.w), Math.abs(p[1] - b.y), Math.abs(p[1] - b.y - b.h)) <= 0.01;
    const shape = (id: string, deviceType: string, x: number, y: number) =>
      ({ ...device(id, x, y, { deviceType }), width: 168, height: 92 }) as TopoNode;
    const diamond = shape('d', 'diamond', 0, 0);
    const box = shape('r', 'rectangle', 0, 300);
    const down = visioExport('Lab', [pageOf([diamond, box], [link('dr', 'd', 'r', { pathType: 'straight' })])]).pages[0]!.links[0]!;
    expect(onEdge(down.sourcePoint!, { x: 0, y: 0, w: 168, h: 92 })).toBe(true);
    expect(onEdge(down.targetPoint!, { x: 0, y: 300, w: 168, h: 92 })).toBe(true);
    const circle = shape('c', 'circle', 0, 0);
    const far = shape('f', 'rectangle', 400, 400);
    const slant = visioExport('Lab', [pageOf([circle, far], [link('cf', 'c', 'f', { pathType: 'straight' })])]).pages[0]!.links[0]!;
    expect(onEdge(slant.sourcePoint!, { x: 0, y: 0, w: 168, h: 92 })).toBe(true);
  });

  it('sends every run along the path the drawing export draws', () => {
    const a = device('a', 0, 0);
    const b = device('b', 500, 320);
    const bends = [{ x: 200, y: 40 }, { x: 260, y: 300 }];
    const cases: Record<string, unknown>[] = [
      { pathType: 'step' },
      { pathType: 'smoothstep' },
      { pathType: 'auto' },
      { pathType: 'avoid' },
      { pathType: 'straight' },
      { pathType: 'step', waypoints: bends },
      { pathType: 'auto', waypoints: bends },
      { pathType: 'smoothstep', waypoints: bends },
      { pathType: 'bezier', waypoints: bends },
      { pathType: 'straight', waypoints: bends },
    ];
    for (const over of cases) {
      const e = link('ab', 'a', 'b', over);
      const sent = visioExport('Lab', [pageOf([a, b], [e])]).pages[0]!.links[0]!;
      const line: [number, number][] = [sent.sourcePoint!, ...sent.points, sent.targetPoint!];
      // Every point the drawn path is written with — the ends of its straight
      // pieces and its rounded corners' ends and control points — lies on
      // the run sent, so the two are one line.
      const { path } = linkGeometry(e, new Map([[a.id, a], [b.id, b]]), 'glyph', [e])!;
      const n = (path.match(/-?\d*\.?\d+(?:e-?\d+)?/gi) ?? []).map(Number);
      expect(n.length, JSON.stringify(over)).toBeGreaterThanOrEqual(4);
      for (let i = 0; i + 1 < n.length; i += 2) {
        expect(offLine({ x: n[i]!, y: n[i + 1]! }, line), `${JSON.stringify(over)} at ${n[i]},${n[i + 1]}`).toBeLessThanOrEqual(0.02);
      }
      // And the run sent turns only where the drawn path turns: each corner
      // is within a rounded corner's reach of a point the path is written with.
      for (const [x, y] of sent.points) {
        let near = Infinity;
        for (let i = 0; i + 1 < n.length; i += 2) near = Math.min(near, Math.hypot(n[i]! - x, n[i + 1]! - y));
        expect(near, `${JSON.stringify(over)} corner ${x},${y}`).toBeLessThanOrEqual(0.02);
      }
    }
  });

  it('puts every point on the page measured from the sheet', () => {
    const a = device('a', 100, 100);
    const b = device('b', 500, 400);
    const e = link('ab', 'a', 'b');
    const sheetRect = { x: 50, y: 60, w: 1000, h: 800 };
    const off = visioExport('Lab', [pageOf([a, b], [e])]).pages[0]!;
    const on = visioExport('Lab', [pageOf([a, b], [e], { sheet: true, sheetRect })]).pages[0]!;
    const sheet = effectivePage(sheetRect, [a, b]);
    expect([on.width, on.height]).toEqual([sheet.w, sheet.h]);
    expect([on.shapes[0]!.x, on.shapes[0]!.y]).toEqual([100 - sheet.x, 100 - sheet.y]);
    expect(on.links[0]!.points).toEqual(off.links[0]!.points.map(([x, y]) => [x - sheet.x, y - sheet.y]));
  });

  it('sends a curve as straight pieces no more than a pixel off it', () => {
    const a = device('a', 0, 0);
    const b = device('b', 600, 380);
    const e = link('ab', 'a', 'b', { pathType: 'bezier' });
    const sent = visioExport('Lab', [pageOf([a, b], [e])]).pages[0]!.links[0]!;
    expect(sent.route).toBe('curved');
    const g = linkGeometry(e, new Map([[a.id, a], [b.id, b]]), 'glyph', [e])!;
    const line: [number, number][] = [sent.sourcePoint!, ...sent.points, sent.targetPoint!];
    expect(sent.points.length).toBeGreaterThan(2);
    // The curve itself, sampled finely.
    const n = (g.path.match(/-?\d*\.?\d+/g) ?? []).map(Number);
    const [x0, y0, x1, y1, x2, y2, x3, y3] = n as [number, number, number, number, number, number, number, number];
    let worst = 0;
    for (let i = 0; i <= 400; i++) {
      const t = i / 400;
      const u = 1 - t;
      const p = {
        x: u * u * u * x0 + 3 * u * u * t * x1 + 3 * u * t * t * x2 + t * t * t * x3,
        y: u * u * u * y0 + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t * t * t * y3,
      };
      worst = Math.max(worst, offLine(p, line));
    }
    expect(worst).toBeLessThanOrEqual(1);
  });

  it('keeps the port pair apart from the label, and the look of the line', () => {
    const a = device('a', 0, 0);
    const b = device('b', 400, 0);
    const e = link('ab', 'a', 'b', { pathType: 'straight', lineStyle: 'dashed', direction: 'forward', colorMode: 'fixed', color: '#0070c0', width: 3, cableType: 'fiber-sm' });
    const sent = visioExport('Lab', [pageOf([a, b], [e])]).pages[0]!.links[0]!;
    expect([sent.sourcePort, sent.targetPort]).toEqual(['Gi1/0/1', 'Gi0/1']);
    expect(sent.label).toContain('Uplink');
    expect(sent.label).not.toContain('Gi1/0/1');
    expect(sent.route).toBe('straight');
    expect(sent.points).toEqual([]);
    expect(sent.pattern).toBe('dashed');
    expect(sent.arrows).toBe('forward');
    expect(sent.weight).toBe(3);
    expect(sent.color).toMatch(/^#[0-9a-f]{6}$/i);
    expect(sent.data).toContainEqual({ label: 'Cable', value: 'fiber-sm' });
  });

  it('sends sections as zones and notes as text', () => {
    const zone = device('z', -40, -40, { deviceType: 'zone', label: 'Server room', boundaryKind: 'vlan', boundaryId: '10' });
    zone.width = 600;
    zone.height = 400;
    const note = { id: 'n', type: 'note', position: { x: 300, y: 300 }, width: 160, height: 60, data: { title: 'Change window', body: 'Saturday 02:00', variant: 'plain', fontSize: 12, locked: false } } as TopoNode;
    const page = visioExport('Lab', [pageOf([zone, device('a', 0, 0), note], [])]).pages[0]!;
    expect(page.zones).toHaveLength(1);
    expect(page.zones![0]).toMatchObject({ x: -40, y: -40, width: 600, height: 400 });
    expect(page.zones![0]!.name).toContain('Server room');
    // A note's text goes at the size it is written at.
    expect(page.notes).toEqual([{ text: 'Change window\nSaturday 02:00', x: 300, y: 300, width: 160, height: 60, font: { size: 12 } }]);
    expect(page.shapes.map((s) => s.id)).toEqual(['a']);
  });

  it('leaves out what is on a hidden view, and the links to it', () => {
    const layers = [
      { id: 'base', name: 'Base', visible: true, locked: false },
      { id: 'draft', name: 'Draft', visible: false, locked: false },
    ];
    const a = device('a', 0, 0);
    const b = device('b', 400, 0, { layers: ['draft'] });
    const c = device('c', 0, 300);
    const page = visioExport('Lab', [pageOf([a, b, c], [link('ab', 'a', 'b'), link('ac', 'a', 'c')], { layers })]).pages[0]!;
    expect(page.shapes.map((s) => s.id)).toEqual(['a', 'c']);
    expect(page.links.map((l) => `${l.from}-${l.to}`)).toEqual(['a-c']);
  });

  it('sends each type\'s glyph once, and where each device draws it', () => {
    const a = device('a', 0, 0);
    const b = device('b', 400, 0);
    const c = device('c', 800, 0, { deviceType: 'firewall' });
    const box = { ...device('d', 0, 300, { deviceType: 'cloud' }), width: 200, height: 100 } as TopoNode;
    const glyphs = visioExport('Lab', [pageOf([a, b, c, box], [])]);
    expect(glyphs.glyphs!.map((g) => g.deviceType)).toEqual(['access-switch', 'firewall']);
    for (const g of glyphs.glyphs!) expect(g.svg).toMatch(/^<svg [^>]*viewBox="0 0 24 24"/);
    expect(glyphs.images).toEqual([]);
    const shapes = glyphs.pages[0]!.shapes;
    // Above the name, centred on a 76 px glyph node, as the drawing export
    // draws it; a plain shape has no drawing.
    expect(shapes[0]).toMatchObject({ icon: [15, 4, 46, 46], outline: false });
    expect(shapes[3]!.icon).toBeUndefined();
    expect(shapes[3]!.outline).toBeUndefined();
    // On a card: at its left, centred down it, with its box drawn.
    const cards = visioExport('Lab', [pageOf([{ ...a, width: 180, height: 60 } as TopoNode], [], { nodeStyle: 'card' })]);
    expect(cards.pages[0]!.shapes[0]).toMatchObject({ icon: [10, 15, 30, 30], outline: true });
  });

  it('sends imported artwork once as a picture, and none with a stencil device as its built-in class when vendor-safe', () => {
    const url = 'data:image/svg+xml;base64,PHN2Zy8+';
    const art = device('s', 0, 0, { deviceType: 'custom-image', imageDataUrl: url, iconRef: 'lib-1', stencilLicence: 'Example licence' });
    const again = device('t', 400, 0, { deviceType: 'firewall', imageDataUrl: url });
    const plain = visioDrawing(visioExport('Lab', [pageOf([art, again], [])])) as ReturnType<typeof visioExport>;
    expect(plain.images).toEqual([{ id: 'image-1', dataUrl: url }]);
    expect(plain.pages[0]!.shapes.map((s) => s.image)).toEqual(['image-1', 'image-1']);
    // Each type's glyph goes too, for the file to draw where a picture does not paint.
    expect(plain.glyphs!.map((g) => g.deviceType)).toEqual(['custom-image', 'firewall']);
    expect(JSON.stringify(plain)).not.toMatch(/lib-1|Example licence/);

    const safe = visioDrawing(visioExport('Lab', [pageOf([art, again], [])], { vendorSafe: true })) as ReturnType<typeof visioExport>;
    expect(safe.pages[0]!.shapes[0]!.deviceType).toBe('generic');
    expect(safe.images).toEqual([]);
    expect(safe.pages[0]!.shapes.every((s) => s.image === undefined)).toBe(true);
    expect(safe.glyphs!.map((g) => g.deviceType)).toEqual(['generic', 'firewall']);
    expect(JSON.stringify(safe)).not.toMatch(/data:image|lib-1|Example licence/);
  });

  it('sends nothing the backend does not declare', () => {
    const a = device('a', 0, 0);
    const b = device('b', 400, 300);
    const out = visioExport('Lab', [pageOf([a, b], [link('ab', 'a', 'b')])]);
    expect(visioDrawing(out)).toEqual(JSON.parse(JSON.stringify(out)));
  });
});

describe('a styled name in Visio', () => {
  it('goes with its face, size, weight, slant and colour, and an unstyled one with none', () => {
    const styled = device('a', 0, 0, { label: 'CORE-1', labelStyle: { font: 'serif', size: 20, bold: true, italic: true, color: '#112233', background: '#ffffff' } });
    const plain = device('b', 300, 0, { label: 'CORE-2' });
    const shapes = visioExport('Lab', [pageOf([styled, plain], [])]).pages[0]!.shapes;
    expect(shapes.find((x) => x.id === 'a')!.font).toEqual({ face: 'Times New Roman', size: 20, bold: true, italic: true, color: '#112233' });
    expect(shapes.find((x) => x.id === 'b')!.font).toBeUndefined();
  });

  it('leaves a note drawn at the size every note is made at to the drawing’s default, as it always was', () => {
    const memo = { id: 'n', type: 'note', position: { x: 0, y: 0 }, width: 200, height: 80, data: { body: 'Window', variant: 'plain', fontSize: 13, locked: false } } as TopoNode;
    expect(visioExport('Lab', [pageOf([memo], [])]).pages[0]!.notes![0]!.font).toBeUndefined();
  });

  it('sends a note in its face', () => {
    const memo = { id: 'n', type: 'note', position: { x: 0, y: 0 }, width: 200, height: 80, data: { body: 'Window', variant: 'plain', fontSize: 16, font: 'mono', textColor: '#aa0000', locked: false } } as TopoNode;
    expect(visioExport('Lab', [pageOf([memo], [])]).pages[0]!.notes![0]!.font).toEqual({ face: 'Consolas', size: 16, color: '#aa0000' });
  });
});

describe('a styled link label in Visio', () => {
  it('goes with its face and the rest of its style, the ports in theirs, and an unstyled link with none', () => {
    const a = device('a', 0, 0);
    const b = device('b', 400, 300);
    const styled = link('ab', 'a', 'b', { labelStyle: { font: 'serif', size: 14, color: '#112233' }, portLabelStyle: { font: 'mono', bold: true } });
    const plain = link('ba', 'b', 'a');
    const out = visioExport('Lab', [pageOf([a, b], [styled, plain])]);
    const [s, p] = out.pages[0]!.links;
    expect(s!.labelFont).toEqual({ face: 'Times New Roman', size: 14, color: '#112233' });
    expect(s!.portFont).toEqual({ face: 'Consolas', bold: true });
    expect(p!.labelFont).toBeUndefined();
    expect(p!.portFont).toBeUndefined();
    expect(visioDrawing(out)).toEqual(JSON.parse(JSON.stringify(out)));
  });
});
