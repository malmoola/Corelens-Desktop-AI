/**
 * Which names are written larger zoomed out, and by how much.
 *
 * Port labels grow as the view goes out (`portLabelScale`) and the names of
 * the devices did not: fitted to the window, a page of thirty devices had
 * ports that could be read under names that could not. A name now grows
 * with them, as far as its letters are as tall as theirs. The layouts space
 * devices by their names at their own size, so a name grows whole only
 * where it then lies on no other name and on no other device
 * (`namesWithRoom`). That left most names of an arranged page as they were,
 * a row of devices being set as close as its names allow. So a name without
 * that room grows all the same, on one line as wide as the room it has
 * (`nameRooms`), and is written with its middle left out (`cutName`): the
 * start of a name says where a device is and its end which one it is.
 */
import { NAME_GAP, NAME_MAX, nameLines, nameWidth } from './layoutFootprint';

/** The port labels' type size and the names', in flow units. */
const PORT_TEXT = 10;
const NAME_TEXT = 12;
/** The size a name is written at before it grows, whatever the theme: a
 *  grown name is this times its growth in every theme. */
export const CANVAS_NAME_TEXT = NAME_TEXT;
const NAME_LINE = NAME_TEXT * 1.35;

/** How much a name is enlarged where the port labels are by `portK`. */
export const nameScale = (portK: number): number => Math.max(1, Math.round((portK * PORT_TEXT * 100) / NAME_TEXT) / 100);

/** The most a name grows. */
export const NAME_GROWTH = nameScale(1.5);

/** A device drawn as a glyph, its box and the name under it. */
export interface NamedGlyph {
  id: string;
  x: number;
  y: number;
  w: number;
  h: number;
  label: string;
}

interface Box { l: number; t: number; r: number; b: number }
const apart = (a: Box, b: Box) => a.r <= b.l || b.r <= a.l || a.b <= b.t || b.b <= a.t;

/** How a theme writes names: the width a name wraps at. */
export interface NameFace {
  wrap?: number;
}

interface Placed {
  id: string;
  box: Box;
  /** The name written whole, `k` times as large. */
  name: Box;
  mid: number;
  /** Its width on one line at that size. */
  line: number;
  /** The name as it is, at its own size. */
  own: Box;
}

function place(devices: readonly NamedGlyph[], k: number, face: NameFace): Placed[] {
  const wrap = face.wrap ?? NAME_MAX;
  return devices.map((d) => {
    const name = nameLines(d.label, NAME_TEXT, wrap);
    const w = name.width * k;
    const h = name.lines * NAME_LINE * k;
    const mid = d.x + d.w / 2;
    const t = d.y + d.h + NAME_GAP;
    return {
      id: d.id,
      mid,
      box: { l: d.x, t: d.y, r: d.x + d.w, b: d.y + d.h },
      name: { l: mid - w / 2, t, r: mid + w / 2, b: t + h },
      line: nameWidth(d.label.trim(), NAME_TEXT) * k,
      own: { l: mid - name.width / 2, t, r: mid + name.width / 2, b: t + name.lines * NAME_LINE },
    };
  }).sort((a, b) => a.box.t - b.box.t);
}

function whole(placed: readonly Placed[]): Set<string> {
  const grow = new Set(placed.filter((p) => p.name.r > p.name.l).map((p) => p.id));
  // From the top down: what starts below the lowest a device reaches is not
  // looked at again for it.
  placed.forEach((a, i) => {
    for (let j = i + 1; j < placed.length && placed[j]!.box.t < a.name.b; j++) {
      const b = placed[j]!;
      if (!apart(a.name, b.name)) {
        grow.delete(a.id);
        grow.delete(b.id);
      }
      if (!apart(a.name, b.box)) grow.delete(a.id);
      if (!apart(b.name, a.box)) grow.delete(b.id);
    }
  });
  return grow;
}

/** The devices whose names have the room to be written whole `k` times as
 *  large. */
