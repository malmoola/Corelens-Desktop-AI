/**
 * A page made ready for a layout, and the layout's answer made ready for
 * the page: the one way Arrange by layer and Hub and spoke are run, from
 * the buttons, from a discovery and from the assistant.
 *
 * What is laid out is the selection when two or more devices are selected,
 * and otherwise every device of the page. A locked device, and one put
 * where it is by hand, stays. The devices standing in a drawn section are a
 * block of their own, laid out together; so are the devices of each site
 * where the rest carry two or more site names.
 *
 * A section holds what stands in it, by where each device's middle is. So
 * the answer is checked before it is given: every device must stand in the
 * sections it stood in before, with each section drawn round its devices
 * again. Where one would not, the devices of that section are kept where
 * they are and the layout is worked out again without moving them.
 */
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';
import { hangsOffLinks } from './hangsOff';
import { footprintBox, footprintOfNode, type Footprint } from './layoutFootprint';
import { Ground, type LayoutBlock, type LayoutDevice, type LayoutResult, type LayoutScope, type Point, type Rect } from './layoutPieces';
import { declaredPairs, natural, type UnitLink } from './layoutUnits';
import { linkCountsOf } from './linkCounts';
import { isManagementPort } from './neighbourKinds';
import { distinctLinks } from './sameLinks';
import { DEFAULT_PAGE } from './pageRect';
import { isZone, laidOut, refitZones } from './zones';

export interface ArrangeOptions {
  /** How the page draws its devices: with the name under, or as cards. */
  nodeStyle?: 'glyph' | 'card';
  /** How the page draws a link that has no path of its own yet: the links
   *  of a discovery take the page's link style once they are on it. */
  linkPath?: LinkData['pathType'];
  /** Where the drawing starts on a page laid out whole. */
  origin?: Point;
  /** The drawing is all there will be on the page: in the middle of the
   *  sheet, as the page laid out whole is. */
  middle?: boolean;
  /** A discovery's seed. */
  root?: string;
  /** Lay out these and nothing else, whatever is selected. */
  only?: ReadonlySet<string>;
  /** Keep every device that is not in `only` where it is. */
  othersStay?: boolean;
  /** The layout settles the devices about where they stand, and its drawing
   *  is not brought to the middle of the sheet. */
  whereItStands?: boolean;
  /** Devices that stand nowhere yet, wherever the page has them: none is
   *  in a section, and no section is drawn round one. */
  unplaced?: ReadonlySet<string>;
}

export interface Arranged {
  scope: 'selection' | 'page';
  /** Every device that came to stand somewhere else, and where. */
  moved: Map<string, Point>;
  /** Every device the layout placed, moved or not. */
  placed: Map<string, Point>;
  /** The sections to draw again, round what they hold. */
  frames: Map<string, { x: number; y: number; width: number; height: number }>;
  tiers: number;
  /** How many of the scope's devices are locked, and how many stay because
   *  they were put where they are by hand. */
  locked: number;
  pinned: number;
  /** The devices of the scope with their footprints, and what the layout
   *  said of them: for whoever checks the drawing. */
  devices: LayoutDevice[];
  result: LayoutResult;
}

interface Zone {
  id: string;
  name: string;
  locked: boolean;
  rect: Rect;
}

const sizeOf = (n: TopoNode) => ({ width: n.width ?? n.measured?.width ?? 76, height: n.height ?? n.measured?.height ?? 76 });

function centreIn(at: Point, size: { width: number; height: number }, r: Rect): boolean {
  const cx = at.x + size.width / 2;
  const cy = at.y + size.height / 2;
  return cx >= r.x && cx <= r.x + r.w && cy >= r.y && cy <= r.y + r.h;
}

const drawnAs = (kind: LinkData['pathType'] | undefined): UnitLink['drawn'] => (kind === 'straight' ? 'straight' : kind === 'bezier' ? 'curved' : 'cornered');

/** The way a device proved to be its way out, along a link: of a layer-3 hop,
 *  only where a default route goes by it. A provider's router reaches the
 *  networks behind a branch's by a route of its own, and is over it all the
 *  same. */
const proved = (d: LinkData | undefined): UnitLink['direction'] => (d?.layer3 && !byDefaultRoute(d) ? undefined : d?.direction);

/** Whether a default route goes by a layer-3 hop: it says so, or, drawn
 *  before links did, the note the discovery wrote on it names the route. */
export const byDefaultRoute = (d: LinkData): boolean => d.defaultRoute ?? /^Routes [^;]*(?<![\d.:])(?:0\.0\.0\.0\/0|::\/0)/.test(d.notes ?? '');

