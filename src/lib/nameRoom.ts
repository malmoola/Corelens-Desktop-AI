/**
 * Which names are written larger zoomed out, and by how much.
 *
 * Port labels grow as the view goes out (`portLabelScale`) and the names of
 * the devices did not: fitted to the window, a page of thirty devices had
 * ports that could be read under names that could not. A name now grows
 * with them, as far as its letters are as tall as theirs. The layouts space
 * devices by their names at their own size, so a name grows only where it
 * then lies on no other name and on no other device.
 */
import { NAME_GAP, nameLines } from './layoutFootprint';

/** The port labels' type size and the names', in flow units. */
const PORT_TEXT = 10;
const NAME_TEXT = 12;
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

/** The devices whose names have the room to be written `k` times as large. */
export function namesWithRoom(devices: readonly NamedGlyph[], k = NAME_GROWTH): Set<string> {
  const placed = devices.map((d) => {
    const name = nameLines(d.label);
    const w = name.width * k;
    const h = name.lines * NAME_LINE * k;
    const mid = d.x + d.w / 2;
    const t = d.y + d.h + NAME_GAP;
    return { id: d.id, box: { l: d.x, t: d.y, r: d.x + d.w, b: d.y + d.h }, name: { l: mid - w / 2, t, r: mid + w / 2, b: t + h } };
  }).sort((a, b) => a.box.t - b.box.t);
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
