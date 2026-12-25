/**
 * What is written on the middle of a link: its lines, how much room they
 * take, and where a label goes when another is already there.
 *
 * The canvas and the export both draw from here, so a label reads the same
 * on the screen and on paper: the breaks that were typed are lines, and two
 * labels that would be written on one another are each given a line of
 * space of their own.
 */
import { cableTag } from './cables';
import type { LinkLayout } from './linkLayout';
import { CROWDED_LINKS, linkCountsOf } from './linkCounts';
import { linkPath } from './linkPath';
import { measurePath, pointAtFraction, pointAtLength } from './pathMeasure';
import { centreLabelFraction } from './portLabels';
import type { LinkData } from '../types/domain';

/** A character of a label's text at its size, and what the status dot and
 *  the padding add to the longest line. */
const LABEL_CHAR = 6.2;
const LABEL_PAD = 24;
/** From one line of a label to the next. */
export const LABEL_LINE = 14;
/** A line of a label, with a hair of air, for keeping labels apart. */
const LABEL_HEIGHT = 14;

/**
 * A label as the lines it is written on: the breaks that were typed, each
 * line trimmed, empty ones left out. What the cable is leads the first.
 *
 * A label drawn by a tool, one clause to a line, used to be run together
 * into a single line as long as the page.
 */
export function centreLines(d: Pick<LinkData, 'cableType' | 'label'>): string[] {
  const lines = labelLines(d.label);
  const tag = cableTag(d);
  if (!tag) return lines;
  return lines.length ? [`${tag} · ${lines[0]}`, ...lines.slice(1)] : [tag];
}

/** The lines typed into a label, without what the cable is. */
export function labelLines(label: string | undefined): string[] {
  return (label ?? '')
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);
}

/** The room a label's lines take: as wide as the longest, a line each. */
export function labelSize(lines: readonly string[]): { w: number; h: number } {
  if (lines.length === 0) return { w: 0, h: 0 };
  const longest = lines.reduce((n, l) => Math.max(n, l.length), 0);
  return { w: longest * LABEL_CHAR + LABEL_PAD, h: LABEL_HEIGHT + (lines.length - 1) * LABEL_LINE };
}

/** A label where it would be written: its middle, its size, and whether it
 *  may be moved (one placed by hand may not). */
export interface LabelSpot {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  movable: boolean;
  /** Other places along the link it may be written, nearest the middle
   *  first, each with the link's normal there, so it may also sit beside
   *  the line on either side. */
  alts?: readonly SpotAlt[];
}

/** A place along a link, and the unit normal of the link there. */
export interface SpotAlt {
  x: number;
  y: number;
  nx: number;
  ny: number;
}

/** How far a label is moved off a link, and along the page. */
export interface LabelShift {
  dx: number;
  dy: number;
}

/** How much further off its line a label is tried where neither the line nor
 *  the place right beside it is clear: far enough to stand beside the name
 *  and address of the device the line leaves through, no further than a
 *  label still reads as that line's. */
const ASIDE = [16, 32, 48, 64, 80, 96];
/** How far a label is tried from where it would have been, a step at a time. */
const STEP = 15;
const STEPS = 12;

type Labelled = { id: string; source: string; data?: unknown };
/** A spot worked out for a link's layout and data, kept while both stand. */
export type SpotCache = WeakMap<LinkLayout, { data: unknown; nameBottom: number | null; spot: LabelSpot | null }>;

/**
 * Where each link's label would be written on a page laid out as `layout`:
 * the middle of its path, slid past the name of the device it leaves
 * downward, or the place along the path it was dragged to.
 *
 * `nameBottom` is where the name under a device ends, or null for a device
 * that has none hanging under it. With `cache`, a link whose layout and data
 * have not changed is not worked out again: on the canvas that is every
 * link but the ones at the device being moved.
 */
