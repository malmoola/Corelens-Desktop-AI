/**
 * The far view: a large page drawn on one canvas.
 *
 * Fitted to the window, a page of five thousand devices shows each of them
 * three pixels across. Drawn as elements, every one of those is ten boxes
 * for the browser to style, lay out, layer and paint on each frame, and
 * every link several more, for a picture in which none of it can be read.
 * So when the devices of a large page are too small to read, or more of
 * them are in the window than can be drawn as elements at speed, the page
 * is drawn here instead: a block per device in its health or its own
 * colour, a line per link, sections as their outlines, on one canvas, with
 * no element for any of them. Zoomed in far enough to read, the elements
 * take over again (see `farWanted`).
 *
 * Everything in this file is arithmetic on the page: what is drawn, where,
 * in which colour, what a point or a box lands on. The canvas element that
 * shows it and the pointer that works it are components/FarView.tsx.
 */
import { getViewportForBounds } from '@xyflow/react';

import { canvasPalette, deviceColor, statusColors, statusMark, type Ground } from '../theme';
import type { TopoEdge, TopoNode } from '../state/store';
import { SHAPE_DEVICE_TYPES, type DeviceNodeData, type HealthStatus, type LinkData } from '../types/domain';
import { lineColourOf } from './drawnLinks';
import type { Padding } from './fitRoom';
import { nameWidth } from './layoutFootprint';
import { cutName } from './nameRoom';
import { groupColour, keyForData, type ColourBy } from './tinting';

/** A page of fewer objects than this is never drawn far: it is drawn as it
 *  always was, at every zoom. Counted before any fan folds, so a page does
 *  not change how it is drawn because the zoom folded some of it away. */
export const FAR_VIEW_MIN = 500;
/** Below this zoom a device's 76 px drawing is under fifteen pixels and
 *  its name, were it still written, under three: a large page is drawn
 *  far. */
export const FAR_VIEW_ZOOM = 0.2;
/** With more devices than this in the window a large page is drawn far at
 *  any zoom, and it is drawn as elements again once fewer than
 *  `FAR_UNCROWD` are: two numbers, so a view that sits at the line does not
 *  go back and forth. */
export const FAR_CROWD = 600;
export const FAR_UNCROWD = 450;
/** The smallest a device is drawn, in screen pixels, however far out. */
export const FAR_MIN_PX = 3;
/** The smallest a device that is down or warning is drawn. */
export const FAR_ALARM_PX = 6;
/** From this height on screen a block has its name written under it. */
export const FAR_NAME_PX = 26;
/** The smallest a name is written, in screen pixels. */
export const FAR_NAME_TEXT = 9;
/** A press within this many screen pixels of a device is on it. */
export const FAR_REACH_PX = 5;

export interface View {
  x: number;
  y: number;
  zoom: number;
}

/**
 * Whether a page is drawn far.
 *
 * `count` is the page's objects, `inWindow` those drawn that the window
 * shows, `far` what the page is drawn as now.
 */
export function farWanted(ask: { count: number; zoom: number; inWindow: number; far: boolean }): boolean {
  if (ask.count < FAR_VIEW_MIN) return false;
  if (ask.zoom < FAR_VIEW_ZOOM) return true;
  return ask.inWindow > (ask.far ? FAR_UNCROWD : FAR_CROWD);
}

/** The view that fits a box of the page into a window of this size, as
 *  React Flow's own fit does it: the same padding, never closer than
 *  `maxZoom`. */
export function fitFor(
  bounds: { x: number; y: number; width: number; height: number },
  width: number,
  height: number,
  padding: Padding = 0.1,
  maxZoom = 2,
  minZoom = 0.01,
): View {
  return getViewportForBounds(bounds, width, height, minZoom, maxZoom, padding);
}

type Placed = Pick<TopoNode, 'position' | 'width' | 'height' | 'measured'>;

const widthOf = (n: Placed) => n.width ?? n.measured?.width ?? 76;
const heightOf = (n: Placed) => n.height ?? n.measured?.height ?? 76;

/** The box round a list of objects, or null for none. */
export function boundsOf(nodes: readonly Placed[]): { x: number; y: number; width: number; height: number } | null {
  if (nodes.length === 0) return null;
  let x1 = Infinity;
  let y1 = Infinity;
  let x2 = -Infinity;
  let y2 = -Infinity;
  for (const n of nodes) {
    if (n.position.x < x1) x1 = n.position.x;
    if (n.position.y < y1) y1 = n.position.y;
    const r = n.position.x + widthOf(n);
    const b = n.position.y + heightOf(n);
    if (r > x2) x2 = r;
    if (b > y2) y2 = b;
  }
  return { x: x1, y: y1, width: x2 - x1, height: y2 - y1 };
}