/** Whether a cable is plugged into a switch's management port at either
 *  end: the out-of-band network, which carries none of the network's own
 *  traffic and says nothing of which device stands above which. */
function outOfBand(e: TopoEdge, dataOf: ReadonlyMap<string, DeviceNodeData>): boolean {
  const d = e.data as LinkData | undefined;
  if (!d || d.layer3 || d.overlay) return false;
  const onSwitch = (id: string) => /switch/i.test(String(dataOf.get(id)?.deviceType ?? ''));
  const at = (id: string, port: string | undefined) => onSwitch(id) && isManagementPort(port ?? '', true);
  return at(e.source, d.sourcePortLabel) || at(e.target, d.targetPortLabel);
}

/** The links a layout reads: each cable once, with the direction a device
 *  proved, and what a MAC table says hangs off which switch. */
export function layoutLinks(devices: readonly TopoNode[], edges: readonly TopoEdge[], linkPath?: LinkData['pathType']): UnitLink[] {
  const ids = new Set(devices.map((n) => n.id));
  const dataOf = new Map(devices.map((n) => [n.id, n.data as DeviceNodeData]));
  return [
    ...distinctLinks(edges)
      // A leader points a note at something; it is not a cable.
      .filter((e) => ids.has(e.source) && ids.has(e.target) && (e.data as LinkData | undefined)?.kind !== 'leader')
      .map((e) => ({
        source: e.source,
        target: e.target,
        direction: proved(e.data as LinkData | undefined),
        drawn: drawnAs((e.data as LinkData | undefined)?.pathType ?? linkPath),
        ...(outOfBand(e, dataOf) ? { outOfBand: true } : {}),
      })),
    ...hangsOffLinks(devices),
  ];
}

/** The footprint of every device of a page. */
export function footprintsOf(devices: readonly TopoNode[], edges: readonly TopoEdge[], nodeStyle: 'glyph' | 'card' = 'glyph'): Map<string, Footprint> {
  const counts = linkCountsOf(edges);
  return new Map(devices.map((n) => [n.id, footprintOfNode({ ...n, ...sizeOf(n) }, counts.get(n.id) ?? 0, nodeStyle)]));
}

/**
 * What a device is, for a layout. A switch a discovery drew without
 * learning its part carries the symbol of a core switch, which is only the
 * symbol a switch is drawn with: until somebody gives it a type of its own
 * or its part is known, it is placed by what it is cabled to.
 */
export function kindOf(d: DeviceNodeData): DeviceNodeData['deviceType'] {
  if (d.deviceType !== 'core-switch' || d.role) return d.deviceType;
  const tags = d.tags ?? [];
  return tags.includes('discovered') || tags.includes('seen-only') ? 'generic' : d.deviceType;
}

/** Moves everything a layout placed along, so that it stands in the middle
 *  of a new page's sheet where it is narrower than that. */
function inTheMiddle(result: LayoutResult, feet: ReadonlyMap<string, Footprint>, zones: readonly Zone[], members: ReadonlyMap<string, readonly TopoNode[]>, origin: Point, obstacles: readonly Rect[]): void {
  // A section drawn round what it holds is the page's too, and is drawn
  // again only once its devices stand: its page is left as it was.
  if (zones.some((z) => members.get(z.id)!.length)) return;
  let x1 = Infinity;
  let x2 = -Infinity;
  for (const [id, p] of result.positions) {
    x1 = Math.min(x1, p.x);
    x2 = Math.max(x2, p.x + feet.get(id)!.width);
  }
  const by = Math.round((DEFAULT_PAGE.w - (x2 - x1)) / 2 + DEFAULT_PAGE.x - x1);
  if (result.positions.size < 2 || !(by > 0) || !(x1 >= origin.x)) return;
  if (obstacles.length) {
    const ground = new Ground();
    for (const o of obstacles) ground.add(o);
    for (const [id, p] of result.positions) if (ground.hits(footprintBox({ x: p.x + by, y: p.y }, feet.get(id)!))) return;
  }
  for (const [id, p] of result.positions) result.positions.set(id, { x: p.x + by, y: p.y });
}

