/**
 * How many links of a drawing run through a device that is not one of their
 * ends: through its symbol, or through the name under it. Each cable is
 * taken once, as the straight line between the middles of its two devices.
 *
 * Every device counts, a sibling hung off the same head as much as a
 * stranger: a link that runs through the switch in front of it reads as a
 * cable to that switch, whoever the switch belongs to.
 */
import { labelBox, type Footprint } from './layoutFootprint';
import { segmentHits, type Rect } from './layoutPieces';

export interface ThroughDevice {
  id: string;
  x: number;
  y: number;
  foot: Footprint;
}

const SIDE = 256;
const SPAN = 1 << 20;
/** A line along the very edge of a symbol, or of a name, is not in it. */
const SYMBOL_EDGE = 3;
const NAME_EDGE = 2;

interface Solid {
  id: string;
  /** Its symbol, and the name under it. */
  boxes: Rect[];
}

type Drawn = 'straight' | 'curved' | 'cornered' | 'asDrawn' | readonly (readonly { x: number; y: number }[] | null)[];

/** The curve a link is drawn as between a device and one below it: it
 *  leaves the upper upright and meets the lower upright. From the foot of
 *  the one to the head of the other, in ten steps. */
export function curveDown(from: { x: number; y: number }, to: { x: number; y: number }): { x: number; y: number }[] {
  const out: { x: number; y: number }[] = [];
  for (let i = 0; i <= 10; i += 1) {
    const t = i / 10;
    out.push({ x: from.x + (to.x - from.x) * (3 * t * t - 2 * t * t * t), y: from.y + (to.y - from.y) * (1.5 * t - 1.5 * t * t + t * t * t) });
  }
  return out;
}

/** The way a page draws most of its links. */
export function mostlyDrawn(links: readonly { drawn?: 'straight' | 'curved' | 'cornered' }[]): 'straight' | 'curved' | 'cornered' {
  const ways = { straight: 0, curved: 0, cornered: 0 };
  for (const l of links) ways[l.drawn ?? 'cornered'] += 1;
  return ways.cornered >= ways.curved && ways.cornered >= ways.straight ? 'cornered' : ways.curved >= ways.straight ? 'curved' : 'straight';
}

/** One end of a link: the middle of its device, and half its height. */
export interface LineEnd {
  id: string;
  x: number;
  y: number;
  half: number;
}

/** The least room up and down between two devices for a link between them
 *  to leave by the foot of the one and arrive at the head of the other: the
 *  canvas's own measure, and less than it they are met at their sides. */
const LEVEL_ROOM = 48;

/** A link as it may be drawn: straight, and (with `all`) as the curve that
 *  leaves and arrives square to a side, and as the run with two corners. */
export function waysBetween(p: LineEnd, q: LineEnd, all = true): { x: number; y: number }[][] {
  const out = [[{ x: p.x, y: p.y }, { x: q.x, y: q.y }]];
  if (!all) return out;
  const down = Math.abs(q.y - p.y) - p.half - q.half >= LEVEL_ROOM;
  if (down) {
    const [a, b] = p.y <= q.y ? [p, q] : [q, p];
    const y1 = a.y + a.half;
    const y2 = b.y - b.half;
    out.push(curveDown({ x: a.x, y: y1 }, { x: b.x, y: y2 }));
    out.push([{ x: a.x, y: y1 }, { x: a.x, y: (y1 + y2) / 2 }, { x: b.x, y: (y1 + y2) / 2 }, { x: b.x, y: y2 }]);
    return out;
  }
  // Side by side: the same lying down. A symbol is as wide as it is high.
  const [a, b] = p.x <= q.x ? [p, q] : [q, p];
  const x1 = a.x + a.half;
  const x2 = b.x - b.half;
  if (x2 <= x1) return out;
  out.push(curveDown({ x: a.y, y: x1 }, { x: b.y, y: x2 }).map((t) => ({ x: t.y, y: t.x })));
  out.push([{ x: x1, y: a.y }, { x: (x1 + x2) / 2, y: a.y }, { x: (x1 + x2) / 2, y: b.y }, { x: x2, y: b.y }]);
  return out;
}

/** The links that run through a device, each with the first such device:
 *  `each` is told of them, and the count is the answer. `asDrawn` takes each
 *  link as it says the page draws it; or the points along each are given,
 *  by its place in the list. */
export function linksThrough(
  devices: readonly ThroughDevice[],
  links: readonly { source: string; target: string; drawn?: 'straight' | 'curved' | 'cornered' }[],
  each?: (source: string, target: string, over: string) => void,
  drawn: Drawn = 'straight',
): number {
  return scan(devices, links, drawn, false, each ? (l, over) => each(l.source, l.target, over) : undefined).any;
}

/** The same count, and how many of them run through the symbol of a device
 *  and not only behind the name under one: the first reads as a cable to it,
 *  the second is seen for what it is. `each` is told which. */