export function labelSpots(
  edges: readonly Labelled[],
  layout: ReadonlyMap<string, LinkLayout>,
  nameBottom: (nodeId: string, lay: LinkLayout) => number | null,
  cache?: SpotCache,
): LabelSpot[] {
  const spots: LabelSpot[] = [];
  for (const e of edges) {
    const data = (e.data ?? {}) as LinkData;
    if (!data.label && !data.cableType) continue;
    const lay = layout.get(e.id);
    if (!lay) continue;
    // A link drawn as another of the same cable has no label on the page.
    if (lay.under) continue;
    const under = nameBottom(e.source, lay);
    const kept = cache?.get(lay);
    if (kept && kept.data === e.data && kept.nameBottom === under) {
      if (kept.spot) spots.push(kept.spot);
      continue;
    }
    const spot = spotOf(e.id, data, lay, under);
    cache?.set(lay, { data: e.data, nameBottom: under, spot });
    if (spot) spots.push(spot);
  }
  return spots;
}

/** One link's label: where its middle is, and its size. */
export function spotOf(id: string, data: LinkData, lay: LinkLayout, nameBottom: number | null): LabelSpot | null {
  const lines = centreLines(data);
  if (lines.length === 0) return null;
  const drawn = linkPath(data.pathType, lay, data.waypoints ?? [], data.curvature);
  let x = drawn.labelX;
  let y = drawn.labelY;
  if (data.labelAt !== undefined) {
    const at = pointAtFraction(drawn.path, data.labelAt);
    if (at) ({ x, y } = at);
  } else {
    // As the canvas does: past the source's name when the middle of a short
    // link down from it would sit on that name.
    const { s, t } = lay;
    const chord = Math.hypot(t.x - s.x, t.y - s.y);
    const f = centreLabelFraction({ len: chord, endY: s.y, dirY: chord ? (t.y - s.y) / chord : 0, nameBottom });
    if (f !== 0.5) {
      x = s.x + (t.x - s.x) * f;
      y = s.y + (t.y - s.y) * f;
    }
  }
  const size = labelSize(lines);
  const movable = data.labelAt === undefined;
  return { id, x, y, ...size, movable, ...(movable ? { alts: altsOf(drawn.path, x, y) } : {}) };
}

/** Where along a link its label is tried, beside where it would be: the
 *  point itself and others nearest the middle first, each with the normal. */
const ALONG = [0.4, 0.6, 0.3, 0.7, 0.22, 0.78];
function altsOf(path: string, x: number, y: number): SpotAlt[] {
  const m = measurePath(path);
  if (m.total <= 0) return [];
  const at = (len: number): SpotAlt | null => {
    const p = pointAtLength(m, len);
    if (!p) return null;
    const a = pointAtLength(m, Math.max(0, len - 4));
    const b = pointAtLength(m, Math.min(m.total, len + 4));
    if (!a || !b) return null;
    const tx = b.x - a.x;
    const ty = b.y - a.y;
    const l = Math.hypot(tx, ty) || 1;
    return { x: p.x, y: p.y, nx: -ty / l, ny: tx / l };
  };
  // The normal where the label is, by the nearest point of the path.
  let best = 0;
  let bestD = Infinity;
  for (let i = 0; i < m.pts.length / 2; i++) {
    const d = Math.hypot(m.pts[i * 2]! - x, m.pts[i * 2 + 1]! - y);
    if (d < bestD) {
      bestD = d;
      best = m.cum[i]!;
    }
  }
  const here = at(best);
  const out: SpotAlt[] = here ? [{ ...here, x, y }] : [];
  for (const f of ALONG) {
    const a = at(m.total * f);
    if (a) out.push(a);
  }
  return out;
}

/** The room the labels take where they are written, by its middle and size,
 *  for port labels to keep off: the letters and a hair, not the air a label
 *  is kept from another by, so a port label beside a level link is not in
 *  the way of the label written on that link. */
export function labelObstacles(spots: readonly LabelSpot[], shifts: ReadonlyMap<string, LabelShift>): { x: number; y: number; w: number; h: number }[] {
  return spots.map((s) => {
    const by = shifts.get(s.id);
    return { x: s.x + (by?.dx ?? 0), y: s.y + (by?.dy ?? 0), w: Math.max(0, s.w - 4), h: Math.max(0, s.h - 6) };
  });
}