/** What an object is drawn as, far out. */
export type FarKind = 'device' | 'area' | 'shape' | 'text' | 'note';

export interface FarDevice {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  kind: FarKind;
  /** The colour of its block: its health where it has one to show,
   *  otherwise its own. */
  colour: string;
  /** Down or warning: drawn larger, last, and ringed. */
  alarm: boolean;
  selected: boolean;
  /** Faded by a filter, a focus or a highlight on something else. */
  dimmed: boolean;
  /** Lit by a highlight. */
  hit: boolean;
  locked: boolean;
  label: string;
}

export interface FarLink {
  id: string;
  /** Places of its two ends in `FarScene.devices`. */
  a: number;
  b: number;
  colour: string;
  width: number;
  selected: boolean;
  dimmed: boolean;
  /** On a traced path. */
  traced: boolean;
}

export interface FarScene {
  devices: FarDevice[];
  links: FarLink[];
  /** A device's place in `devices`, by id. */
  at: Map<string, number>;
  /** How many of `devices` are devices or notes, not areas or shapes. */
  count: number;
  ground: Ground;
}

export interface FarSceneInput {
  /** The objects drawn, in stacking order, first at the back. */
  nodes: readonly TopoNode[];
  /** The page's links as looked at. One with an end that is not drawn is
   *  left out. */
  edges: readonly TopoEdge[];
  ground: Ground;
  colourBy: ColourBy;
  statusOf: (id: string) => HealthStatus;
  linkStatusOf: (id: string) => HealthStatus;
  /** What a filter or a focus leaves lit; null when nothing is faded. */
  lit: ReadonlySet<string> | null;
  /** What a highlight marks; null when there is none. */
  highlight: ReadonlySet<string> | null;
  /** The device the inspector shows: marked as a selected one is, which
   *  is how a device found by name is pointed at. */
  picked?: string | null;
  /** Whether a link is on a traced path. */
  traced?: (id: string) => boolean;
  /** A traced path is what is lit: every other link steps back. */
  onlyTraced?: boolean;
}

function kindOf(n: TopoNode): FarKind {
  if (n.type === 'note') return 'note';
  const type = (n.data as DeviceNodeData).deviceType;
  if (type === 'zone') return 'area';
  if (type === 'text' || type === 'callout') return 'text';
  return SHAPE_DEVICE_TYPES.has(type) ? 'shape' : 'device';
}

/** The page as the far view draws it. */
export function farScene(input: FarSceneInput): FarScene {
  const { nodes, edges, ground, colourBy, lit, highlight } = input;
  const palette = canvasPalette(ground);
  const devices: FarDevice[] = [];
  const at = new Map<string, number>();
  let count = 0;
  for (const n of nodes) {
    const kind = kindOf(n);
    const d = n.data as DeviceNodeData & { title?: string };
    let colour: string;
    let alarm = false;
    if (kind === 'note') colour = palette.minimapNote;
    else if (kind !== 'device') colour = d.style?.border ?? d.style?.iconColor ?? deviceColor(d.deviceType, ground);
    else {
      const status = input.statusOf(n.id);
      alarm = status === 'down' || status === 'warning';
      const key = colourBy !== 'health' ? keyForData(d, colourBy) : null;
      const own = d.style?.iconColor ?? (key ? groupColour(colourBy, key, ground) : deviceColor(d.deviceType, ground));
      // Health is what the page is watched for: a device that has one to
      // show is drawn in it, unless the page is coloured by something else.
      colour = colourBy === 'health' ? (statusMark(status, ground) ?? own) : alarm ? statusColors(ground)[status] : own;
    }
    if (kind === 'device' || kind === 'note') count += 1;
    at.set(n.id, devices.length);
    devices.push({
      id: n.id,
      x: n.position.x,
      y: n.position.y,
      w: widthOf(n),
      h: heightOf(n),
      kind,
      colour,
      alarm,
      selected: Boolean(n.selected) || n.id === input.picked,
      dimmed: (lit !== null && !lit.has(n.id)) || (highlight !== null && !highlight.has(n.id)),
      hit: highlight !== null && highlight.has(n.id),
      locked: Boolean((n.data as { locked?: boolean }).locked),
      label: d.label ?? d.title ?? '',
    });
  }
  const links: FarLink[] = [];
  const neutral = palette.linkNeutral;
  const colours = statusColors(ground);
  for (const e of edges) {
    const a = at.get(e.source);
    const b = at.get(e.target);
    if (a === undefined || b === undefined) continue;
    const data = (e.data ?? {}) as Partial<LinkData>;
    const status = input.linkStatusOf(e.id);
    const traced = input.traced ? input.traced(e.id) : false;
    links.push({
      id: e.id,
      a,
      b,
      colour: traced ? palette.pathTrace : (lineColourOf(data, ground) ?? (status === 'unknown' ? neutral : colours[status])),
      width: data.width ?? 2,
      selected: Boolean(e.selected),
      dimmed: (lit !== null && !(lit.has(e.source) && lit.has(e.target))) || (Boolean(input.onlyTraced) && !traced),
      traced,
    });
  }
  return { devices, links, at, count, ground };
}

