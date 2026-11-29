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
import { linkPath } from './linkPath';
import { pointAtFraction } from './pathMeasure';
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
}

/** How far a label is tried from where it would have been, a step at a time. */
const STEP = 15;
const STEPS = 12;
/** The page in bands of this height, so that a label is tried against the
 *  labels near it and not against every label on the page. */
const BAND = 96;

/**
 * How far down (or up) each label is to be written so that none lies on
 * another. Labels placed by hand stay, and the rest keep off them; the rest
 * are taken in the order given, each on the nearest free line of space to
 * where it would have been. One that finds none within reach stays where it
 * was. Only the labels that move are in the answer.
 */
export function settleLabels(spots: readonly LabelSpot[]): Map<string, number> {
  const shifts = new Map<string, number>();
  if (spots.length < 2) return shifts;
  type Box = { l: number; r: number; t: number; b: number };
  const bands = new Map<number, Box[]>();
  const boxOf = (s: LabelSpot, dy: number): Box => ({ l: s.x - s.w / 2, r: s.x + s.w / 2, t: s.y + dy - s.h / 2, b: s.y + dy + s.h / 2 });
  const each = (box: Box, visit: (list: Box[] | undefined, band: number) => boolean | void) => {
    for (let band = Math.floor(box.t / BAND); band <= Math.floor(box.b / BAND); band++) {
      if (visit(bands.get(band), band) === false) return false;
    }
    return true;
  };
  const claim = (box: Box) =>
    each(box, (list, band) => {
      if (list) list.push(box);
      else bands.set(band, [box]);
    });
  const free = (box: Box) => each(box, (list) => !list?.some((o) => box.l < o.r && o.l < box.r && box.t < o.b && o.t < box.b));

  for (const s of spots) if (!s.movable) claim(boxOf(s, 0));
  for (const s of spots) {
    if (!s.movable) continue;
    let dy = 0;
    for (let k = 0; k <= STEPS * 2; k++) {
      // Here, then a line under, a line over, two under, two over.
      const tried = k === 0 ? 0 : (k % 2 ? 1 : -1) * Math.ceil(k / 2) * STEP;
      if (free(boxOf(s, tried))) {
        dy = tried;
        break;
      }
    }
    claim(boxOf(s, dy));
    if (dy !== 0) shifts.set(s.id, dy);
  }
  return shifts;
}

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
  return { id, x, y, ...labelSize(lines), movable: data.labelAt === undefined };
}