/** Axis-aligned room on the page: a device, the name under it, a chip. */
export interface Rect {
  l: number;
  t: number;
  r: number;
  b: number;
}

/** What a label keeps off besides other labels. */
export interface LabelScene {
  /** Devices, the names hanging under them, port chips. */
  boxes: readonly Rect[];
  /** Each link's line as polylines (x0, y0, x1, y1, …), by link id: a label
   *  keeps off every line but its own link's. */
  lines: ReadonlyMap<string, ArrayLike<number>>;
  /** The box each line lies in, where it is known: a line whose box is
   *  nowhere near a label being placed is not looked at piece by piece. */
  lineBoxes?: ReadonlyMap<string, Rect>;
}

/** The air kept between a label and what it keeps off. */
const CLEAR = 3;
/** The grid the page is cut into for finding what is near a label. */
const CELL = 64;

function segHitsRect(x0: number, y0: number, x1: number, y1: number, r: Rect): boolean {
  // Liang–Barsky: the part of the segment inside the rectangle, if any.
  let t0 = 0;
  let t1 = 1;
  const dx = x1 - x0;
  const dy = y1 - y0;
  const clip = (p: number, q: number) => {
    if (p === 0) return q >= 0;
    const t = q / p;
    if (p < 0) {
      if (t > t1) return false;
      if (t > t0) t0 = t;
    } else {
      if (t < t0) return false;
      if (t < t1) t1 = t;
    }
    return true;
  };
  return clip(-dx, x0 - r.l) && clip(dx, r.r - x0) && clip(-dy, y0 - r.t) && clip(dy, r.b - y0);
}

/** A grid cell by number: the page in cells of `size`, a cell's column and
 *  row packed into one key. A map of numbers is several times as quick to
 *  ask as one of written keys, and these are asked a few hundred thousand
 *  times while a drag is on. */
const cellKey = (cx: number, cy: number) => (cx + 0x8000) * 0x10000 + (cy + 0x8000);
function eachCell(r: Rect, size: number, visit: (key: number) => void): void {
  const x2 = Math.floor(r.r / size);
  const y2 = Math.floor(r.b / size);
  for (let cx = Math.floor(r.l / size); cx <= x2; cx++) {
    for (let cy = Math.floor(r.t / size); cy <= y2; cy++) visit(cellKey(cx, cy));
  }
}
const overlaps = (a: Rect, b: Rect) => a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b;
/** Widens `box` to hold `r`. */
function grow(box: Rect, r: Rect): void {
  if (r.l < box.l) box.l = r.l;
  if (r.t < box.t) box.t = r.t;
  if (r.r > box.r) box.r = r.r;
  if (r.b > box.b) box.b = r.b;
}

/** The grid the parts of the page that changed are found in. */
const CHANGED_CELL = 256;
/** With more changed parts than this they are taken as the one box round
 *  them all: a layout of the whole page, not a drag. */
const CHANGED_MOST = 4000;

/** Whether a box touches any of the parts of the page that changed. */
function touching(parts: readonly Rect[]): (r: Rect) => boolean {
  if (parts.length <= 6) return (r) => parts.some((o) => overlaps(r, o));
  if (parts.length > CHANGED_MOST) {
    const all = { l: Infinity, t: Infinity, r: -Infinity, b: -Infinity };
    for (const o of parts) grow(all, o);
    return (r) => overlaps(r, all);
  }
  const grid = new Map<number, Rect[]>();
  const round = { l: Infinity, t: Infinity, r: -Infinity, b: -Infinity };
  for (const o of parts) {
    grow(round, o);
    eachCell(o, CHANGED_CELL, (k) => {
      const list = grid.get(k);
      if (list) list.push(o);
      else grid.set(k, [o]);
    });
  }
  return (r) => {
    // Most of a large page is nowhere near any of them.
    if (!overlaps(r, round)) return false;
    let hit = false;
    eachCell(r, CHANGED_CELL, (k) => {
      if (!hit && grid.get(k)?.some((o) => overlaps(r, o))) hit = true;
    });
    return hit;
  };
}

