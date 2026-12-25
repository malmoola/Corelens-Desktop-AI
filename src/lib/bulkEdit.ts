/**
 * Editing many objects at once.
 *
 * A crawl of a real network drops dozens of devices on the canvas in one go.
 * Correcting a device type or adding a site tag one node at a time is the kind
 * of work that makes people stop using the tool and go back to Visio.
 *
 * The rule throughout: show what they have in common, and change only what is
 * asked. A field the selection disagrees on reads "mixed" and is left alone
 * until someone sets it — a blank box that silently blanks forty notes is the
 * worst thing a bulk editor can do.
 */
import { SHAPE_DEVICE_TYPES, type DeviceNodeData, type DeviceType, type LinkData, type NoteNodeData, type TextFont } from '../types/domain';
import type { TopoEdge, TopoNode } from '../state/store';
import { isTextFont, MAX_TEXT_SIZE, MIN_TEXT_SIZE, NOTE_DEFAULT_SIZE, safeColour, type TextAlign, type TextStyle } from './textStyle';
import { isDevice } from './deviceKind';

export type Shared<T> = { kind: 'same'; value: T } | { kind: 'mixed' } | { kind: 'none' };

/** What a set of nodes agrees on, for one field. */
export function shared<T>(values: T[]): Shared<T> {
  if (values.length === 0) return { kind: 'none' };
  const first = values[0]!;
  return values.every((v) => v === first) ? { kind: 'same', value: first } : { kind: 'mixed' };
}

export interface Selection {
  /** Only device nodes: a note has no device type and no tags. */
  /** Everything drawn as a device is, shapes included: what is styled. */
  devices: TopoNode[];
  /** Of those, how many are devices, and how many shapes. */
  deviceCount: number;
  shapeCount: number;
  notes: TopoNode[];
  deviceType: Shared<DeviceType>;
  /** The text fields a crawl or an estate shares across devices. An
   *  empty field counts as a value, so "some have a site, some do not" is
   *  mixed rather than the site of the ones that have it. */
  role: Shared<string>;
  site: Shared<string>;
  rack: Shared<string>;
  vendor: Shared<string>;
  locked: Shared<boolean>;
  maintenance: Shared<boolean>;
  showDetails: Shared<boolean>;
  /** A colour override, or "same" with value `undefined` when none of the
   *  selection has one — every device then keeps drawing its own automatic
   *  colour, same as before this existed. */
  iconColor: Shared<string | undefined>;
  background: Shared<string | undefined>;
  border: Shared<string | undefined>;
  /** Tags every selected device carries. Tags only some carry are not here:
   *  offering to remove a tag that half the selection lacks is confusing. */
  commonTags: string[];
  /** Tags carried by at least one but not all. Shown so it is obvious the
   *  selection is not uniform, and never removed by accident. */
  someTags: string[];
  /** Views every selected object appears on, and views only some appear on.
   *  Same rule as tags: only what they agree on can be taken away. */
  commonLayers: string[];
  someLayers: string[];
  /** Size, over every selected shape of either kind, in whole pixels. */
  width: Shared<number>;
  height: Shared<number>;
  /** How many of the selection are locked, which a resize leaves alone. */
  lockedCount: number;
  /** Text every kind has: a device's name and a note's body share a face,
   *  a size and a colour. Unset is the default for each. */
  font: Shared<TextFont | undefined>;
  textSize: Shared<number | undefined>;
  textColor: Shared<string | undefined>;
  /** Only a device's name has these. */
  bold: Shared<boolean>;
  italic: Shared<boolean>;
  align: Shared<TextAlign>;
  labelBackground: Shared<string | undefined>;
}

