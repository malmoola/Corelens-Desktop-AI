/**
 * The diagram as the Visio export sends it: what the screen draws.
 *
 * Each page is read from the nodes and links as they print — a hidden view
 * is not in the file — and each link runs where the canvas draws it: the
 * same layout, its two ends where it meets its devices, and its corners, or
 * a curve cut into straight pieces no more than a pixel off it. Devices keep
 * their type, the lines written under their name, their colours and what is
 * known about them; links keep their ports, their look and their arrows;
 * sections and notes come along as zones and text.
 *
 * Each device also says where its drawing sits — the glyph above the name,
 * or at a card's left — and the drawing goes with it: each type's glyph
 * once, as SVG, and each imported picture once, by id. With vendor-safe on
 * no picture is sent, and a device drawn from one is sent as the built-in
 * device of its class, with its glyph.
 */
import type { ProjectPage } from '../state/store';
import { SHAPE_DEVICE_TYPES, type DeviceNodeData, type DeviceType, type LinkData, type NoteNodeData } from '../types/domain';
import { t } from '../i18n';
import { boundaryChip } from './boundaries';
import { CARD_ICON, CARD_ICON_LEFT, GLYPH_ICON, GLYPH_ICON_TOP, linkGeometry, sizeOf } from './diagram';
import { glyphMarkup } from './glyphSvg';
import { lineColourOf } from './drawnLinks';
import { centreLines } from './linkLabels';
import { isOrthogonal } from './linkPath';
import { capsFor, kindOf, strokeFor } from './linkStyle';
import { noteBlocks, plainLine } from './noteMarkdown';
import { effectivePage } from './pageRect';
import { printedPage } from './printedPage';
import { vendorSafeNodes } from './thirdPartyArt';
import { deviceColor } from '../theme';
import { NOTE_DEFAULT_SIZE, safeColour, safeSize, visioFace } from './textStyle';
import type { TextFont } from '../types/domain';

/** `VisioDatum` in `src-tauri/src/visio.rs`. */
export interface VisioDatum {
  label: string;
  value: string;
}

/** `VisioFont`: how a shape's name or a note's text is written. Sizes are
 *  in diagram pixels; a face is one of the names `visioFace` gives. */
export interface VisioFont {
  face?: string;
  size?: number;
  bold?: boolean;
  italic?: boolean;
  color?: string;
}

/** `VisioShape`. */
export interface VisioShape {
  id: string;
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  deviceType?: string;
  caption?: string[];
  fill?: string;
  line?: string;
  data?: VisioDatum[];
  /** Where its drawing sits, from its top left: `[x, y, width, height]`. */
  icon?: [number, number, number, number];
  /** Whether its box is drawn: a card's is, a glyph stands without one. */
  outline?: boolean;
  /** The id of the picture it is drawn with, one of `images`. */
  image?: string;
  /** How its name is written, where it is styled. */
  font?: VisioFont;
}

/** `VisioGlyph`: a device type's glyph, as SVG. */
export interface VisioGlyph {
  deviceType: string;
  svg: string;
}

/** `VisioImage`: a picture, as a `data:image/…` URL. */
export interface VisioImage {
  id: string;
  dataUrl: string;
}

/** `VisioLink`. */
export interface VisioLink {
  from: string;
  to: string;
  label: string;
  points: [number, number][];
  sourcePort?: string;
  targetPort?: string;
  sourcePoint?: [number, number];
  targetPoint?: [number, number];
  route?: 'straight' | 'step' | 'curved';
  color?: string;
  weight?: number;
  pattern?: 'solid' | 'dashed' | 'dotted' | 'dash-dot';
  arrows?: 'forward' | 'reverse' | 'both' | 'none';
  double?: boolean;
  data?: VisioDatum[];
  /** How the label is written, where it is styled. */
  labelFont?: VisioFont;
  /** How the ports are written, where they are styled. */
  portFont?: VisioFont;
}

/** `VisioZone`. */
export interface VisioZone {
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  fill?: string;
  line?: string;
}

/** `VisioNote`. */
export interface VisioNote {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
  font?: VisioFont;
}

/** `VisioPage`. */
export interface VisioPage {
  name: string;
  width: number;
  height: number;
  shapes: VisioShape[];
  links: VisioLink[];
  zones?: VisioZone[];
  notes?: VisioNote[];
}

/** A label's style as Visio is told it; nothing when it is not styled, so
 *  an unstyled label keeps the drawing's own default. */