/** How many of the objects the window shows, counted no further than one
 *  past `stopAt`: the answer is only ever compared with a line. */
export function countInWindow(nodes: readonly Placed[], view: View, width: number, height: number, stopAt = FAR_CROWD): number {
  const x1 = -view.x / view.zoom;
  const y1 = -view.y / view.zoom;
  const x2 = (width - view.x) / view.zoom;
  const y2 = (height - view.y) / view.zoom;
  let n = 0;
  for (const d of nodes) {
    const { x, y } = d.position;
    if (x > x2 || y > y2 || x + widthOf(d) < x1 || y + heightOf(d) < y1) continue;
    n += 1;
    if (n > stopAt) break;
  }
  return n;
}

/**
 * Whether the page is asked to be drawn far under this view: `farWanted`
 * with the window's devices counted only when the zoom has not already
 * answered. `large` is whether the page holds `FAR_VIEW_MIN` objects or
 * more, `nodes` those of them that are drawn (a folded fan's are not),
 * `far` what the page is drawn as now.
 */
export function farAsked(large: boolean, nodes: readonly Placed[], view: View, width: number, height: number, far: boolean): boolean {
  if (!large) return false;
  if (view.zoom < FAR_VIEW_ZOOM) return true;
  const line = far ? FAR_UNCROWD : FAR_CROWD;
  return farWanted({ count: FAR_VIEW_MIN, zoom: view.zoom, inWindow: countInWindow(nodes, view, width, height, line), far });
}

/** The side of a device's block on screen: its own size at this zoom, and
 *  never under the least that can be seen. */
function blockSide(d: FarDevice, size: number, zoom: number): number {
  return Math.max(size * zoom, d.alarm ? FAR_ALARM_PX : FAR_MIN_PX);
}

/**
 * The object a point of the page lands on: the topmost device, note or
 * shape whose block, as drawn, the point is within `reach` screen pixels
 * of. An area is a backdrop and is never landed on: a press inside one is a
 * press on the canvas.
 */
export function deviceAt(scene: FarScene, x: number, y: number, zoom: number, reach = FAR_REACH_PX): FarDevice | null {
  const r = reach / zoom;
  let best: FarDevice | null = null;
  let bestD = Infinity;
  for (let i = scene.devices.length - 1; i >= 0; i -= 1) {
    const d = scene.devices[i]!;
    if (d.kind === 'area') continue;
    // The block as drawn, which is larger than the device where that is
    // under the least a block is drawn at.
    const w = blockSide(d, d.w, zoom) / zoom;
    const h = blockSide(d, d.h, zoom) / zoom;
    const cx = d.x + d.w / 2;
    const cy = d.y + d.h / 2;
    const dx = Math.max(0, Math.abs(x - cx) - w / 2);
    const dy = Math.max(0, Math.abs(y - cy) - h / 2);
    if (dx > r || dy > r) continue;
    const dist = Math.hypot(dx, dy);
    // Inside a block: the topmost one wins. Near several: the nearest.
    if (dist === 0) return d;
    if (dist < bestD) {
      best = d;
      bestD = dist;
    }
  }
  return best;
}

/** The objects a box of the page touches, areas left out unless the box
 *  holds the whole of one: a box drawn inside a section is drawn over what
 *  stands in it, not over the section. */