export function namesWithRoom(devices: readonly NamedGlyph[], k = NAME_GROWTH, face: NameFace = {}): Set<string> {
  return whole(place(devices, k, face));
}

/** The least of a line a name is cut to: with less it says too little, and
 *  the name stays as it is. */
export const NAME_CUT_MIN = 60;
/** Kept clear between a name cut short and what it is cut for. */
const CUT_GAP = 5;

/**
 * How each name is written `k` times as large: `Infinity` for one written
 * whole, in the lines it has; a width for one written on one line no wider
 * than that, cut if it is longer. A name left out stays its own size:
 * there is nothing to grow, or something stands where it would be.
 */
export function nameRooms(devices: readonly NamedGlyph[], k = NAME_GROWTH, face: NameFace = {}): Map<string, number> {
  const rooms = new Map<string, number>();
  if (!(k > 1)) return rooms;
  const placed = place(devices, k, face);
  const roomy = whole(placed);
  const line = NAME_LINE * k;
  // How far above a line a device may start and still reach down to it,
  // with its name.
  let tallest = 0;
  for (const p of placed) tallest = Math.max(tallest, Math.max(p.name.b, p.own.b) - p.box.t);
  placed.forEach((a, i) => {
    if (roomy.has(a.id)) {
      rooms.set(a.id, Infinity);
      return;
    }
    if (!(a.name.r > a.name.l)) return;
    const top = a.name.t;
    const bottom = top + line;
    let half = Infinity;
    const keepOff = (o: Placed) => {
      if (o.box.t < bottom && o.box.b > top) {
        half = Math.min(half, o.box.l > a.mid ? o.box.l - a.mid - CUT_GAP : a.mid > o.box.r ? a.mid - o.box.r - CUT_GAP : 0);
      }
      if (!(o.name.r > o.name.l)) return;
      const between = Math.abs(a.mid - o.mid);
      if (roomy.has(o.id)) {
        if (o.name.t < bottom && o.name.b > top) half = Math.min(half, between - (o.name.r - o.name.l) / 2 - CUT_GAP);
        return;
      }
      // Another name without the room: each has half of what is between
      // them, or what the other leaves of it; and neither lies on the other
      // as it is now, should that one stay its own size.
      if (o.name.t < bottom && Math.max(o.name.t + line, o.own.b) > top) {
        half = Math.min(half, Math.max(between / 2, between - o.line / 2) - CUT_GAP / 2, between - (o.own.r - o.own.l) / 2 - CUT_GAP);
      }
    };
    for (let j = i - 1; j >= 0 && placed[j]!.box.t + tallest > top; j--) keepOff(placed[j]!);
    for (let j = i + 1; j < placed.length && placed[j]!.box.t < bottom; j++) keepOff(placed[j]!);
    const width = Math.min(2 * half, a.line + 1);
    if (width >= Math.min(NAME_CUT_MIN * k, a.line + 1)) rooms.set(a.id, Math.floor(width));
  });
  return rooms;
}

/**
 * A name as it is written where it has `width` at `size`: whole if it goes
 * in, otherwise its start and its end with the middle left out, a little
 * more of the start than of the end. `measure` is how wide a text is at a
 * size where that can be asked of the window; without it, by the table the
 * layouts space names by.
 */
export function cutName(label: string, width: number, size = NAME_TEXT, measure: (text: string, size: number) => number = nameWidth): string {
  const text = label.trim();
  if (measure(text, size) <= width) return text;
  const chars = [...text];
  const made = (head: number, tail: number) => `${chars.slice(0, head).join('').trimEnd()}\u2026${tail > 0 ? chars.slice(-tail).join('').trimStart() : ''}`;
  let head = Math.ceil(chars.length / 2);
  let tail = chars.length - head;
  while (head + tail > 0 && measure(made(head, tail), size) > width) {
    if (tail === 0 || head > tail * 1.3) head -= 1;
    else tail -= 1;
  }
  return made(head, tail);
}