export function visioFont(t: { font?: TextFont; size?: number; bold?: boolean; italic?: boolean; color?: string } | undefined): VisioFont | undefined {
  if (!t) return undefined;
  const out: VisioFont = {};
  const face = visioFace(t.font);
  if (face) out.face = face;
  const size = safeSize(t.size);
  if (size) out.size = size;
  if (t.bold) out.bold = true;
  if (t.italic) out.italic = true;
  const color = safeColour(t.color);
  if (color) out.color = color;
  return Object.keys(out).length ? out : undefined;
}

/** `VisioDrawing`. */
export interface VisioDrawing {
  title: string;
  pages: VisioPage[];
  glyphs?: VisioGlyph[];
  images?: VisioImage[];
}

/** What the pages' devices are drawn with, gathered as they are read. */
interface Art {
  /** Types drawn with their glyph, in the order first met. */
  types: Set<string>;
  /** Picture URL to its id. */
  images: Map<string, string>;
}

/** A page to export: it is read as it prints. */
export type VisioSourcePage = Pick<ProjectPage, 'name' | 'nodes' | 'edges' | 'canvas'>;

/** A page without a sheet is sent at tabloid size, landscape. */
const DESK = { w: 1584, h: 1224 };

/** How far a curve may stray from the straight pieces it is sent as. */
export const CURVE_TOLERANCE = 0.5;

type P = { x: number; y: number };

/** The cubic from `p0` to `p3` as points after `p0`, each piece within
 *  `tol` of the curve: a piece is cut in two until its control points lie
 *  that close to its chord, which bounds the curve's distance from it. */
function flattenCubic(p0: P, p1: P, p2: P, p3: P, tol: number, out: P[], depth = 0): void {
  const dx = p3.x - p0.x;
  const dy = p3.y - p0.y;
  const len = Math.hypot(dx, dy);
  const off = (p: P) => (len < 1e-9 ? Math.hypot(p.x - p0.x, p.y - p0.y) : Math.abs((p.x - p0.x) * dy - (p.y - p0.y) * dx) / len);
  if (depth >= 16 || Math.max(off(p1), off(p2)) <= tol) {
    out.push(p3);
    return;
  }
  const mid = (a: P, b: P) => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });
  const a = mid(p0, p1);
  const b = mid(p1, p2);
  const c = mid(p2, p3);
  const ab = mid(a, b);
  const bc = mid(b, c);
  const m = mid(ab, bc);
  flattenCubic(p0, a, ab, m, tol, out, depth + 1);
  flattenCubic(m, bc, c, p3, tol, out, depth + 1);
}

/** A curved link's path (`M x,y C …` and straight pieces) as the points
 *  it passes through, ends included. */
export function flattenCurve(d: string, tol = CURVE_TOLERANCE): P[] {
  const out: P[] = [];
  let at: P = { x: 0, y: 0 };
  for (const token of d.match(/[MLC][^MLC]*/gi) ?? []) {
    const kind = token[0]!.toUpperCase();
    const n = (token.slice(1).match(/-?\d*\.?\d+(?:e-?\d+)?/gi) ?? []).map(Number);
    if ((kind === 'M' || kind === 'L') && n.length >= 2) {
      at = { x: n[0]!, y: n[1]! };
      out.push(at);
    } else if (kind === 'C' && n.length >= 6) {
      const end = { x: n[4]!, y: n[5]! };
      flattenCubic(at, { x: n[0]!, y: n[1]! }, { x: n[2]!, y: n[3]! }, end, tol, out);
      at = end;
    }
  }
  return out;
}

/** The pattern a link is drawn with, in the words Visio's writer takes. */
function patternOf(data: LinkData): VisioLink['pattern'] {
  const style = data.lineStyle;
  if (style === 'dashed' || style === 'dotted' || style === 'dash-dot') return style;
  const dash = strokeFor(data, 'unknown').dash;
  if (!dash) return style === 'solid' ? 'solid' : undefined;
  const runs = dash.split(/[\s,]+/).map(Number).filter((v) => Number.isFinite(v));
  if (runs.length >= 4) return 'dash-dot';
  return (runs[0] ?? 0) <= 2 ? 'dotted' : 'dashed';
}

function arrowsOf(data: LinkData): VisioLink['arrows'] {
  const caps = capsFor(data);
  const start = caps.start !== 'none';
  const end = caps.end !== 'none';
  return start && end ? 'both' : end ? 'forward' : start ? 'reverse' : 'none';
}