/** The scene, or how to get the part of it that is asked for: `near` says
 *  whether a box lies where a label is about to be tried. What is not near
 *  need not be in the answer. */
export type SceneSource = LabelScene | ((near: (r: Rect) => boolean) => LabelScene);

/** The grid `near` is answered from. */
const NEAR_CELL = 512;

/**
 * Where each label is written: each tries, in order, where it would be,
 * beside the line there on either side, and then places along the link
 * nearer and further from the middle, beside the line too; it takes the
 * first that lies on no device, no name, no other label or port chip and no
 * other link's line. One that finds none falls back to the nearest free line
 * of space above or below where it would be, keeping off other labels only;
 * where that is on a device or its address, it goes further off its line,
 * beside what is written under the device.
 *
 * Labels placed by hand stay, and the rest keep off them. Where a label
 * goes depends on the page as it is, never on where it was before: the
 * canvas, a picture export and the project opened again place it alike.
 * `previous` only spares work: a label whose spot is the same object as
 * there (its link did not change) and that lies away from `previous.region`,
 * where the page changed, keeps its place without being worked out again,
 * since nothing near it changed. The same spots and scene give the same
 * answer.
 *
 * `previous.region` is one box or several: the parts of the page that
 * changed, each with the reach round it that a change is felt over. Several
 * small ones, a link's line piece by piece, leave far more labels alone
 * than the one box round a long link does. A label is worked out again when
 * the place it has, or the place it would be written at with nothing in its
 * way, touches one of them: the second is how a label comes back once what
 * stood on its place has gone, however far that had sent it.
 *
 * Only the scene near the labels being worked out is looked at: the page is
 * cut into cells, and a device or a piece of a line is filed only in the
 * cells some label is about to be tried in. With a few labels to place on a
 * page of thousands, that is what a frame of a drag costs.
 */
