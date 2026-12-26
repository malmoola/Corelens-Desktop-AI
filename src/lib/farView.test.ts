import { describe, expect, it } from 'vitest';

import {
  FAR_ALARM_PX,
  FAR_CROWD,
  FAR_MIN_PX,
  FAR_NAME_TEXT,
  FAR_UNCROWD,
  FAR_VIEW_MIN,
  farName,
  FAR_VIEW_ZOOM,
  boundsOf,
  countInWindow,
  deviceAt,
  devicesInBox,
  farAsked,
  farScene,
  farWanted,
  fitFor,
  nearestInWindow,
  paintFar,
  type FarPen,
  type FarSceneInput,
} from './farView';
import type { TopoEdge, TopoNode } from '../state/store';
import { canvasPalette, statusColors } from '../theme';
import type { HealthStatus } from '../types/domain';

const device = (id: string, x: number, y: number, more: Record<string, unknown> = {}, type = 'access-switch'): TopoNode =>
  ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType: type, ...more } }) as unknown as TopoNode;
const link = (a: string, b: string, data: Record<string, unknown> = {}): TopoEdge => ({ id: `${a}-${b}`, source: a, target: b, data }) as unknown as TopoEdge;

/** A grid of devices, a hundred page units apart. */
const grid = (cols: number, rows: number): TopoNode[] =>
  Array.from({ length: cols * rows }, (_, i) => device(`d${i}`, (i % cols) * 100, Math.floor(i / cols) * 100));

const scene = (nodes: TopoNode[], edges: TopoEdge[] = [], more: Partial<FarSceneInput> = {}) =>
  farScene({
    nodes,
    edges,
    ground: 'dark',
    colourBy: 'health',
    statusOf: () => 'unknown',
    linkStatusOf: () => 'unknown',
    lit: null,
    highlight: null,
    ...more,
  });

/** A pen that keeps what it was asked to draw. */
function recorder() {
  const calls: { op: string; args: number[]; fill: string; stroke: string; alpha: number; text?: string }[] = [];
  const pen = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    globalAlpha: 1,
    font: '',
    textAlign: 'left',
    textBaseline: 'top',
  } as unknown as FarPen;
  const note = (op: string, args: number[], text?: string) =>
    calls.push({ op, args, fill: String(pen.fillStyle), stroke: String(pen.strokeStyle), alpha: pen.globalAlpha, text });
  pen.beginPath = () => note('beginPath', []);
  pen.moveTo = (x, y) => note('moveTo', [x, y]);
  pen.lineTo = (x, y) => note('lineTo', [x, y]);
  pen.rect = (x, y, w, h) => note('rect', [x, y, w, h]);
  pen.stroke = () => note('stroke', []);
  pen.fill = () => note('fill', []);
  pen.fillRect = (x, y, w, h) => note('fillRect', [x, y, w, h]);
  pen.strokeRect = (x, y, w, h) => note('strokeRect', [x, y, w, h]);
  pen.fillText = (text, x, y) => note('fillText', [x, y], text);
  pen.setLineDash = () => {};
  return { pen, calls };
}
const paint = { ink: '#fff', selection: '#0af' };