export function describeSelection(nodes: TopoNode[]): Selection {
  const devices = nodes.filter((n) => n.type === 'device');
  const notes = nodes.filter((n) => n.type === 'note');
  const data = devices.map((n) => n.data as DeviceNodeData);

  const tagSets = data.map((d) => new Set(d.tags ?? []));
  const every = new Set<string>();
  const some = new Set<string>();
  for (const set of tagSets) {
    for (const tag of set) {
      if (tagSets.every((s) => s.has(tag))) every.add(tag);
      else some.add(tag);
    }
  }

  // Counted over everything selected, including objects with no views at all.
  //
  // An unassigned object is *drawn* on every view, but it is not *on* one, and
  // a bulk control has to mean the literal thing: "all of them are on this"
  // decides whether a click adds or removes. Excusing the unassigned ones made
  // a mixed selection report "all", so the click took the view off the one
  // object that had it and put it on nothing.
  const layerSets = [...devices, ...notes].map(
    (n) => (n.data as { layers?: string[] }).layers ?? [],
  );
  const everyLayer = new Set<string>();
  const someLayer = new Set<string>();
  for (const set of layerSets) {
    for (const id of set) {
      if (layerSets.every((s) => s.includes(id))) everyLayer.add(id);
      else someLayer.add(id);
    }
  }

  const deviceCount = devices.filter(isDevice).length;
  return {
    devices,
    deviceCount,
    shapeCount: devices.length - deviceCount,
    notes,
    commonLayers: [...everyLayer].sort(),
    someLayers: [...someLayer].sort(),
    deviceType: shared(data.map((d) => d.deviceType)),
    role: shared(data.map((d) => d.role ?? '')),
    site: shared(data.map((d) => d.site ?? '')),
    rack: shared(data.map((d) => d.rack ?? '')),
    vendor: shared(data.map((d) => d.vendor ?? '')),
    locked: shared(data.map((d) => !!d.locked)),
    maintenance: shared(data.map((d) => !!d.maintenance)),
    showDetails: shared(data.map((d) => !!d.showDetails)),
    iconColor: shared(data.map((d) => d.style?.iconColor)),
    background: shared(data.map((d) => d.style?.background)),
    border: shared(data.map((d) => d.style?.border)),
    commonTags: [...every].sort(),
    someTags: [...some].sort(),
    width: shared([...devices, ...notes].map((n) => Math.round(sizeOfNode(n).width))),
    height: shared([...devices, ...notes].map((n) => Math.round(sizeOfNode(n).height))),
    lockedCount: [...devices, ...notes].filter(isLocked).length,
    font: shared([...data.map((d) => d.labelStyle?.font), ...notes.map((n) => (n.data as NoteNodeData).font)]),
    textSize: shared([...data.map((d) => d.labelStyle?.size), ...notes.map((n) => (n.data as NoteNodeData).fontSize)]),
    textColor: shared([...data.map((d) => d.labelStyle?.color), ...notes.map((n) => (n.data as NoteNodeData).textColor)]),
    bold: shared(data.map((d) => !!d.labelStyle?.bold)),
    italic: shared(data.map((d) => !!d.labelStyle?.italic)),
    align: shared(data.map((d) => d.labelStyle?.align ?? 'center')),
    labelBackground: shared(data.map((d) => d.labelStyle?.background)),
  };
}

// ---------------------------------------------------------------------------
// Size

export type NodeStyleMode = 'glyph' | 'card';

export interface Size {
  width: number;
  height: number;
}

/** What one step of "larger" multiplies a size by; "smaller" divides. */
export const SIZE_STEP = 1.25;
/** No shape is made larger than this by a bulk resize. */
export const MAX_SHAPE_SIZE = 2000;

function isLocked(n: TopoNode): boolean {
  return Boolean((n.data as { locked?: boolean }).locked);
}

/** The size a shape is drawn at: the one set on it, else the one measured,
 *  else the size a device is dropped at. */
export function sizeOfNode(n: TopoNode): Size {
  return {
    width: n.width ?? n.measured?.width ?? 76,
    height: n.height ?? n.measured?.height ?? 76,
  };
}

/** A device drawn as a symbol keeps its square, as its corner handle does. */
export function keepsSquare(n: TopoNode, mode: NodeStyleMode): boolean {
  if (n.type !== 'device') return false;
  const type = (n.data as DeviceNodeData).deviceType;
  return mode === 'glyph' && !SHAPE_DEVICE_TYPES.has(type) && type !== 'text';
}

/** The smallest a shape can be made, the same floor its corner handle has. */
export function minSizeOf(n: TopoNode, mode: NodeStyleMode): Size {
  if (n.type === 'note') return { width: 140, height: 80 };
  return keepsSquare(n, mode) ? { width: 36, height: 36 } : { width: 80, height: 56 };
}

/** The shape at a new size about its own centre, so nothing beside it is
 *  pushed and the links into it stay where they meet it. With a `grid`
 *  step (the grid is snapped to) it keeps its top left corner instead, on
 *  the grid, as a drag would leave it: resizing about the centre puts a
 *  corner between grid lines, and shapes of different sizes in a row along
 *  one edge would each move by a different amount. `null` when the size
 *  it would take is the size it has. */