export function placeLabels(
  spots: readonly LabelSpot[],
  scene?: SceneSource,
  previous?: {
    spots: ReadonlyMap<string, LabelSpot>;
    shifts: ReadonlyMap<string, LabelShift>;
    /** Where the page changed since: a label that did not change and lies
     *  outside it keeps its place unchecked. */
    region?: Rect | readonly Rect[];
  },
): Map<string, LabelShift> {
  const out = new Map<string, LabelShift>();
  if (spots.length === 0) return out;
  const rectAt = (s: LabelSpot, x: number, y: number): Rect => ({ l: x - s.w / 2, r: x + s.w / 2, t: y - s.h / 2, b: y + s.h / 2 });
  const padded = (r: Rect): Rect => ({ l: r.l - CLEAR, r: r.r + CLEAR, t: r.t - CLEAR, b: r.b + CLEAR });
  const besideOf = (s: LabelSpot, a: SpotAlt, more: number): [number, number][] => {
    const side = (Math.abs(a.nx) > Math.abs(a.ny) ? s.w / 2 : s.h / 2) + 4 + more;
    return [[a.x + a.nx * side, a.y + a.ny * side], [a.x - a.nx * side, a.y - a.ny * side]];
  };
  /** The places a label is tried at, in order. */
  const triesOf = (s: LabelSpot): [number, number][] => {
    const tries: [number, number][] = [[s.x, s.y]];
    for (const a of s.alts ?? []) {
      if (a.x !== s.x || a.y !== s.y) tries.push([a.x, a.y]);
      tries.push(...besideOf(s, a, 0));
    }
    return tries;
  };
  /** The places further off its line, nearest first, for a label with no
   *  clear place on it. */
  const asideOf = (s: LabelSpot): [number, number][] => ASIDE.flatMap((more) => (s.alts ?? []).flatMap((a) => besideOf(s, a, more)));
  /** The parts of the page all of a label's places lie in: round each place
   *  along its line as far aside as it is tried, and the lines of space
   *  above and below that it falls back to. */
  const reachOf = (s: LabelSpot): Rect[] => [
    { l: s.x - s.w / 2 - CLEAR, r: s.x + s.w / 2 + CLEAR, t: s.y - s.h / 2 - STEPS * STEP - CLEAR, b: s.y + s.h / 2 + STEPS * STEP + CLEAR },
    ...(s.alts ?? []).map((a) => {
      const [p, q] = besideOf(s, a, ASIDE[ASIDE.length - 1]!) as [[number, number], [number, number]];
      const one = padded(rectAt(s, p[0], p[1]));
      grow(one, padded(rectAt(s, q[0], q[1])));
      return one;
    }),
  ];

  // Which labels keep the place they have: those that did not change and
  // lie away from every change.
  const region = previous?.region;
  const changed = region ? touching(Array.isArray(region) ? (region as readonly Rect[]) : [region as Rect]) : null;
  const keeps = new Map<LabelSpot, { shift: LabelShift; rect: Rect }>();
  if (changed && previous) {
    for (const s of spots) {
      if (!s.movable || previous.spots.get(s.id) !== s) continue;
      const was = previous.shifts.get(s.id);
      const rect = rectAt(s, s.x + (was?.dx ?? 0), s.y + (was?.dy ?? 0));
      if (changed(rect)) continue;
      if (was && (was.dx !== 0 || was.dy !== 0) && changed(rectAt(s, s.x, s.y))) continue;
      keeps.set(s, { shift: was ?? { dx: 0, dy: 0 }, rect });
    }
  }

  // The scene, filed only where a label is about to be tried.
  const grid = new Map<number, { rects: Rect[]; segs: { id: string; i: number; pts: ArrayLike<number> }[] }>();
  // The box round every place a label is about to be tried at, and round
  // the lines of space it falls back to: what lies outside it is asked
  // about by nobody.
  const tried = { l: Infinity, t: Infinity, r: -Infinity, b: -Infinity };
  const placing = keeps.size > 0;
  if (placing) {
    for (const s of spots) {
      if (!s.movable || keeps.has(s)) continue;
      for (const r of reachOf(s)) grow(tried, r);
    }
  }
  if (scene) {
    const wanted = new Set<number>();
    const near = new Set<number>();
    for (const s of spots) {
      if (!s.movable || keeps.has(s)) continue;
      for (const r of reachOf(s)) {
        eachCell(r, CELL, (k) => wanted.add(k));
        eachCell(r, NEAR_CELL, (k) => near.add(k));
      }
    }
    if (wanted.size > 0) {
      const isNear = (r: Rect) => {
        if (placing && !overlaps(r, tried)) return false;
        let hit = false;
        eachCell(r, NEAR_CELL, (k) => {
          if (!hit && near.has(k)) hit = true;
        });
        return hit;
      };
      const held = typeof scene === 'function' ? scene(isNear) : scene;
      const cellOf = (k: number) => {
        let c = grid.get(k);
        if (!c) {
          c = { rects: [], segs: [] };
          grid.set(k, c);
        }
        return c;
      };
      for (const r of held.boxes) {
        eachCell(r, CELL, (k) => {
          if (wanted.has(k)) cellOf(k).rects.push(r);
        });
      }
      const seg = { l: 0, r: 0, t: 0, b: 0 };
      for (const [id, pts] of held.lines) {
        const box = held.lineBoxes?.get(id);
        if (box && !isNear(box)) continue;
        for (let i = 0; i + 3 < pts.length; i += 2) {
          seg.l = Math.min(pts[i]!, pts[i + 2]!);
          seg.r = Math.max(pts[i]!, pts[i + 2]!);
          seg.t = Math.min(pts[i + 1]!, pts[i + 3]!);
          seg.b = Math.max(pts[i + 1]!, pts[i + 3]!);
          let entry: { id: string; i: number; pts: ArrayLike<number> } | null = null;
          eachCell(seg, CELL, (k) => {
            if (!wanted.has(k)) return;
            entry ??= { id, i, pts };
            cellOf(k).segs.push(entry);
          });
        }
      }
    }
  }
  const labelGrid = new Map<number, Rect[]>();
  const claim = (r: Rect) => {
    eachCell(r, CELL, (k) => {
      const list = labelGrid.get(k);
      if (list) list.push(r);
      else labelGrid.set(k, [r]);
    });
  };
  const clearOfLabels = (r: Rect) => {
    let ok = true;
    eachCell(r, CELL, (k) => {
      if (ok && labelGrid.get(k)?.some((o) => overlaps(r, o))) ok = false;
    });
    return ok;
  };
  const clearOfScene = (r: Rect, own: string, lines: boolean) => {
    const pad = padded(r);
    let ok = true;
    eachCell(pad, CELL, (k) => {
      if (!ok) return;
      const c = grid.get(k);
      if (!c) return;
      if (c.rects.some((o) => overlaps(pad, o))) ok = false;
      else if (lines && c.segs.some((g) => g.id !== own && segHitsRect(g.pts[g.i]!, g.pts[g.i + 1]!, g.pts[g.i + 2]!, g.pts[g.i + 3]!, pad))) ok = false;
    });
    return ok;
  };
  const free = (r: Rect, own: string, lines = true) => clearOfLabels(r) && (!scene || clearOfScene(r, own, lines));
  const take = (s: LabelSpot, dx: number, dy: number) => {
    claim(rectAt(s, s.x + dx, s.y + dy));
    if (dx !== 0 || dy !== 0) out.set(s.id, { dx, dy });
  };

  for (const s of spots) {
    if (s.movable) continue;
    const r = rectAt(s, s.x, s.y);
    if (!placing || overlaps(r, tried)) claim(r);
  }
  // Each label in turn, as a placement from nothing would place it: where it
  // lands depends on the page as it is and never on where it was before, so
  // the canvas, the export and the project opened again agree. Only a label
  // that did not change and lies away from every change since keeps its
  // place without being worked out again: nothing placed near a change can
  // reach it, and nothing near it changed.
  for (const s of spots) {
    if (!s.movable) continue;
    const kept = keeps.get(s);
    if (kept) {
      // Its place is taken where any label being placed could ask.
      if (overlaps(kept.rect, tried)) claim(kept.rect);
      if (kept.shift.dx !== 0 || kept.shift.dy !== 0) out.set(s.id, kept.shift);
      continue;
    }
    const to = triesOf(s).find(([x, y]) => free(rectAt(s, x, y), s.id));
    if (to) {
      take(s, Math.round((to[0] - s.x) * 100) / 100, Math.round((to[1] - s.y) * 100) / 100);
      continue;
    }
    // Nowhere clear of everything: the nearest line of space clear of the
    // other labels, as labels have always been settled.
    let dy = 0;
    for (let k = 0; k <= STEPS * 2; k++) {
      const tried = k === 0 ? 0 : (k % 2 ? 1 : -1) * Math.ceil(k / 2) * STEP;
      if (clearOfLabels(rectAt(s, s.x, s.y + tried))) {
        dy = tried;
        break;
      }
    }
    // Where that is on a device or on what is written under one, further off
    // the line instead, beside the name: clear of everything, or on lines
    // alone. Text over a line is read; over an address neither is.
    if (scene && !clearOfScene(rectAt(s, s.x, s.y + dy), s.id, false)) {
      const aside = asideOf(s);
      const by = aside.find(([x, y]) => free(rectAt(s, x, y), s.id)) ?? aside.find(([x, y]) => free(rectAt(s, x, y), s.id, false));
      if (by) {
        take(s, Math.round((by[0] - s.x) * 100) / 100, Math.round((by[1] - s.y) * 100) / 100);
        continue;
      }
    }
    take(s, 0, dy);
  }
  return out;
}