export function devicesInBox(scene: FarScene, box: { x: number; y: number; width: number; height: number }): string[] {
  const x2 = box.x + box.width;
  const y2 = box.y + box.height;
  const out: string[] = [];
  for (const d of scene.devices) {
    if (d.kind === 'area') {
      if (d.x >= box.x && d.y >= box.y && d.x + d.w <= x2 && d.y + d.h <= y2) out.push(d.id);
      continue;
    }
    if (d.x < x2 && d.y < y2 && d.x + d.w > box.x && d.y + d.h > box.y) out.push(d.id);
  }
  return out;
}

/** Each link as the far view draws it: a straight line between the middles
 *  of its two ends, with the box it lies in. What a selection box or a
 *  lasso is tried against far out, where no link has a path of its own. */
export function farLines(scene: FarScene): { id: string; points: { x: number; y: number }[]; bounds: { minX: number; minY: number; maxX: number; maxY: number } }[] {
  return scene.links.map((l) => {
    const a = scene.devices[l.a]!;
    const b = scene.devices[l.b]!;
    const p = { x: a.x + a.w / 2, y: a.y + a.h / 2 };
    const q = { x: b.x + b.w / 2, y: b.y + b.h / 2 };
    return { id: l.id, points: [p, q], bounds: { minX: Math.min(p.x, q.x), minY: Math.min(p.y, q.y), maxX: Math.max(p.x, q.x), maxY: Math.max(p.y, q.y) } };
  });
}

/** The part of a 2D canvas the far view draws with. */
export interface FarPen {
  fillStyle: string | CanvasGradient | CanvasPattern;
  strokeStyle: string | CanvasGradient | CanvasPattern;
  lineWidth: number;
  globalAlpha: number;
  font: string;
  textAlign: CanvasTextAlign;
  textBaseline: CanvasTextBaseline;
  beginPath(): void;
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  rect(x: number, y: number, w: number, h: number): void;
  stroke(): void;
  fill(): void;
  fillRect(x: number, y: number, w: number, h: number): void;
  strokeRect(x: number, y: number, w: number, h: number): void;
  fillText(text: string, x: number, y: number, maxWidth?: number): void;
  /** How wide a text is in the pen's font, where the pen can say. */
  measureText?(text: string): { width: number };
  setLineDash(segments: number[]): void;
}

/** The names cut for the room they last had: a view that pans writes the
 *  same names in the same room on every frame. The room is counted in
 *  steps, so a zoom cuts a name again only when it has passed one. */
const cutFor = new Map<string, { at: string; text: string }>();
const ROOM_STEP = 6;

/** A name as the far view writes it in `room` pixels at `size`. */
export function farName(label: string, room: number, size: number, measure: (text: string) => number): string {
  const steps = Math.floor(room / ROOM_STEP);
  const at = `${steps}|${Math.round(size * 4)}`;
  const kept = cutFor.get(label);
  if (kept && kept.at === at) return kept.text;
  const text = cutName(label, steps * ROOM_STEP, size, (t) => measure(t));
  if (cutFor.size > 4000) cutFor.clear();
  cutFor.set(label, { at, text });
  return text;
}

export interface FarPaintOptions {
  /** The ink names are written in, and the colour of a selection. */
  ink: string;
  selection: string;
  /** Caught by a selection box being drawn: marked as selected. */
  caught?: ReadonlySet<string> | null;
  /** Drawn as elements already, so not drawn here: the devices handed
   *  over so far while the elements take the page back. */
  elements?: ReadonlySet<string> | null;
  /** Where a drag has the devices it carries. */
  moved?: ReadonlyMap<string, { x: number; y: number }> | null;
}

export interface FarPainted {
  devices: number;
  links: number;
  names: number;
}

const FADED = 0.22;
/** Names are written for no more blocks than this in one picture. */
const MAX_NAMES = 400;

/**
 * Draws the scene as the window shows it under `view`. `width` and
 * `height` are the window's, in the pen's own units. What is out of the
 * window is not drawn. Answers with what it drew.
 */