describe('when a page is drawn far', () => {
  it('never draws a page of fewer objects than the line far, however far out', () => {
    expect(farWanted({ count: FAR_VIEW_MIN - 1, zoom: 0.01, inWindow: FAR_VIEW_MIN - 1, far: false })).toBe(false);
    expect(farAsked(false, grid(20, 20), { x: 0, y: 0, zoom: 0.01 }, 1200, 800, false)).toBe(false);
  });

  it('draws a large page far below the zoom its devices can be read at', () => {
    expect(farWanted({ count: 1000, zoom: FAR_VIEW_ZOOM - 0.01, inWindow: 10, far: false })).toBe(true);
    expect(farWanted({ count: 1000, zoom: FAR_VIEW_ZOOM, inWindow: 10, far: false })).toBe(false);
  });

  it('draws it far with more devices in the window than elements are quick for, and holds on until clearly fewer', () => {
    const at = (inWindow: number, far: boolean) => farWanted({ count: 5000, zoom: 0.3, inWindow, far });
    expect(at(FAR_CROWD + 1, false)).toBe(true);
    expect(at(FAR_CROWD, false)).toBe(false);
    // Between the two lines it stays as it is.
    expect(at(FAR_UNCROWD + 1, true)).toBe(true);
    expect(at(FAR_UNCROWD + 1, false)).toBe(false);
    expect(at(FAR_UNCROWD, true)).toBe(false);
  });

  it('counts what the window shows, and no further than it needs to', () => {
    const nodes = grid(40, 40);
    // The window at 100 % shows the top-left twelve by eight.
    expect(countInWindow(nodes, { x: 0, y: 0, zoom: 1 }, 1200, 800)).toBe(12 * 8 + 12 + 8 + 1);
    expect(countInWindow(nodes, { x: 0, y: 0, zoom: 0.2 }, 1200, 800, 50)).toBe(51);
    // Moved off the page, nothing.
    expect(countInWindow(nodes, { x: 5000, y: 0, zoom: 1 }, 1200, 800)).toBe(0);
  });

  it('asks the zoom first and the window after', () => {
    const nodes = grid(40, 40);
    expect(farAsked(true, nodes, { x: 0, y: 0, zoom: 0.1 }, 1200, 800, false)).toBe(true);
    expect(farAsked(true, nodes, { x: 0, y: 0, zoom: 1 }, 1200, 800, false)).toBe(false);
    // At 0.2 the window holds all sixteen hundred.
    expect(farAsked(true, nodes, { x: 0, y: 0, zoom: 0.2 }, 1200, 800, false)).toBe(true);
    // At 0.3 it holds 40 by 27, more than the line, though each could be read.
    expect(farAsked(true, nodes, { x: 0, y: 0, zoom: 0.3 }, 1200, 800, false)).toBe(true);
    expect(farAsked(true, nodes, { x: 0, y: 0, zoom: 0.6 }, 1200, 800, true)).toBe(false);
  });
});

describe('fitting from the document', () => {
  it('boxes a list of objects, by the sizes they have', () => {
    expect(boundsOf([])).toBeNull();
    expect(boundsOf([device('a', 10, 20), device('b', 300, -40)])).toEqual({ x: 10, y: -40, width: 366, height: 136 });
    const sized = { position: { x: 0, y: 0 }, measured: { width: 200, height: 50 } } as TopoNode;
    expect(boundsOf([sized])).toEqual({ x: 0, y: 0, width: 200, height: 50 });
  });

  it('puts the box in the middle of the window, inside the padding, no closer than asked', () => {
    const view = fitFor({ x: 0, y: 0, width: 10000, height: 5000 }, 1000, 800, 0.1, 2);
    // The middle of the box at the middle of the window.
    expect(5000 * view.zoom + view.x).toBeCloseTo(500, 3);
    expect(2500 * view.zoom + view.y).toBeCloseTo(400, 3);
    // All of it inside, with room left over at the sides.
    expect(10000 * view.zoom).toBeLessThan(1000);
    expect(10000 * view.zoom).toBeGreaterThan(700);
    // Two devices side by side are not blown up past the ceiling.
    expect(fitFor({ x: 0, y: 0, width: 200, height: 76 }, 1000, 800, 0.1, 2).zoom).toBe(2);
  });
});