/** A node as far as a label keeping off it goes. */
interface SceneNode {
  id: string;
  type?: string;
  position: { x: number; y: number };
  width?: number | null;
  height?: number | null;
  measured?: { width?: number; height?: number };
  data: unknown;
}
/** A link's drawn line, kept while its layout and data stand. */
export type LineCache = WeakMap<LinkLayout, { data: unknown; pts: ArrayLike<number>; box: Rect }>;

/** A link's line as a label keeps off it: its points, a curve cut no finer
 *  than a label needs, and the box they lie in. Kept in `cache` for as long
 *  as the link's layout and data stand. */
export function lineOf(e: { data?: unknown }, lay: LinkLayout, cache?: LineCache): { pts: ArrayLike<number>; box: Rect } {
  const kept = cache?.get(lay);
  if (kept && kept.data === e.data) return kept;
  const d = (e.data ?? {}) as LinkData;
  const all = measurePath(linkPath(d.pathType, lay, d.waypoints ?? [], d.curvature).path).pts;
  // A curve is cut finer than a label needs: every fourth point of it.
  const pts: number[] = [];
  const count = all.length / 2;
  const step = count > 12 ? 4 : 1;
  for (let i = 0; i < count; i += step) pts.push(all[i * 2]!, all[i * 2 + 1]!);
  if ((count - 1) % step !== 0) pts.push(all[(count - 1) * 2]!, all[(count - 1) * 2 + 1]!);
  const box = { l: Infinity, t: Infinity, r: -Infinity, b: -Infinity };
  for (let i = 0; i + 1 < pts.length; i += 2) {
    box.l = Math.min(box.l, pts[i]!);
    box.r = Math.max(box.r, pts[i]!);
    box.t = Math.min(box.t, pts[i + 1]!);
    box.b = Math.max(box.b, pts[i + 1]!);
  }
  const made = { data: e.data, pts, box };
  cache?.set(lay, made);
  return made;
}