/** Rows of Shape Data: only those with something in them. */
function rows(pairs: [string, string | number | undefined | null][]): VisioDatum[] {
  return pairs
    .map(([label, value]) => ({ label, value: value === undefined || value === null ? '' : String(value).trim() }))
    .filter((r) => r.value !== '');
}

function deviceData(d: DeviceNodeData): VisioDatum[] {
  return rows([
    [t('visio.data.hostname'), d.hostname],
    [t('visio.data.addresses'), (d.addresses ?? []).map((a) => a.address).filter(Boolean).join(', ')],
    [t('visio.data.vendor'), d.vendor],
    [t('visio.data.model'), d.model],
    [t('visio.data.serial'), d.serial],
    [t('visio.data.os'), d.osVersion],
    [t('visio.data.mac'), d.mac],
    [t('visio.data.role'), d.role],
    [t('visio.data.site'), d.site],
    [t('visio.data.rack'), d.rack],
    [t('visio.data.vlan'), d.vlan],
    [t('visio.data.assetTag'), d.assetTag],
  ]);
}

function linkDatum(d: LinkData): VisioDatum[] {
  return rows([
    [t('visio.data.linkKind'), kindOf(d)],
    [t('visio.data.cable'), d.cableType],
    [t('visio.data.cableLength'), d.cableLength],
    [t('visio.data.media'), d.media],
    [t('visio.data.notes'), d.notes],
  ]);
}

/** A `#rrggbb` (or `#rgb`) colour, or nothing. */
function hex(c: string | undefined): string | undefined {
  return c && /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i.test(c.trim()) ? c.trim() : undefined;
}