export function resizedAboutCentre(n: TopoNode, want: Size, mode: NodeStyleMode, grid?: number): TopoNode | null {
  const min = minSizeOf(n, mode);
  const clamp = (v: number, lo: number) => Math.round(Math.min(MAX_SHAPE_SIZE, Math.max(lo, v)));
  let width = clamp(want.width, min.width);
  let height = clamp(want.height, min.height);
  // A symbol takes the square that fits in the size asked for: given a
  // wide shape's size, one as wide as it would be far taller than it.
  if (keepsSquare(n, mode)) height = width = clamp(Math.min(want.width, want.height), min.width);
  const was = sizeOfNode(n);
  if (Math.round(was.width) === width && Math.round(was.height) === height) return null;
  const step = grid && Number.isFinite(grid) && grid > 0 ? grid : 0;
  const toGrid = (v: number) => Math.round(v / step) * step;
  const position = step
    ? { x: toGrid(n.position.x), y: toGrid(n.position.y) }
    : {
        x: Math.round((n.position.x + was.width / 2 - width / 2) * 100) / 100,
        y: Math.round((n.position.y + was.height / 2 - height / 2) * 100) / 100,
      };
  return { ...n, position, width, height } as TopoNode;
}

export type ResizeOp =
  /** A width, a height or both; what is left out is kept. */
  | { kind: 'set'; width?: number; height?: number }
  /** One step larger (1) or smaller (-1). */
  | { kind: 'step'; direction: 1 | -1 }
  /** The size of another shape. */
  | { kind: 'match'; to: Size };

/**
 * A resize of a whole selection. Locked shapes are not resized — a lock
 * holds a shape where and as it is — and are counted so the person can be
 * told. Only shapes whose size changes are returned.
 */
export function planResize(nodes: TopoNode[], op: ResizeOp, mode: NodeStyleMode, grid?: number): { changed: TopoNode[]; skipped: number } {
  const changed: TopoNode[] = [];
  let skipped = 0;
  for (const n of nodes) {
    if (n.type !== 'device' && n.type !== 'note') continue;
    if (isLocked(n)) {
      skipped += 1;
      continue;
    }
    const was = sizeOfNode(n);
    let want: Size;
    if (op.kind === 'set') {
      if (keepsSquare(n, mode)) {
        const side = op.width ?? op.height ?? was.width;
        want = { width: side, height: side };
      } else {
        want = { width: op.width ?? was.width, height: op.height ?? was.height };
      }
    } else if (op.kind === 'step') {
      const f = op.direction > 0 ? SIZE_STEP : 1 / SIZE_STEP;
      want = { width: was.width * f, height: was.height * f };
    } else {
      want = { ...op.to };
    }
    const next = resizedAboutCentre(n, want, mode, grid);
    if (next) changed.push(next);
  }
  return { changed, skipped };
}

// ---------------------------------------------------------------------------
// Text

/** A change to the text of a selection. `null` puts a field back to its
 *  default; a field left out is not touched. */
export interface TextPatch {
  font?: TextFont | null;
  size?: number | null;
  color?: string | null;
  /** A device's name only. */
  bold?: boolean;
  italic?: boolean;
  align?: TextAlign;
  background?: string | null;
}

const NOTE_MIN_SIZE = 9;
const NOTE_MAX_SIZE = 40;

function clampSize(v: number, lo: number, hi: number): number {
  return Math.round(Math.min(hi, Math.max(lo, v)));
}

/** A label style with its empty and default fields removed; `undefined`
 *  when nothing is left, as the single inspector leaves it. */
function tidyStyle(t: TextStyle): TextStyle | undefined {
  const out: TextStyle = { ...t };
  for (const k of Object.keys(out) as (keyof TextStyle)[]) {
    const v = out[k];
    if (v === undefined || v === null || v === false || v === '' || (k === 'align' && v === 'center')) delete out[k];
  }
  return Object.keys(out).length ? out : undefined;
}

function sameJson(a: unknown, b: unknown): boolean {
  return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
}

/** One shape with a text change applied; `null` when nothing changes.
 *  A note takes the face, the size and the colour, the three a note's text
 *  has; the rest belongs to a device's name. */
