/**
 * What a layout is held to, as numbers read off a drawing: nothing standing
 * on anything else, how many links cross, how many run through a device
 * that is not theirs, whether each pair stands side by side and each fed
 * device under what feeds it, and how large the drawing came out.
 *
 * The tests of every layout and the script that takes their pictures read
 * the same report, so a figure in one means what it means in the other.
 */
import { footprintBox, labelBox, type Footprint } from './layoutFootprint';
import { segmentHits } from './layoutPieces';
import { countCrossings } from './linkCrossings';
import { linksThrough } from './linksThrough';

export interface RuleDevice {
  id: string;
  x: number;
  y: number;
  foot: Footprint;
}

export interface RuleInput {
  devices: readonly RuleDevice[];
  links: readonly { source: string; target: string }[];
  /** The unit each device was drawn as part of. */
  unitOf?: ReadonlyMap<string, string>;
  /** The unit whose grid or pendants each device stands in. */
  owner?: ReadonlyMap<string, string>;
  /** The block each device was laid out in. */
  blockOf?: ReadonlyMap<string, number>;
  /** Devices that are a redundant pair, as the drawing's author knows. */
  pairs?: readonly (readonly [string, string])[];
  /** How far down the network each device is: 0 is the way out. */
  level?: Readonly<Record<string, number>>;
  /** Where each device stood before, and which of them may not move. */
  before?: ReadonlyMap<string, { x: number; y: number }>;
  fixed?: readonly string[];
}

export interface RuleReport {
  devices: number;
  links: number;
  /** Two symbols on one another. */
  deviceOverlaps: number;
  /** Two names on one another, and a name on a symbol not its own. */
  labelOnLabel: number;
  labelOnDevice: number;
  /** Links crossing, each taken as the straight line between its ends. */
  crossings: number;
  /** The same with each unit drawn as one point: what a pair's two links
   *  to everything below it do not add to. */
  unitCrossings: number;
  /** Links through a symbol that is not one of their ends, by kind: within
   *  the grid or pendants the link runs into; past the other half of a
   *  pair at one end of a link between two blocks; and anything else. */
  throughInBlock: number;
  throughPartner: number;
  throughForeign: number;
  /** Links through any device that is not one of their ends, its symbol or
   *  its name, whichever the device: the total a layout is held to. */
  through: number;
  /** Declared pairs, and how many stand side by side. */
  pairs: number;
  pairsSideBySide: number;
  /** Links from one level to the next, and how many do not point down. */
  fedLinks: number;
  wrongFeeds: number;
  width: number;
  height: number;
  aspect: number;
  /** The furthest a device that may not move was moved. */
  fixedMoved: number;
  /** What the counts above were made of, a few of each. */
  sample: string[];
}

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

const GIVE = 1;
const overlap = (a: Box, b: Box) =>
  a.x + GIVE < b.x + b.w && b.x + GIVE < a.x + a.w && a.y + GIVE < b.y + b.h && b.y + GIVE < a.y + a.h;