export function paintFar(pen: FarPen, scene: FarScene, view: View, width: number, height: number, opts: FarPaintOptions): FarPainted {
  const { zoom } = view;
  const { devices, links } = scene;
  const moved = opts.moved ?? null;
  const elements = opts.elements ?? null;
  const caught = opts.caught ?? null;
  const n = devices.length;
  // Each object's middle on screen, once: the links and the blocks both
  // draw from it.
  const cx = new Float32Array(n);
  const cy = new Float32Array(n);
  for (let i = 0; i < n; i += 1) {
    const d = devices[i]!;
    const p = moved?.get(d.id);
    cx[i] = ((p ? p.x : d.x) + d.w / 2) * zoom + view.x;
    cy[i] = ((p ? p.y : d.y) + d.h / 2) * zoom + view.y;
  }
  const out: FarPainted = { devices: 0, links: 0, names: 0 };

  // Sections and shapes, at the back: their outline, and a wash of it.
  for (let i = 0; i < n; i += 1) {
    const d = devices[i]!;
    if (d.kind !== 'area' && d.kind !== 'shape') continue;
    if (elements?.has(d.id)) continue;
    const w = d.w * zoom;
    const h = d.h * zoom;
    const x = cx[i]! - w / 2;
    const y = cy[i]! - h / 2;
    if (x > width || y > height || x + w < 0 || y + h < 0) continue;
    pen.globalAlpha = d.dimmed ? FADED * 0.4 : 0.07;
    pen.fillStyle = d.colour;
    pen.fillRect(x, y, w, h);
    pen.globalAlpha = d.dimmed ? FADED : 0.8;
    pen.strokeStyle = d.selected || caught?.has(d.id) ? opts.selection : d.colour;
    pen.lineWidth = d.selected || caught?.has(d.id) ? 2 : 1;
    pen.strokeRect(x, y, w, h);
    // A section's name, where there is room to write it.
    if (d.kind === 'area' && d.label && w > 70 && h > 18 && out.names < MAX_NAMES) {
      pen.globalAlpha = d.dimmed ? FADED : 0.9;
      pen.fillStyle = opts.ink;
      pen.font = '600 11px system-ui, sans-serif';
      pen.textAlign = 'left';
      pen.textBaseline = 'top';
      pen.fillText(d.label, Math.max(x, 0) + 5, Math.max(y, 0) + 4, w - 10);
      out.names += 1;
    }
    out.devices += 1;
  }

  // The links: one path per colour and weight, so six thousand lines are a
  // few dozen strokes.
  const groups = new Map<string, number[]>();
  for (let k = 0; k < links.length; k += 1) {
    const l = links[k]!;
    const ax = cx[l.a]!;
    const ay = cy[l.a]!;
    const bx = cx[l.b]!;
    const by = cy[l.b]!;
    if ((ax < 0 && bx < 0) || (ay < 0 && by < 0) || (ax > width && bx > width) || (ay > height && by > height)) continue;
    if (elements && elements.has(devices[l.a]!.id) && elements.has(devices[l.b]!.id)) continue;
    const key = `${l.selected ? opts.selection : l.colour}|${l.dimmed ? 1 : 0}|${l.selected || l.traced ? 2 : l.width >= 4 ? 1 : 0}`;
    let g = groups.get(key);
    if (!g) {
      g = [];
      groups.set(key, g);
    }
    g.push(k);
  }
  pen.setLineDash([]);
  for (const [key, members] of groups) {
    const [colour, dim, weight] = key.split('|') as [string, string, string];
    pen.globalAlpha = dim === '1' ? FADED : weight === '2' ? 1 : 0.75;
    pen.strokeStyle = colour;
    pen.lineWidth = weight === '2' ? Math.max(2, 3 * zoom) : Math.max(1, (weight === '1' ? 4 : 2) * zoom);
    pen.beginPath();
    for (const k of members) {
      const l = links[k]!;
      pen.moveTo(cx[l.a]!, cy[l.a]!);
      pen.lineTo(cx[l.b]!, cy[l.b]!);
    }
    pen.stroke();
    out.links += members.length;
  }

  // The devices: every block of one colour in one fill. Those down or
  // warning after the rest, so a quiet neighbour never covers one.
  const named: number[] = [];
  for (const pass of [false, true]) {
    const fills = new Map<string, number[]>();
    for (let i = 0; i < n; i += 1) {
      const d = devices[i]!;
      if (d.kind === 'area' || d.kind === 'shape' || d.alarm !== pass) continue;
      if (elements?.has(d.id)) continue;
      const w = blockSide(d, d.w, zoom);
      const h = blockSide(d, d.h, zoom);
      const x = cx[i]! - w / 2;
      const y = cy[i]! - h / 2;
      if (x > width || y > height || x + w < 0 || y + h < 0) continue;
      const key = `${d.colour}|${d.dimmed ? 1 : 0}`;
      let g = fills.get(key);
      if (!g) {
        g = [];
        fills.set(key, g);
      }
      g.push(i);
      if (d.kind !== 'text' && d.h * zoom >= FAR_NAME_PX && d.label) named.push(i);
    }
    for (const [key, members] of fills) {
      const [colour, dim] = key.split('|') as [string, string];
      pen.globalAlpha = dim === '1' ? FADED : 1;
      pen.fillStyle = colour;
      pen.beginPath();
      for (const i of members) {
        const d = devices[i]!;
        const w = blockSide(d, d.w, zoom);
        const h = blockSide(d, d.h, zoom);
        // Text is a line of writing, not a block: a bar where it runs.
        if (d.kind === 'text') pen.rect(cx[i]! - w / 2, cy[i]! - Math.max(1, h / 6), w, Math.max(2, h / 3));
        else pen.rect(cx[i]! - w / 2, cy[i]! - h / 2, w, h);
      }
      pen.fill();
      out.devices += members.length;
    }
  }

  // Rings: what is down or warning, what a highlight marks, and over them
  // what is selected or caught by the box being drawn.
  pen.globalAlpha = 1;
  for (let i = 0; i < n; i += 1) {
    const d = devices[i]!;
    if (d.kind === 'area' || d.kind === 'shape') continue;
    const chosen = d.selected || (caught !== null && caught.has(d.id));
    if (!chosen && !d.hit && !(d.alarm && !d.dimmed)) continue;
    if (elements?.has(d.id)) continue;
    const w = blockSide(d, d.w, zoom);
    const h = blockSide(d, d.h, zoom);
    const x = cx[i]! - w / 2;
    const y = cy[i]! - h / 2;
    if (x > width || y > height || x + w < 0 || y + h < 0) continue;
    const gap = chosen ? 2.5 : 1.5;
    pen.strokeStyle = chosen || d.hit ? opts.selection : d.colour;
    pen.lineWidth = chosen ? 2 : 1;
    pen.strokeRect(x - gap, y - gap, w + 2 * gap, h + 2 * gap);
  }

  // Names, where the blocks have grown large enough to carry them: the view
  // zoomed in by hand, before the elements have taken the page back.
  if (named.length > 0 && named.length <= MAX_NAMES) {
    pen.fillStyle = opts.ink;
    // Never under nine pixels of the screen, which is what the port labels
    // of a page drawn as elements are kept at. A name longer than its room
    // is written with its middle left out: squeezed into the room, as the
    // canvas does by itself, its letters were too narrow to read.
    const size = Math.max(FAR_NAME_TEXT, Math.min(12, 12 * zoom));
    const room = Math.max(60, 190 * zoom);
    pen.font = `${size}px system-ui, sans-serif`;
    pen.textAlign = 'center';
    pen.textBaseline = 'top';
    const measure = pen.measureText ? (text: string) => pen.measureText!(text).width : (text: string) => nameWidth(text, size);
    for (const i of named) {
      const d = devices[i]!;
      pen.globalAlpha = d.dimmed ? FADED : 0.9;
      pen.fillText(farName(d.label, room, size, measure), cx[i]!, cy[i]! + (d.h * zoom) / 2 + 3, room);
      out.names += 1;
    }
  }
  pen.globalAlpha = 1;
  return out;
}

/** The devices the window shows, nearest its middle first: the order the
 *  elements take the page back in. */
export function nearestInWindow(nodes: readonly TopoNode[], view: View, width: number, height: number, margin = 0): string[] {
  const x1 = (-view.x - margin) / view.zoom;
  const y1 = (-view.y - margin) / view.zoom;
  const x2 = (width - view.x + margin) / view.zoom;
  const y2 = (height - view.y + margin) / view.zoom;
  const mx = (x1 + x2) / 2;
  const my = (y1 + y2) / 2;
  const found: { id: string; d: number }[] = [];
  for (const n of nodes) {
    const w = widthOf(n);
    const h = heightOf(n);
    const { x, y } = n.position;
    if (x > x2 || y > y2 || x + w < x1 || y + h < y1) continue;
    found.push({ id: n.id, d: Math.hypot(x + w / 2 - mx, y + h / 2 - my) });
  }
  found.sort((a, b) => a.d - b.d);
  return found.map((f) => f.id);
}