export function withTextPatch(n: TopoNode, patch: TextPatch): TopoNode | null {
  if (n.type === 'note') {
    const d = n.data as NoteNodeData;
    const next: NoteNodeData = { ...d };
    if (patch.font !== undefined) {
      if (patch.font && isTextFont(patch.font)) next.font = patch.font;
      else delete next.font;
    }
    if (patch.size !== undefined) {
      next.fontSize = patch.size === null ? NOTE_DEFAULT_SIZE : clampSize(patch.size, NOTE_MIN_SIZE, NOTE_MAX_SIZE);
    }
    if (patch.color !== undefined) {
      const c = patch.color === null ? undefined : safeColour(patch.color);
      if (c) next.textColor = c;
      else if (patch.color === null) delete next.textColor;
    }
    if (next.font === d.font && next.fontSize === d.fontSize && next.textColor === d.textColor) return null;
    return { ...n, data: next } as TopoNode;
  }
  if (n.type !== 'device') return null;
  const d = n.data as DeviceNodeData;
  const labelStyle = patchedStyle(d.labelStyle, patch);
  if (labelStyle === false) return null;
  const data: DeviceNodeData = { ...d, labelStyle };
  if (!labelStyle) delete data.labelStyle;
  return { ...n, data } as TopoNode;
}

/** A label style with a text change applied, tidied as the single
 *  inspector leaves it; `false` when nothing changes. */
function patchedStyle(was: TextStyle | undefined, patch: TextPatch): TextStyle | undefined | false {
  const t: TextStyle = { ...(was ?? {}) };
  if (patch.font !== undefined) t.font = patch.font && isTextFont(patch.font) ? patch.font : undefined;
  if (patch.size !== undefined) t.size = patch.size === null ? undefined : clampSize(patch.size, MIN_TEXT_SIZE, MAX_TEXT_SIZE);
  if (patch.color !== undefined) t.color = patch.color === null ? undefined : (safeColour(patch.color) ?? t.color);
  if (patch.background !== undefined) t.background = patch.background === null ? undefined : (safeColour(patch.background) ?? t.background);
  if (patch.bold !== undefined) t.bold = patch.bold;
  if (patch.italic !== undefined) t.italic = patch.italic;
  if (patch.align !== undefined) t.align = patch.align;
  const next = tidyStyle(t);
  return sameJson(next, tidyStyle(was ?? {})) ? false : next;
}

/** A text change across a selection: only the shapes it changes. */
export function planText(nodes: TopoNode[], patch: TextPatch): TopoNode[] {
  return nodes.map((n) => withTextPatch(n, patch)).filter((n): n is TopoNode => n !== null);
}

/** A text change to the centre labels of several links: each keeps the
 *  rest of its own label style. Only the links it changes. */
export function planLinkText(edges: TopoEdge[], patch: TextPatch): TopoEdge[] {
  const out: TopoEdge[] = [];
  for (const e of edges) {
    const d = (e.data ?? {}) as LinkData;
    const labelStyle = patchedStyle(d.labelStyle, patch);
    if (labelStyle === false) continue;
    const data: LinkData = { ...d, labelStyle };
    if (!labelStyle) delete data.labelStyle;
    out.push({ ...e, data });
  }
  return out;
}

// ---------------------------------------------------------------------------
// Copy style, paste style

/** How one shape looks, taken to be put on others. */
export interface StyleSample {
  kind: 'device' | 'note';
  size: Size;
  /** A device's colours and its name's style. */
  style?: DeviceNodeData['style'];
  labelStyle?: DeviceNodeData['labelStyle'];
  /** A note's look. */
  note?: Pick<NoteNodeData, 'variant' | 'fontSize' | 'font' | 'textColor' | 'background' | 'borderColor'>;
}

export function sampleStyle(n: TopoNode): StyleSample | null {
  const size = sizeOfNode(n);
  if (n.type === 'note') {
    const d = n.data as NoteNodeData;
    return {
      kind: 'note',
      size: { ...size },
      note: { variant: d.variant, fontSize: d.fontSize, font: d.font, textColor: d.textColor, background: d.background, borderColor: d.borderColor },
    };
  }
  if (n.type !== 'device') return null;
  const d = n.data as DeviceNodeData;
  return {
    kind: 'device',
    size: { ...size },
    ...(d.style ? { style: { ...d.style } } : {}),
    ...(d.labelStyle ? { labelStyle: { ...d.labelStyle } } : {}),
  };
}