function page(src: VisioSourcePage, vendorSafe: boolean, art: Art): VisioPage {
  const printed = printedPage(src);
  const sheet = (src.canvas.sheet ?? true) ? effectivePage(src.canvas.sheetRect, printed.nodes) : null;
  const ox = sheet ? sheet.x : 0;
  const oy = sheet ? sheet.y : 0;
  const nodes = vendorSafe ? vendorSafeNodes(printed.nodes) : printed.nodes;
  const nodeStyle = src.canvas.nodeStyle ?? 'glyph';
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const edges = printed.edges;
  // A section or a text a link is drawn to is sent as a shape, so the link
  // has something to be glued to.
  const linked = new Set(edges.flatMap((e) => [e.source, e.target]));
  const round = (v: number) => Math.round(v * 100) / 100;
  const pt = (p: P): [number, number] => [round(p.x - ox), round(p.y - oy)];

  const shapes: VisioShape[] = [];
  const zones: VisioZone[] = [];
  const notes: VisioNote[] = [];
  for (const n of nodes) {
    const { w, h } = sizeOf(n);
    const box = { x: round(n.position.x - ox), y: round(n.position.y - oy), width: round(w), height: round(h) };
    if (n.type === 'note') {
      const d = n.data as NoteNodeData;
      const text = [d.title, ...noteBlocks(d.body ?? '').map((b) => plainLine(b).text)].filter(Boolean).join('\n');
      // The size every note is made at is left to the drawing's default,
      // so a note nobody restyled is written as it always was.
      const font = visioFont({ font: d.font, size: d.fontSize === NOTE_DEFAULT_SIZE ? undefined : d.fontSize, color: d.textColor });
      notes.push({ text, ...box, ...(font ? { font } : {}) });
      continue;
    }
    if (n.type !== 'device') continue;
    const d = n.data as DeviceNodeData;
    if (d.deviceType === 'zone' && !linked.has(n.id)) {
      zones.push({ name: [boundaryChip(d), d.label].filter(Boolean).join(' '), ...box, fill: hex(d.style?.background) ?? '', line: hex(d.style?.border) ?? '' });
      continue;
    }
    if (d.deviceType === 'text' && !linked.has(n.id)) {
      const font = visioFont(d.labelStyle);
      notes.push({ text: d.label ?? '', ...box, ...(font ? { font } : {}) });
      continue;
    }
    const primary = d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '';
    // The lines the canvas writes under the name, and only when it writes
    // them: the address, unless it is the name, and the maintenance mark.
    // Health is live, not part of the drawing.
    const details = d.showDetails && d.deviceType !== 'text';
    const caption = details
      ? [...(primary && primary !== d.label ? [primary] : []), ...(d.maintenance ? [t('deviceNode.inMaintenance')] : [])]
      : [];
    // Where the canvas draws the device's glyph or picture: above the name
    // standing on the page, or at a card's left. A plain shape has none.
    const drawn = !SHAPE_DEVICE_TYPES.has(d.deviceType);
    const glyph = nodeStyle === 'glyph';
    const icon: VisioShape['icon'] = !drawn
      ? undefined
      : glyph
        ? [round(w / 2 - GLYPH_ICON / 2), GLYPH_ICON_TOP, GLYPH_ICON, GLYPH_ICON]
        : [CARD_ICON_LEFT, round(h / 2 - CARD_ICON / 2), CARD_ICON, CARD_ICON];
    let image: string | undefined;
    if (icon && d.imageDataUrl) {
      image = art.images.get(d.imageDataUrl) ?? `image-${art.images.size + 1}`;
      art.images.set(d.imageDataUrl, image);
    }
    // The type's glyph goes even under a picture, so a picture that does
    // not paint still leaves the device drawn.
    if (icon) art.types.add(d.deviceType);
    const nameFont = visioFont(d.labelStyle);
    shapes.push({
      id: n.id,
      name: String(d.label ?? ''),
      ...box,
      deviceType: d.deviceType,
      caption,
      fill: hex(d.style?.background) ?? '',
      line: hex(d.style?.border) ?? hex(d.style?.iconColor) ?? hex(deviceColor(d.deviceType, 'light')) ?? '',
      data: deviceData(d),
      ...(icon ? { icon, outline: !glyph } : {}),
      ...(image ? { image } : {}),
      ...(nameFont ? { font: nameFont } : {}),
    });
  }

  const sent = new Set(shapes.map((s) => s.id));
  const links: VisioLink[] = [];
  for (const e of edges) {
    if (!sent.has(e.source) || !sent.has(e.target)) continue;
    const data = (e.data ?? {}) as LinkData;
    // Visio draws every shape as its box, a diamond or a circle too, so the
    // ends are glued to that box rather than to the outline the canvas has.
    const geometry = linkGeometry(e, byId, nodeStyle, edges, 'box');
    const run = geometry ? (geometry.corners ?? flattenCurve(geometry.path)) : null;
    const stroke = strokeFor(data, 'unknown');
    const labelFont = visioFont(data.labelStyle);
    const portFont = visioFont(data.portLabelStyle);
    links.push({
      from: e.source,
      to: e.target,
      label: centreLines(data).join('\n'),
      // The run between the two ends; repeated points are one point.
      points: (run ?? []).slice(1, -1).filter((p, i, all) => i === 0 || p.x !== all[i - 1]!.x || p.y !== all[i - 1]!.y).map(pt),
      sourcePort: data.sourcePortLabel ?? '',
      targetPort: data.targetPortLabel ?? '',
      ...(geometry ? { sourcePoint: pt(geometry.a), targetPoint: pt(geometry.b) } : {}),
      // How Visio routes it once a device moves: square, straight, or curved.
      route: !geometry ? undefined : geometry.corners === null ? 'curved' : isOrthogonal(data.pathType) ? 'step' : 'straight',
      color: lineColourOf(data, 'light') ?? '',
      weight: stroke.width,
      pattern: patternOf(data),
      arrows: arrowsOf(data),
      double: stroke.double,
      data: linkDatum(data),
      ...(labelFont ? { labelFont } : {}),
      ...(portFont ? { portFont } : {}),
    });
  }

  const width = sheet ? sheet.w : DESK.w;
  const height = sheet ? sheet.h : DESK.h;
  return { name: src.name, width, height, shapes, links, zones, notes };
}

/** The drawing the Visio export sends for these pages. */
export function visioExport(title: string, pages: readonly VisioSourcePage[], options: { vendorSafe?: boolean } = {}): VisioDrawing {
  const art: Art = { types: new Set(), images: new Map() };
  const out = pages.map((p) => page(p, options.vendorSafe ?? false, art));
  // Visio colours a glyph with its shape's line, so the colour here is only
  // what makes it read as SVG.
  const glyphs = [...art.types].map((deviceType) => ({ deviceType, svg: glyphMarkup(deviceType as DeviceType, '#000000') }));
  const images = [...art.images].map(([dataUrl, id]) => ({ id, dataUrl }));
  return { title, pages: out, glyphs, images };
}