/**
 * What labels keep off on a page laid out as `layout`: every device's box
 * (its ring, for a glyph) and the name hanging under a glyph, and every
 * link's line. Sections are areas, not obstacles. With `cache`, a link whose
 * layout and data have not changed is not drawn again.
 */
export function sceneOf(
  nodes: readonly SceneNode[],
  edges: readonly { id: string; source: string; target: string; data?: unknown }[],
  layout: ReadonlyMap<string, LinkLayout>,
  shapeOf: (n: SceneNode) => { x: number; y: number; w: number; h: number; round: boolean },
  nameHeight: (n: SceneNode) => number,
  cache?: LineCache,
  /** Only what lies in this part of the page, or what this says is near;
   *  all of it when not given. */
  within?: Rect | ((r: Rect) => boolean),
): LabelScene {
  const inside = (r: Rect) => !within || (typeof within === 'function' ? within(r) : r.l < within.r && within.l < r.r && r.t < within.b && within.t < r.b);
  const boxes: Rect[] = [];
  const links = linkCountsOf(edges);
  /** What stands under a glyph: its name block, and the line that says how
   *  many links it has. */
  const underOf = (n: SceneNode) => nameHeight(n) + ((links.get(n.id) ?? 0) > CROWDED_LINKS ? 14 : 0);
  for (const n of nodes) {
    const kind = n.type === 'device' ? (n.data as { deviceType?: string }).deviceType : undefined;
    if (kind === 'zone') continue;
    const s = shapeOf(n);
    const ring = s.round ? 6 : 0;
    const body = { l: s.x - ring, t: s.y - ring, r: s.x + s.w + ring, b: s.y + s.h + ring + (s.round ? underOf(n) : 0) };
    if (!inside(body)) continue;
    boxes.push({ l: s.x - ring, t: s.y - ring, r: s.x + s.w + ring, b: s.y + s.h + ring });
    if (s.round) {
      const label = String((n.data as { label?: string }).label ?? '');
      const w = Math.max(s.w, label.length * LABEL_CHAR + 8);
      const cx = s.x + s.w / 2;
      boxes.push({ l: cx - w / 2, r: cx + w / 2, t: s.y + s.h, b: s.y + s.h + underOf(n) });
    }
  }
  const lines = new Map<string, ArrayLike<number>>();
  const lineBoxes = new Map<string, Rect>();
  for (const e of edges) {
    const lay = layout.get(e.id);
    if (!lay) continue;
    const line = lineOf(e, lay, cache);
    if (!inside(line.box)) continue;
    lines.set(e.id, line.pts);
    lineBoxes.set(e.id, line.box);
  }
  return { boxes, lines, lineBoxes };
}
