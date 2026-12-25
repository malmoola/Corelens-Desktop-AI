/**
 * The links of a drawing that is still being worked out, as the canvas
 * would draw them: the very points its own link layout gives them, slots,
 * tracks and all. A layout chooses among its few best plans by these; the
 * many it starts from are told apart by the simpler lines of
 * `linksThrough.ts`, which are near enough and far quicker.
 */
import { canvasShapeOf, endAt, facingSide, layoutLinks, orthoPoints, slotPoint, type LayoutEdge, type LayoutNode, type LinkEnd } from './linkLayout';
import { linkReach } from './linkPath';
import { bezierPoints, curveBetween } from './bezierPath';
import type { Side } from './routeLinks';
import type { ThroughDevice } from './linksThrough';
import type { UnitLink } from './layoutUnits';
import type { LinkData } from '../types/domain';

const KIND: Record<NonNullable<UnitLink['drawn']>, LinkData['pathType']> = { straight: 'straight', curved: 'bezier', cornered: 'smoothstep' };

/** The points along each link, by its place in the list; none for a link
 *  one of whose ends is not among the devices. */
export function linesDrawn(devices: readonly ThroughDevice[], links: readonly UnitLink[], nodeStyle: 'glyph' | 'card'): ({ x: number; y: number }[] | null)[] {
  const nodes: LayoutNode[] = devices.map((d) => ({ id: d.id, type: 'device', position: { x: d.x, y: d.y }, width: d.foot.width, height: d.foot.height }));
  const edges: LayoutEdge[] = links.map((l, i) => ({ id: String(i).padStart(6, '0'), source: l.source, target: l.target, data: { pathType: KIND[l.drawn ?? 'cornered'] } }));
  const lay = layoutLinks(nodes, edges, { shapeOf: canvasShapeOf(nodeStyle) });
  return edges.map((e) => {
    const l = lay.get(e.id);
    return l ? linkReach((e.data as LinkData).pathType, l) : null;
  });
}

/** One end of a link, as the page draws it: at which place of how many on a
 *  side of a symbol whose middle is at x, y. */
export function ringEnd(x: number, y: number, half: number, side: Side, slot: number, of: number): LinkEnd {
  const box = { x: x - half, y: y - half, w: 2 * half, h: 2 * half, round: true };
  return endAt(box, slotPoint(box, side, slot, of), side);
}

const FACING: Record<Side, Side> = { t: 'b', b: 't', l: 'r', r: 'l' };

/**
 * The points along one link of a fan that is still being made: at the hub it
 * has a place among many, which follows from how far round the fan its other
 * end is (`share`, 0 to 1 from left to right, of `many` links on that side).
 */
export function lineInFan(
  from: { x: number; y: number; half: number },
  to: { x: number; y: number; half: number },
  drawn: 'straight' | 'curved' | 'cornered',
  share: number,
  many: number,
  slot: number,
  of: number,
): { x: number; y: number }[] {
  const box = (e: { x: number; y: number; half: number }) => ({ x: e.x - e.half, y: e.y - e.half, w: 2 * e.half, h: 2 * e.half });
  const side = facingSide(box(from), box(to));
  const upright = side === 't' || side === 'b';
  const a = ringEnd(from.x, from.y, from.half, side, upright ? Math.round(share * (many - 1)) : 0, upright ? many : 1);
  const b = ringEnd(to.x, to.y, to.half, FACING[side], slot, of);
  if (drawn === 'straight') return [a, b];
  return drawn === 'curved' ? bezierPoints(curveBetween(a, b), 12) : orthoPoints(a, b);
}