describe('the scene', () => {
  const status: Record<string, HealthStatus> = { up: 'healthy', down: 'down', warn: 'warning' };
  const nodes = [
    device('zone', -50, -50, { label: 'Hall' }, 'zone'),
    device('up', 0, 0),
    device('down', 100, 0),
    device('warn', 200, 0),
    device('quiet', 300, 0),
    device('own', 400, 0, { style: { iconColor: '#123456' } }),
  ];
  const statusOf = (id: string) => status[id] ?? 'unknown';

  it('gives each device its health, where it has one, and its own colour otherwise', () => {
    const s = scene(nodes, [], { statusOf });
    const colours = statusColors('dark');
    const by = (id: string) => s.devices[s.at.get(id)!]!;
    expect(by('up').colour).toBe(colours.healthy);
    expect(by('down').colour).toBe(colours.down);
    expect(by('warn').colour).toBe(colours.warning);
    expect(by('down').alarm).toBe(true);
    expect(by('up').alarm).toBe(false);
    expect(by('own').colour).toBe('#123456');
    expect(by('quiet').colour).not.toBe(colours.healthy);
    expect(by('zone').kind).toBe('area');
    // Sections are not counted among the devices.
    expect(s.count).toBe(5);
  });

  it('keeps a device that is down in its alarm colour when the page is coloured by something else', () => {
    const s = scene(nodes, [], { statusOf, colourBy: 'vendor' });
    const colours = statusColors('dark');
    expect(s.devices[s.at.get('down')!]!.colour).toBe(colours.down);
    expect(s.devices[s.at.get('up')!]!.colour).not.toBe(colours.healthy);
  });

  it('carries selection, the dimming of a filter and of a highlight', () => {
    const picked = nodes.map((n) => (n.id === 'up' ? { ...n, selected: true } : n));
    const s = scene(picked, [link('up', 'down'), link('warn', 'quiet')], { lit: new Set(['up', 'down']), highlight: new Set(['up']) });
    const by = (id: string) => s.devices[s.at.get(id)!]!;
    expect(by('up').selected).toBe(true);
    expect(by('up').dimmed).toBe(false);
    expect(by('up').hit).toBe(true);
    expect(by('down').dimmed).toBe(true);
    expect(by('warn').dimmed).toBe(true);
    expect(s.links.map((l) => l.dimmed)).toEqual([false, true]);
  });

  it('draws a link in its health, a traced one as the path, and leaves out one with an end that is not drawn', () => {
    const edges = [link('up', 'down'), link('warn', 'quiet'), link('quiet', 'gone')];
    const s = scene(nodes, edges, {
      linkStatusOf: (id) => (id === 'up-down' ? 'down' : 'unknown'),
      traced: (id) => id === 'warn-quiet',
      onlyTraced: true,
    });
    expect(s.links).toHaveLength(2);
    expect(s.links[0]!.colour).toBe(statusColors('dark').down);
    expect(s.links[1]!.colour).toBe(canvasPalette('dark').pathTrace);
    expect(s.links[1]!.traced).toBe(true);
    // Lit by a path, the links it does not cross step back.
    expect(s.links.map((l) => l.dimmed)).toEqual([true, false]);
  });
});

describe('what a point and a box land on', () => {
  const nodes = [device('zone', -100, -100, {}, 'zone'), device('a', 0, 0), device('b', 1000, 0), device('c', 1030, 0)];
  nodes[0] = { ...nodes[0]!, width: 2000, height: 600 } as TopoNode;
  const s = scene(nodes);

  it('lands on a device from inside its block, and from a few pixels off it', () => {
    expect(deviceAt(s, 38, 38, 0.05)?.id).toBe('a');
    // At 5 % the device is under four pixels across: five pixels from its
    // edge is a hundred page units.
    expect(deviceAt(s, 76 + 90, 38, 0.05)?.id).toBe('a');
    expect(deviceAt(s, 76 + 200, 38, 0.05)).toBeNull();
  });

  it('lands on the topmost of two that overlap, and the nearest of two it is between', () => {
    expect(deviceAt(s, 1050, 38, 1)?.id).toBe('c');
    expect(deviceAt(s, 1010, 38, 1)?.id).toBe('b');
    // Between a and b, closer to b.
    expect(deviceAt(s, 940, 38, 0.05)?.id).toBe('b');
  });

  it('never lands on a section: a press inside one is a press on the canvas', () => {
    expect(deviceAt(s, 500, 300, 0.5)).toBeNull();
  });

  it('reaches as far as the block is drawn, which is never under the least', () => {
    // At 1 % a device is 0.76 px; it is drawn three across, and found there.
    const alone = scene([device('a', 0, 0)]);
    const off = (FAR_MIN_PX / 2 + 4) / 0.01;
    expect(deviceAt(alone, 38 + off, 38, 0.01)?.id).toBe('a');
    const further = (FAR_ALARM_PX / 2 + 4) / 0.01;
    expect(deviceAt(alone, 38 + further, 38, 0.01)).toBeNull();
    // One that is down is drawn larger, and found as far as it is drawn.
    const alarm = scene([device('a', 0, 0)], [], { statusOf: () => 'down' });
    expect(deviceAt(alarm, 38 + further, 38, 0.01)?.id).toBe('a');
  });

  it('catches what a box touches, and a section only when the box holds all of it', () => {
    expect(devicesInBox(s, { x: -10, y: -10, width: 50, height: 50 })).toEqual(['a']);
    expect(devicesInBox(s, { x: 900, y: 10, width: 140, height: 10 })).toEqual(['b', 'c']);
    expect(devicesInBox(s, { x: 200, y: 200, width: 100, height: 100 })).toEqual([]);
    expect(devicesInBox(s, { x: -200, y: -200, width: 2400, height: 900 })).toEqual(['zone', 'a', 'b', 'c']);
  });
});