/** Sets or removes each field, so a field the sample does not have is
 *  taken off the target rather than left as it was. */
function assign<T extends object>(into: T, from: Partial<T>, keys: (keyof T)[]): void {
  for (const k of keys) {
    if (from[k] === undefined) delete into[k];
    else into[k] = from[k] as T[keyof T];
  }
}

/**
 * One shape given a sample's look. A shape of the same kind takes all of it;
 * a note given a device's style, or a device a note's, takes what their text
 * shares — the face, the size and the colour. With `withSize` it also takes
 * the sample's size about its centre, unless it is locked.
 */
export function withStyle(n: TopoNode, sample: StyleSample, withSize: boolean, mode: NodeStyleMode, grid?: number): { node: TopoNode | null; sizeSkipped: boolean } {
  let next: TopoNode = n;
  if (n.type === 'device') {
    const d = n.data as DeviceNodeData;
    const data: DeviceNodeData = { ...d };
    if (sample.kind === 'device') {
      assign(data, { style: sample.style ? { ...sample.style } : undefined, labelStyle: sample.labelStyle ? { ...sample.labelStyle } : undefined }, ['style', 'labelStyle']);
    } else if (sample.note) {
      const t: TextStyle = { ...(d.labelStyle ?? {}) };
      t.font = sample.note.font;
      // A note at the size every note is made at has the default size,
      // and gives a device's name its own default.
      const size = sample.note.fontSize;
      t.size = size && size !== NOTE_DEFAULT_SIZE ? clampSize(size, MIN_TEXT_SIZE, MAX_TEXT_SIZE) : undefined;
      t.color = sample.note.textColor;
      const labelStyle = tidyStyle(t);
      if (labelStyle) data.labelStyle = labelStyle;
      else delete data.labelStyle;
    }
    if (!sameJson(data.style, d.style) || !sameJson(data.labelStyle, d.labelStyle)) next = { ...n, data } as TopoNode;
  } else if (n.type === 'note') {
    const d = n.data as NoteNodeData;
    const data: NoteNodeData = { ...d };
    if (sample.kind === 'note' && sample.note) {
      assign(data, sample.note, ['variant', 'fontSize', 'font', 'textColor', 'background', 'borderColor']);
      if (data.variant === undefined) data.variant = d.variant;
      if (data.fontSize === undefined) data.fontSize = d.fontSize;
    } else {
      const ls = sample.labelStyle;
      assign(data, { font: ls?.font, textColor: ls?.color }, ['font', 'textColor']);
      // A name with no size of its own gives a note the default, as the
      // default note size gives a name its default.
      data.fontSize = ls?.size ? clampSize(ls.size, NOTE_MIN_SIZE, NOTE_MAX_SIZE) : NOTE_DEFAULT_SIZE;
    }
    const keys = ['variant', 'fontSize', 'font', 'textColor', 'background', 'borderColor'] as const;
    if (keys.some((k) => data[k] !== d[k])) next = { ...n, data } as TopoNode;
  } else {
    return { node: null, sizeSkipped: false };
  }
  let sizeSkipped = false;
  if (withSize) {
    if (isLocked(n)) sizeSkipped = true;
    else next = resizedAboutCentre(next, sample.size, mode, grid) ?? next;
  }
  return { node: next === n ? null : next, sizeSkipped };
}

/** A sample put on a whole selection: the shapes it changes, and how many
 *  were not resized because they are locked. */
export function planPasteStyle(nodes: TopoNode[], sample: StyleSample, withSize: boolean, mode: NodeStyleMode, grid?: number): { changed: TopoNode[]; skipped: number } {
  const changed: TopoNode[] = [];
  let skipped = 0;
  for (const n of nodes) {
    const { node, sizeSkipped } = withStyle(n, sample, withSize, mode, grid);
    if (node) changed.push(node);
    if (sizeSkipped) skipped += 1;
  }
  return { changed, skipped };
}

/** Adds a tag to nodes that do not already carry it. */
export function withTag(tags: string[] | undefined, tag: string): string[] {
  const clean = tag.trim();
  const current = tags ?? [];
  if (clean === '' || current.includes(clean)) return current;
  return [...current, clean];
}

/** Removes a tag, leaving the rest in the order they were in. */
export function withoutTag(tags: string[] | undefined, tag: string): string[] {
  return (tags ?? []).filter((t) => t !== tag);
}