export function arrangePage(
  nodes: TopoNode[],
  edges: readonly TopoEdge[],
  engine: (scope: LayoutScope) => LayoutResult,
  options: ArrangeOptions = {},
): Arranged {
  const all = laidOut(nodes);
  const selected = options.only ? all.filter((n) => options.only!.has(n.id)) : all.filter((n) => n.selected);
  const scope: 'selection' | 'page' = options.only ? (options.othersStay ? 'selection' : 'page') : selected.length >= 2 ? 'selection' : 'page';
  const chosen = options.only ? selected : scope === 'selection' ? selected : all;
  const inScope = new Set(chosen.map((n) => n.id));
  // A cable written into the page many times over is one to a layout.
  const feet = footprintsOf(all, distinctLinks(edges), options.nodeStyle);
  const data = (n: TopoNode) => n.data as DeviceNodeData;
  const links = layoutLinks(chosen, edges, options.linkPath);
  const pairs = declaredPairs(chosen.map((n) => ({
    id: n.id,
    label: String(data(n).label ?? ''),
    hostname: data(n).hostname,
    stackPair: data(n).stackPair,
    haPeers: data(n).haPair?.peers,
  })));
  const zones: Zone[] = nodes.filter((n) => isZone(n)).map((n) => ({
    id: n.id,
    name: String(data(n).label ?? ''),
    locked: Boolean(data(n).locked),
    rect: { x: n.position.x, y: n.position.y, w: n.width ?? n.measured?.width ?? 320, h: n.height ?? n.measured?.height ?? 220 },
  }));
  const holdersAt = (n: TopoNode, at: Point, rect: (z: Zone) => Rect) => zones.filter((z) => centreIn(at, sizeOf(n), rect(z))).map((z) => z.id);
  const home = new Map(all.map((n) => [n.id, options.unplaced?.has(n.id) ? [] : holdersAt(n, n.position, (z) => z.rect)]));
  // Sections are drawn again round what stood in them, which nothing that
  // stands nowhere yet did.
  const standing = options.unplaced?.size ? nodes.filter((n) => !options.unplaced!.has(n.id)) : nodes;
  const members = new Map<string, TopoNode[]>(zones.map((z) => [z.id, []]));
  for (const n of all) for (const z of home.get(n.id)!) members.get(z)!.push(n);
  // A section the scope takes only some of is not the scope's to move or
  // draw again.
  const partial = new Set(zones.filter((z) => {
    const held = members.get(z.id)!;
    return held.some((n) => inScope.has(n.id)) && held.some((n) => !inScope.has(n.id));
  }).map((z) => z.id));
  const area = (z: Zone) => z.rect.w * z.rect.h;
  const zoneById = new Map(zones.map((z) => [z.id, z]));
  /** The section a device is laid out with: the innermost it stands in. */
  const blockZone = (n: TopoNode): Zone | null => {
    let best: Zone | null = null;
    for (const id of home.get(n.id)!) {
      const z = zoneById.get(id)!;
      if (!best || area(z) < area(best)) best = z;
    }
    return best;
  };

  // What is written or drawn on the page and is no part of a layout: notes,
  // text, callouts, and a box drawn round things, unless it is round some of
  // these devices. They stay, nothing is put on them, and they cover nothing.
  const placeable = new Set(all.map((n) => n.id));
  const written: Rect[] = nodes.filter((n) => !placeable.has(n.id) && !isZone(n)).map((n) => ({ n, rect: { x: n.position.x, y: n.position.y, w: n.width ?? n.measured?.width ?? 180, h: n.height ?? n.measured?.height ?? 60 } }))
    .filter(({ n, rect }) => n.type !== 'device' || !chosen.some((d) => !options.unplaced?.has(d.id) && centreIn(d.position, sizeOf(d), rect)))
    .map(({ rect }) => rect);

  const locked = chosen.filter((n) => data(n).locked).length;
  const pinned = chosen.filter((n) => !data(n).locked && data(n).placedBy === 'hand').length;
  const origin = options.origin ?? { x: 80, y: 80 };
  const empty: Arranged = { scope, moved: new Map(), placed: new Map(), frames: new Map(), tiers: 0, locked, pinned, devices: [], result: { positions: new Map(), unitOf: new Map(), owner: new Map(), blockOf: new Map(), tiers: 0 } };
  if (chosen.length === 0) return empty;

  // Sections whose devices are kept where they are: those that are locked,
  // those the scope takes only some of, and any the answer would have
  // broken.
  const held = new Set(zones.filter((z) => z.locked || partial.has(z.id)).map((z) => z.id));
  for (let round = 0; round <= zones.length + 1; round += 1) {
    const devices: LayoutDevice[] = chosen.map((n) => {
      const d = data(n);
      const zone = blockZone(n);
      return {
        id: n.id,
        name: String(d.label ?? '') || n.id,
        // A discovery placing what it has just found says what each is
        // itself; a press on the page has only what the page says.
        deviceType: options.unplaced ? d.deviceType : kindOf(d),
        pair: pairs.get(n.id),
        foot: feet.get(n.id)!,
        x: n.position.x,
        y: n.position.y,
        // Locked, or moved by hand since the last arrangement, or standing
        // in a section that keeps its frame.
        fixed: Boolean(d.locked) || d.placedBy === 'hand' || home.get(n.id)!.some((z) => held.has(z)) || Boolean(zone && held.has(zone.id)),
      };
    });
    // Blocks: what belongs to no section first, by site where there are
    // sites; then the sections. Both in the order of their names, which a
    // layout does not change: in the order they stand, a page whose sections
    // were set in rows was read back in another order than it was drawn in,
    // and every press moved it again.
    const blocks: LayoutBlock[] = [];
    const rest = chosen.filter((n) => !blockZone(n));
    const sites = [...new Set(rest.map((n) => data(n).site?.trim()).filter((s): s is string => Boolean(s)))].sort(natural);
    if (sites.length >= 2) {
      const none = rest.filter((n) => !data(n).site?.trim());
      if (none.length) blocks.push({ ids: none.map((n) => n.id) });
      for (const s of sites) blocks.push({ ids: rest.filter((n) => data(n).site?.trim() === s).map((n) => n.id) });
    } else if (rest.length) blocks.push({ ids: rest.map((n) => n.id) });
    const inOrder = [...zones].sort((a, b) => natural(a.name, b.name) || (a.id < b.id ? -1 : 1));
    for (const z of inOrder) {
      const inside = chosen.filter((n) => blockZone(n)?.id === z.id);
      if (inside.length === 0) continue;
      let left = Infinity;
      let top = Infinity;
      let right = -Infinity;
      let bottom = -Infinity;
      // Round everything of the page it holds, as it is drawn again.
      for (const n of members.get(z.id)!) {
        left = Math.min(left, n.position.x);
        top = Math.min(top, n.position.y);
        right = Math.max(right, n.position.x + sizeOf(n).width);
        bottom = Math.max(bottom, n.position.y + sizeOf(n).height);
      }
      const room = (v: number) => Math.max(12, v);
      blocks.push({
        ids: inside.map((n) => n.id),
        pad: { left: room(left - z.rect.x), top: room(top - z.rect.y), right: room(z.rect.x + z.rect.w - right), bottom: room(z.rect.y + z.rect.h - bottom) },
      });
    }
    // What nothing may be put on.
    const obstacles: Rect[] = [];
    if (scope === 'selection') for (const n of all) if (!inScope.has(n.id)) obstacles.push(footprintBox(n.position, feet.get(n.id)!));
    for (const r of written) obstacles.push(r);
    // A section none of these devices stands in is not theirs to enter.
    for (const z of zones) if (held.has(z.id) || !members.get(z.id)!.some((n) => inScope.has(n.id))) obstacles.push(z.rect);
    const result = engine({ devices, links, blocks, origin: scope === 'selection' && !options.origin ? 'inPlace' : origin, obstacles, root: options.root, nodeStyle: options.nodeStyle });

    // What stays is never given a place, whatever the layout answered.
    const staying = new Set(devices.filter((d) => d.fixed).map((d) => d.id));
    // A drawing by itself on the page, and narrower than a new sheet, stands
    // in the middle of the sheet and not at the left of it.
    if ((options.middle || (!options.origin && scope !== 'selection')) && staying.size === 0 && !options.whereItStands) inTheMiddle(result, feet, zones, members, origin, obstacles);
    const placed = new Map<string, Point>();
    const moved = new Map<string, Point>();
    for (const n of chosen) {
      const at = result.positions.get(n.id);
      if (!at || staying.has(n.id)) continue;
      placed.set(n.id, at);
      if (Math.abs(at.x - n.position.x) >= 0.5 || Math.abs(at.y - n.position.y) >= 0.5) moved.set(n.id, at);
    }
    const frames = refitZones(standing, moved);
    for (const id of held) frames.delete(id);
    const rectNow = (z: Zone): Rect => {
      const f = frames.get(z.id);
      return f ? { x: f.x, y: f.y, w: f.width, h: f.height } : z.rect;
    };
    // Every device in the sections it stood in, and in no other.
    const broken = new Set<string>();
    for (const n of all) {
      const was = home.get(n.id)!;
      const now = holdersAt(n, moved.get(n.id) ?? n.position, rectNow);
      for (const z of was) if (!now.includes(z)) broken.add(z);
      for (const z of now) if (!was.includes(z)) broken.add(z);
    }
    const fresh = [...broken].filter((z) => !held.has(z));
    if (broken.size === 0) return { scope, moved, placed, frames, tiers: result.tiers, locked, pinned, devices, result };
    // Nothing more to keep still, and still broken: nothing is moved.
    if (fresh.length === 0) return { ...empty, tiers: result.tiers, devices, result };
    for (const z of fresh) held.add(z);
  }
  return empty;
}