export function linksOver(
  devices: readonly ThroughDevice[],
  links: readonly { source: string; target: string; drawn?: 'straight' | 'curved' | 'cornered' }[],
  drawn: Drawn = 'straight',
  each?: (source: string, target: string, over: string, symbol: boolean) => void,
): { symbols: number; names: number } {
  const { any, symbols } = scan(devices, links, drawn, true, each ? (l, over, symbol) => each(l.source, l.target, over, symbol) : undefined);
  return { symbols, names: any - symbols };
}

function scan(
  devices: readonly ThroughDevice[],
  links: readonly { source: string; target: string; drawn?: 'straight' | 'curved' | 'cornered' }[],
  drawn: Drawn,
  /** Whether a link is followed past a name, to see if it meets a symbol. */
  apart: boolean,
  each?: (link: { source: string; target: string }, over: string, symbol: boolean) => void,
): { any: number; symbols: number } {
  const at = new Map<string, { x: number; y: number; half: number }>();
  const cells = new Map<number, Solid[]>();
  for (const d of devices) {
    at.set(d.id, { x: d.x + d.foot.width / 2, y: d.y + d.foot.height / 2, half: d.foot.height / 2 });
    const boxes: Rect[] = [{ x: d.x + SYMBOL_EDGE, y: d.y + SYMBOL_EDGE, w: d.foot.width - 2 * SYMBOL_EDGE, h: d.foot.height - 2 * SYMBOL_EDGE }];
    const name = labelBox(d, d.foot);
    if (name) boxes.push({ x: name.x + NAME_EDGE, y: name.y + NAME_EDGE, w: name.w - 2 * NAME_EDGE, h: name.h - 2 * NAME_EDGE });
    const solid = { id: d.id, boxes };
    for (const b of boxes) {
      for (let cx = Math.floor(b.x / SIDE); cx <= Math.floor((b.x + b.w) / SIDE); cx += 1) {
        for (let cy = Math.floor(b.y / SIDE); cy <= Math.floor((b.y + b.h) / SIDE); cy += 1) {
          const k = cx * SPAN + cy;
          const list = cells.get(k);
          if (!list) cells.set(k, [solid]);
          else if (list[list.length - 1] !== solid) list.push(solid);
        }
      }
    }
  }
  /** The first device but the link's own that the line from a to b meets. */
  const hitBetween = (p: { x: number; y: number }, q: { x: number; y: number }, l: { source: string; target: string }, symbols: boolean): string | null => {
    // The cells the line passes, a column of them at a time.
    const [a, b] = p.x <= q.x ? [p, q] : [q, p];
    for (let cx = Math.floor(a.x / SIDE); cx <= Math.floor(b.x / SIDE); cx += 1) {
      const x1 = Math.max(a.x, cx * SIDE);
      const x2 = Math.min(b.x, (cx + 1) * SIDE);
      const y1 = b.x === a.x ? a.y : a.y + ((b.y - a.y) * (x1 - a.x)) / (b.x - a.x);
      const y2 = b.x === a.x ? b.y : a.y + ((b.y - a.y) * (x2 - a.x)) / (b.x - a.x);
      for (let cy = Math.floor(Math.min(y1, y2) / SIDE); cy <= Math.floor(Math.max(y1, y2) / SIDE); cy += 1) {
        for (const d of cells.get(cx * SPAN + cy) ?? []) {
          if (d.id === l.source || d.id === l.target) continue;
          if (symbols ? segmentHits(p.x, p.y, q.x, q.y, d.boxes[0]!) : d.boxes.some((box) => segmentHits(p.x, p.y, q.x, q.y, box))) return d.id;
        }
      }
    }
    return null;
  };
  const seen = new Set<string>();
  let count = 0;
  let onSymbol = 0;
  for (const [index, l] of links.entries()) {
    const p = at.get(l.source);
    const q = at.get(l.target);
    if (!p || !q || l.source === l.target) continue;
    const key = l.source < l.target ? `${l.source}\u0001${l.target}` : `${l.target}\u0001${l.source}`;
    if (seen.has(key)) continue;
    seen.add(key);
    let line: readonly { x: number; y: number }[] | null | undefined;
    if (typeof drawn !== 'string') line = drawn[index];
    if (!line) {
      const how = typeof drawn !== 'string' || drawn === 'asDrawn' ? (l.drawn ?? 'cornered') : drawn;
      const [straight, curve, corners] = waysBetween({ id: l.source, ...p }, { id: l.target, ...q }, how !== 'straight');
      line = (how === 'cornered' ? corners : curve) ?? straight!;
    }
    let over: string | null = null;
    for (let i = 1; i < line.length && over === null; i += 1) over = hitBetween(line[i - 1]!, line[i]!, l, false);
    if (over === null) continue;
    let symbol: string | null = null;
    if (apart) for (let i = 1; i < line.length && symbol === null; i += 1) symbol = hitBetween(line[i - 1]!, line[i]!, l, true);
    count += 1;
    if (symbol !== null) onSymbol += 1;
    each?.(l, symbol ?? over, symbol !== null);
  }
  return { any: count, symbols: onSymbol };
}