export function layoutReport(input: RuleInput): RuleReport {
  const { devices } = input;
  const byId = new Map(devices.map((d) => [d.id, d]));
  const sample: string[] = [];
  const note = (kind: string, text: string) => {
    if (sample.filter((s) => s.startsWith(kind)).length < 4) sample.push(`${kind}: ${text}`);
  };
  const box = (d: RuleDevice): Box => ({ x: d.x, y: d.y, w: d.foot.width, h: d.foot.height });
  const centre = (d: RuleDevice) => ({ x: d.x + d.foot.width / 2, y: d.y + d.foot.height / 2 });
  // Each cable once.
  const seen = new Set<string>();
  const links: [RuleDevice, RuleDevice][] = [];
  for (const l of input.links) {
    const a = byId.get(l.source);
    const b = byId.get(l.target);
    if (!a || !b || a === b) continue;
    const key = a.id < b.id ? `${a.id}|${b.id}` : `${b.id}|${a.id}`;
    if (seen.has(key)) continue;
    seen.add(key);
    links.push([a, b]);
  }

  // Standing on one another. By where they are across, so that only near
  // ones are compared.
  let deviceOverlaps = 0;
  let labelOnLabel = 0;
  let labelOnDevice = 0;
  const whole = new Map(devices.map((d) => [d.id, footprintBox(d, d.foot)]));
  const names = new Map(devices.map((d) => [d.id, labelBox(d, d.foot)]));
  const order = [...devices].sort((a, b) => whole.get(a.id)!.x - whole.get(b.id)!.x);
  let widest = 0;
  for (const b of whole.values()) widest = Math.max(widest, b.w);
  for (let i = 0; i < order.length; i += 1) {
    const a = order[i]!;
    const wa = whole.get(a.id)!;
    const la = names.get(a.id);
    for (let j = i + 1; j < order.length; j += 1) {
      const b = order[j]!;
      const wb = whole.get(b.id)!;
      if (wb.x - wa.x > widest) break;
      if (!overlap(wa, wb)) continue;
      const lb = names.get(b.id);
      const boxes = overlap(box(a), box(b));
      const ll = Boolean(la && lb && overlap(la, lb));
      const ld = Boolean((la && overlap(la, box(b))) || (lb && overlap(lb, box(a))));
      if (boxes) deviceOverlaps += 1;
      if (ll) labelOnLabel += 1;
      if (ld) labelOnDevice += 1;
      if (boxes || ll || ld) note('on', `${a.id}~${b.id}${boxes ? ' symbols' : ''}${ll ? ' names' : ''}${ld ? ' name on symbol' : ''}`);
    }
  }

  const crossings = countCrossings(
    devices.map((d) => ({ id: d.id, x: d.x, y: d.y, width: d.foot.width, height: d.foot.height })),
    links.map(([a, b]) => ({ source: a.id, target: b.id })),
  );

  // With each unit as one point.
  let unitCrossings = crossings;
  if (input.unitOf) {
    const unit = (id: string) => input.unitOf!.get(id) ?? id;
    const sum = new Map<string, { x: number; y: number; n: number }>();
    for (const d of devices) {
      const c = centre(d);
      const at = sum.get(unit(d.id)) ?? { x: 0, y: 0, n: 0 };
      at.x += c.x;
      at.y += c.y;
      at.n += 1;
      sum.set(unit(d.id), at);
    }
    const points = [...sum].map(([id, s]) => ({ id, x: s.x / s.n, y: s.y / s.n, width: 0, height: 0 }));
    unitCrossings = countCrossings(points, links.map(([a, b]) => ({ source: unit(a.id), target: unit(b.id) })));
  }

  // Through a symbol that is not one of the link's ends.
  let throughInBlock = 0;
  let throughPartner = 0;
  let throughForeign = 0;
  const cells = new Map<number, RuleDevice[]>();
  const SIDE = 256;
  const SPAN = 1 << 20;
  for (const d of devices) {
    for (let cx = Math.floor(d.x / SIDE); cx <= Math.floor((d.x + d.foot.width) / SIDE); cx += 1) {
      for (let cy = Math.floor(d.y / SIDE); cy <= Math.floor((d.y + d.foot.height) / SIDE); cy += 1) {
        const k = cx * SPAN + cy;
        const list = cells.get(k);
        if (list) list.push(d);
        else cells.set(k, [d]);
      }
    }
  }
  const unitOf = (id: string) => input.unitOf?.get(id) ?? id;
  for (const [a, b] of links) {
    const p = centre(a);
    const q = centre(b);
    // The cells the line passes, walked along its longer side.
    const hit = new Set<RuleDevice>();
    const steps = Math.max(1, Math.ceil(Math.max(Math.abs(q.x - p.x), Math.abs(q.y - p.y)) / (SIDE / 2)));
    let last = NaN;
    for (let s = 0; s <= steps; s += 1) {
      const x = p.x + ((q.x - p.x) * s) / steps;
      const y = p.y + ((q.y - p.y) * s) / steps;
      for (let ox = -1; ox <= 1; ox += 1) {
        for (let oy = -1; oy <= 1; oy += 1) {
          const k = (Math.floor(x / SIDE) + ox) * SPAN + Math.floor(y / SIDE) + oy;
          if (k === last) continue;
          last = k;
          for (const d of cells.get(k) ?? []) {
            if (d !== a && d !== b && !hit.has(d) && segmentHits(p.x, p.y, q.x, q.y, { x: d.x + 3, y: d.y + 3, w: d.foot.width - 6, h: d.foot.height - 6 })) hit.add(d);
          }
        }
      }
    }
    if (hit.size === 0) continue;
    // The end that stands in the other end's grid, pendants or fan.
    const own = input.owner?.get(b.id) === unitOf(a.id) ? input.owner.get(b.id) : input.owner?.get(a.id) === unitOf(b.id) ? input.owner.get(a.id) : undefined;
    const apart = input.blockOf !== undefined && input.blockOf.get(a.id) !== input.blockOf.get(b.id);
    let foreign = false;
    let partner = false;
    let inBlock = false;
    for (const d of hit) {
      if (own !== undefined && input.owner?.get(d.id) === own) inBlock = true;
      else if (apart && (unitOf(d.id) === unitOf(a.id) || unitOf(d.id) === unitOf(b.id))) partner = true;
      else {
        foreign = true;
        note('through', `${a.id}-${b.id} over ${d.id}`);
      }
    }
    if (foreign) throughForeign += 1;
    else if (partner) throughPartner += 1;
    else if (inBlock) throughInBlock += 1;
  }

  const through = linksThrough(devices, links.map(([a, b]) => ({ source: a.id, target: b.id })));

  // Pairs side by side: one row, nothing between, not far apart.
  let pairsSideBySide = 0;
  let pairs = 0;
  for (const [ia, ib] of input.pairs ?? []) {
    const a = byId.get(ia);
    const b = byId.get(ib);
    if (!a || !b) continue;
    pairs += 1;
    const ca = centre(a);
    const cb = centre(b);
    const level = Math.abs(ca.y - cb.y) <= a.foot.height / 4;
    const gap = Math.abs(ca.x - cb.x);
    let between = 0;
    if (level && gap <= 520) {
      for (const d of devices) {
        if (d === a || d === b) continue;
        if (segmentHits(ca.x, ca.y, cb.x, cb.y, { x: d.x - 12, y: d.y - 12, w: d.foot.width + 24, h: d.foot.height + 24 })) between += 1;
      }
    }
    if (level && between === 0 && gap <= 520) pairsSideBySide += 1;
    else note('pair', `${ia}+${ib} ${level ? '' : 'not level '}${between ? `${between} between ` : ''}${Math.round(gap)} apart`);
  }

  // Fed from above.
  let fedLinks = 0;
  let wrongFeeds = 0;
  if (input.level) {
    for (const [a, b] of links) {
      const la = input.level[a.id];
      const lb = input.level[b.id];
      if (la === undefined || lb === undefined || la === lb) continue;
      const [up, down] = la < lb ? [a, b] : [b, a];
      fedLinks += 1;
      if (centre(down).y - centre(up).y <= 1) {
        wrongFeeds += 1;
        note('feed', `${down.id} is not under ${up.id}`);
      }
    }
  }

  let x1 = Infinity;
  let y1 = Infinity;
  let x2 = -Infinity;
  let y2 = -Infinity;
  for (const d of devices) {
    x1 = Math.min(x1, d.x);
    y1 = Math.min(y1, d.y);
    x2 = Math.max(x2, d.x + d.foot.width);
    y2 = Math.max(y2, d.y + d.foot.height);
  }
  const width = devices.length ? Math.round(x2 - x1) : 0;
  const height = devices.length ? Math.round(y2 - y1) : 0;

  let fixedMoved = 0;
  for (const id of input.fixed ?? []) {
    const was = input.before?.get(id);
    const now = byId.get(id);
    if (was && now) fixedMoved = Math.max(fixedMoved, Math.hypot(was.x - now.x, was.y - now.y));
  }

  return {
    devices: devices.length,
    links: links.length,
    deviceOverlaps,
    labelOnLabel,
    labelOnDevice,
    crossings,
    unitCrossings,
    throughInBlock,
    throughPartner,
    throughForeign,
    through,
    pairs,
    pairsSideBySide,
    fedLinks,
    wrongFeeds,
    width,
    height,
    aspect: Math.round((width / Math.max(1, height)) * 100) / 100,
    fixedMoved,
    sample,
  };
}

/** One line of a report, for a table of them. */
export function reportLine(r: RuleReport): string {
  return [
    `${r.width}x${r.height}`,
    `aspect ${r.aspect}`,
    `on ${r.deviceOverlaps}/${r.labelOnLabel}/${r.labelOnDevice}`,
    `cross ${r.crossings}`,
    `unit ${r.unitCrossings}`,
    `through ${r.through} (symbols: ${r.throughInBlock} in, ${r.throughPartner} partner, ${r.throughForeign} foreign)`,
    `pairs ${r.pairsSideBySide}/${r.pairs}`,
    `feeds wrong ${r.wrongFeeds}/${r.fedLinks}`,
    `fixed moved ${Math.round(r.fixedMoved * 10) / 10}`,
  ].join('  ');
}