describe('the picture', () => {
  it('draws every device in the window as one block and every link as one line, a fill per colour', () => {
    const nodes = grid(30, 30);
    const edges = nodes.slice(1).map((n, i) => link(nodes[i]!.id, n.id));
    const s = scene(nodes, edges);
    const { pen, calls } = recorder();
    const out = paintFar(pen, s, { x: 0, y: 0, zoom: 0.25 }, 800, 800, paint);
    expect(out.devices).toBe(900);
    expect(out.links).toBe(899);
    expect(calls.filter((c) => c.op === 'rect')).toHaveLength(900);
    // Nine hundred blocks of one colour: one fill. Their links: one stroke.
    expect(calls.filter((c) => c.op === 'fill')).toHaveLength(1);
    expect(calls.filter((c) => c.op === 'stroke')).toHaveLength(1);
  });

  it('draws nothing that is out of the window', () => {
    const s = scene(grid(30, 30));
    const { pen } = recorder();
    // At 100 % an 800 px window holds nine columns and rows.
    expect(paintFar(pen, s, { x: 0, y: 0, zoom: 1 }, 800, 800, paint).devices).toBe(81);
    expect(paintFar(pen, s, { x: 90000, y: 0, zoom: 1 }, 800, 800, paint).devices).toBe(0);
  });

  it('draws no block smaller than can be seen, and one that is down larger and ringed', () => {
    const nodes = [device('a', 0, 0), device('b', 4000, 0)];
    const s = scene(nodes, [], { statusOf: (id) => (id === 'b' ? 'down' : 'unknown') });
    const { pen, calls } = recorder();
    paintFar(pen, s, { x: 10, y: 10, zoom: 0.01 }, 800, 800, paint);
    const blocks = calls.filter((c) => c.op === 'rect');
    expect(blocks.map((c) => c.args[2])).toEqual([FAR_MIN_PX, FAR_ALARM_PX]);
    const rings = calls.filter((c) => c.op === 'strokeRect');
    expect(rings).toHaveLength(1);
    expect(rings[0]!.stroke).toBe(statusColors('dark').down);
  });

  it('rings what is selected and what a box being drawn has caught, in the selection colour', () => {
    const nodes = [{ ...device('a', 0, 0), selected: true } as TopoNode, device('b', 200, 0), device('c', 400, 0)];
    const { pen, calls } = recorder();
    paintFar(pen, scene(nodes), { x: 0, y: 0, zoom: 0.1 }, 800, 800, { ...paint, caught: new Set(['c']) });
    const rings = calls.filter((c) => c.op === 'strokeRect');
    expect(rings).toHaveLength(2);
    expect(rings.every((c) => c.stroke === paint.selection)).toBe(true);
  });

  it('leaves out what the elements already draw, and a link once both its ends are theirs', () => {
    const nodes = [device('a', 0, 0), device('b', 200, 0), device('c', 400, 0)];
    const s = scene(nodes, [link('a', 'b'), link('b', 'c')]);
    const { pen } = recorder();
    const out = paintFar(pen, s, { x: 0, y: 0, zoom: 0.5 }, 800, 800, { ...paint, elements: new Set(['a', 'b']) });
    expect(out.devices).toBe(1);
    expect(out.links).toBe(1);
  });

  it('draws a device a drag carries where the drag has it, and its links to there', () => {
    const nodes = [device('a', 0, 0), device('b', 200, 0)];
    const s = scene(nodes, [link('a', 'b')]);
    const { pen, calls } = recorder();
    paintFar(pen, s, { x: 0, y: 0, zoom: 1 }, 800, 800, { ...paint, moved: new Map([['b', { x: 300, y: 100 }]]) });
    expect(calls.find((c) => c.op === 'lineTo')!.args).toEqual([338, 138]);
    expect(calls.filter((c) => c.op === 'rect').map((c) => c.args.slice(0, 2))).toEqual([
      [0, 0],
      [300, 100],
    ]);
  });

  it('writes names once the blocks are large enough to carry them, and not before', () => {
    const s = scene([device('core-1', 0, 0), device('core-2', 200, 0)]);
    const far = recorder();
    expect(paintFar(far.pen, s, { x: 0, y: 0, zoom: 0.1 }, 800, 800, paint).names).toBe(0);
    const near = recorder();
    expect(paintFar(near.pen, s, { x: 0, y: 0, zoom: 0.5 }, 800, 800, paint).names).toBe(2);
    expect(near.calls.filter((c) => c.op === 'fillText').map((c) => c.text)).toEqual(['core-1', 'core-2']);
  });

  it('writes a name longer than its room with its middle left out, never under nine pixels', () => {
    const long = 'XQ-S01-BLDG04-FLOOR02-IDF1-ACCESS-STACK-017';
    const s = scene([device('a', 0, 0), device('b', 200, 0)]);
    s.devices[0]!.label = long;
    s.devices[1]!.label = 'FW1';
    const { pen, calls } = recorder();
    const fonts: string[] = [];
    // A pen that says how wide its text is: seven pixels a letter.
    pen.measureText = (text) => ({ width: text.length * 7 });
    const fillText = pen.fillText.bind(pen);
    pen.fillText = (text, x, y, max) => {
      fonts.push(pen.font);
      fillText(text, x, y, max);
    };
    paintFar(pen, s, { x: 0, y: 0, zoom: 0.5 }, 800, 800, paint);
    const [first, second] = calls.filter((c) => c.op === 'fillText').map((c) => c.text!);
    // 190 px of the page at a half: 95 px, thirteen letters of seven.
    expect(first).toMatch(/^XQ-S.*\u2026.*017$/);
    expect(first!.length * 7).toBeLessThanOrEqual(95);
    expect(first!.length).toBeGreaterThanOrEqual(11);
    expect(second).toBe('FW1');
    expect(fonts.every((f) => parseFloat(f) >= FAR_NAME_TEXT)).toBe(true);
    // The same name in the same room is not cut again.
    let asked = 0;
    expect(farName(long, 95, 9, (t) => { asked += 1; return t.length * 7; })).toBe(first);
    expect(asked).toBe(0);
    expect(farName(long, 200, 9, (t) => t.length * 7).length).toBeGreaterThan(first!.length);
  });

  it('draws five thousand devices and their links in a few dozen calls that paint', () => {
    const nodes = grid(100, 50);
    const edges = nodes.slice(1).map((n, i) => link(nodes[i]!.id, n.id));
    const s = scene(nodes, edges, { statusOf: (id) => (id === 'd7' ? 'down' : id.endsWith('3') ? 'healthy' : 'unknown') });
    const { pen, calls } = recorder();
    const out = paintFar(pen, s, { x: 0, y: 0, zoom: 0.1 }, 1000, 500, paint);
    expect(out.devices).toBe(5000);
    expect(calls.filter((c) => c.op === 'fill' || c.op === 'stroke' || c.op === 'strokeRect' || c.op === 'fillRect').length).toBeLessThan(12);
  });
});

describe('the order the elements take the page back in', () => {
  it('is nearest the middle of the window first, and only what the window shows', () => {
    const nodes = grid(20, 20);
    const ids = nearestInWindow(nodes, { x: -500, y: -500, zoom: 1 }, 400, 400);
    // The window is the page from 500 to 900 each way: its middle is 700,
    // and the device whose own middle is nearest stands at 700, 700.
    expect(ids[0]).toBe(`d${7 * 20 + 7}`);
    expect(ids).toHaveLength(25);
    expect(ids).not.toContain('d0');
    // A margin takes in the row and column just outside.
    expect(nearestInWindow(nodes, { x: -500, y: -500, zoom: 1 }, 400, 400, 60).length).toBeGreaterThan(25);
  });
});
