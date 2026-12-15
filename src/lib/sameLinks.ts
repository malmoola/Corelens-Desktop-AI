/**
 * Links that are one cable drawn more than once.
 *
 * A port holds one cable. Two links between the same two devices that name
 * the same port at each are therefore the same cable, written into the page
 * twice: by a discovery drawn onto a page that already had it, by an import
 * run again, by a paste. They are kept, every one, since each may carry a
 * note or a check of its own; but they are one line to look at and one link
 * to lay out, and treated as several they are several ends crowding one
 * side of a device, several pulls on a layout, and several lines hopping
 * over each other all the way along.
 *
 * Links that name no port are not this: two unlabelled links between two
 * devices are two cables until someone says otherwise. Nor is a link whose
 * end or route was placed by hand, which says for itself where it goes.
 */
import { kindOf } from './linkStyle';
import type { LinkData } from '../types/domain';

export interface SameLinkEdge {
  id: string;
  source: string;
  target: string;
  data?: unknown;
}

/** What two links must share to be one cable, and which way round this one
 *  is written; null for a link that is always its own. */
function cableOf(e: SameLinkEdge): { key: string; forward: boolean } | null {
  if (e.source === e.target) return null;
  const d = (e.data ?? {}) as Partial<LinkData>;
  if (d.kind === 'leader') return null;
  if (d.sourceAnchor || d.targetAnchor || d.pinnedSides || d.waypoints?.length) return null;
  const sp = d.sourcePortLabel?.trim() ?? '';
  const tp = d.targetPortLabel?.trim() ?? '';
  if (!sp && !tp) return null;
  const a = `${e.source}\u0001${sp}`;
  const b = `${e.target}\u0001${tp}`;
  const forward = a < b;
  // The same kind of link drawn the same way: a tunnel and a cable on one
  // interface are two things, and a link someone drew straight is not to
  // be hidden under one drawn as a curve.
  const look = `${kindOf(d)}\u0001${d.pathType ?? ''}\u0001${d.curvature ?? ''}`;
  return { key: `${forward ? a : b}\u0000${forward ? b : a}\u0000${look}`, forward };
}

/** One link of several that are the same cable: the one it is drawn as, and
 *  whether it is written the other way round from that one. */
export interface SameAs {
  lead: string;
  flipped: boolean;
}

/**
 * Which links are drawn as another: for each link after the first of a group
 * of the same cable, the first (in the order given) and whether it runs the
 * other way. The first of each group, and every link that is the only one of
 * its cable, is not in the result.
 */
export function sameLinks(edges: readonly SameLinkEdge[]): Map<string, SameAs> {
  const first = new Map<string, { id: string; forward: boolean }>();
  const out = new Map<string, SameAs>();
  for (const e of edges) {
    const cable = cableOf(e);
    if (!cable) continue;
    const lead = first.get(cable.key);
    if (!lead) first.set(cable.key, { id: e.id, forward: cable.forward });
    else if (lead.id !== e.id) out.set(e.id, { lead: lead.id, flipped: lead.forward !== cable.forward });
  }
  return out;
}

/** The links with each cable once: what a layout is given, so that a cable
 *  written twenty times pulls no harder than one written once. */
export function distinctLinks<E extends SameLinkEdge>(edges: readonly E[]): E[] {
  const same = sameLinks(edges);
  return same.size === 0 ? [...edges] : edges.filter((e) => !same.has(e.id));
}

const NONE: ReadonlySet<string> = new Set();
/** The links of a page that are part of its selection, found once for each
 *  list of links: every line standing for several asks on every change. */
const marked = new WeakMap<readonly { id: string; selected?: boolean }[], ReadonlySet<string>>();

function markedOf(edges: readonly { id: string; selected?: boolean }[]): ReadonlySet<string> {
  let hit = marked.get(edges);
  if (!hit) {
    const ids = edges.filter((e) => e.selected).map((e) => e.id);
    hit = ids.length === 0 ? NONE : new Set(ids);
    marked.set(edges, hit);
  }
  return hit;
}

/**
 * Whether any of `members` is selected: part of the page's selection, or the
 * one link `named` as selected, whose details are shown. A link drawn as
 * another of its cable has no line of its own to show that on, and can still
 * be chosen wherever links are listed: the line it is drawn as shows it.
 */
export function anySelected(edges: readonly { id: string; selected?: boolean }[], members: readonly string[], named: string | null): boolean {
  if (members.length === 0) return false;
  if (named !== null && members.includes(named)) return true;
  const chosen = markedOf(edges);
  return chosen.size > 0 && members.some((m) => chosen.has(m));
}
