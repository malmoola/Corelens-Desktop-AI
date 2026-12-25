/**
 * Folding a site down to one box.
 *
 * A crawled estate is a lot of boxes. Once each site is grouped, the next
 * thing anyone wants is to stop looking at the inside of the sites they are
 * not working on — not to delete them, not to move them off-screen, but to
 * see "Branch office, 14 devices" with the links that leave it still drawn.
 *
 * Nothing here changes the document. Collapsing is a view, computed on the way
 * to the canvas, so expanding restores exactly what was there and a collapsed
 * diagram saved and reopened has lost nothing.
 */
import { t } from '../i18n';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { isDevice } from './deviceKind';

export const COLLAPSED_PREFIX = 'collapsed:';
/** A fold key for a site rather than a group: `site:<name>`. A group's
 *  key is its id as it is. */
export const SITE_KEY_PREFIX = 'site:';

function groupOf(node: TopoNode): string | undefined {
  return (node.data as { groupId?: string }).groupId;
}

/** The fold key a node answers to, among those folded: its site, if the
 *  site is folded, else its group. */
export function foldKeyOf(node: TopoNode, folded: Set<string>): string | undefined {
  const site = (node.data as { site?: string }).site?.trim();
  if (site && folded.has(`${SITE_KEY_PREFIX}${site}`)) return `${SITE_KEY_PREFIX}${site}`;
  const g = groupOf(node);
  return g && folded.has(g) ? g : undefined;
}

/** What a fold key is called: the site's name, or the group's name from
 *  what is inside it. */
export function foldLabel(key: string, members: TopoNode[]): string {
  return key.startsWith(SITE_KEY_PREFIX) ? key.slice(SITE_KEY_PREFIX.length) : nameForGroup(members);
}

/** What a breadcrumb calls a place the view went into: a folded group by
 *  its site or by what is inside it, a device by its label — and never an
 *  id, which is what a crumb once showed for a group that had since unfolded
 *  or a device with no label. */
export function crumbLabel(id: string, nodes: TopoNode[]): string {
  const membersOf = (key: string) => nodes.filter((n) => foldKeyOf(n, new Set([key])) === key);
  if (isCollapsed(id)) {
    const key = groupIdOf(id);
    return foldLabel(key, membersOf(key));
  }
  const node = nodes.find((n) => n.id === id);
  if (node) {
    const d = node.data as { hostname?: string };
    return labelOf(node).trim() || d.hostname?.trim() || 'Unnamed device';
  }
  const members = membersOf(id);
  return members.length ? foldLabel(id, members) : 'Folded group';
}

function labelOf(node: TopoNode): string {
  const d = node.data as Partial<DeviceNodeData> & { title?: string };
  return d.label ?? d.title ?? '';
}

/** A name for the folded box, taken from what is inside it. */
export function nameForGroup(members: TopoNode[]): string {
  // A tag every member shares is the closest thing to a site name that the
  // diagram actually knows. Falling back to a device name would put one
  // machine's name on a box holding fourteen.
  const tagSets = members
    .filter(isDevice)
    .map((n) => new Set((n.data as DeviceNodeData).tags ?? []));
  if (tagSets.length > 0) {
    const shared = [...(tagSets[0] ?? [])]
      .filter((t) => tagSets.every((s) => s.has(t)))
      // These are written by the crawler about how a device was found, not
      // about where it is, so they never name a site.
      .filter((t) => t !== 'discovered' && t !== 'seen-only' && t !== 'attached')
      .sort();
    if (shared[0]) return shared[0];
  }
  return t('plural.object', { count: members.length });
}

export interface CollapsedView {
  nodes: TopoNode[];
  edges: TopoEdge[];
}

/**
 * The diagram as it should be drawn, with the named groups folded.
 *
 * Links wholly inside a folded group disappear with it. Links crossing the
 * boundary are redrawn to the box, and several links to the same place become
 * one — fourteen parallel lines into a folded site says nothing that one line
 * does not.
 */
export function collapseView(
  nodes: TopoNode[],
  edges: TopoEdge[],
  collapsed: Set<string>,
): CollapsedView {
  if (collapsed.size === 0) return { nodes, edges };

  const members = new Map<string, TopoNode[]>();
  const keyed = new Map<string, string>();
  for (const n of nodes) {
    const key = foldKeyOf(n, collapsed);
    if (key) {
      keyed.set(n.id, key);
      const list = members.get(key);
      if (list) list.push(n);
      else members.set(key, [n]);
    }
  }
  // A group id nobody carries any more — the nodes were deleted or ungrouped
  // while it was folded. Nothing to fold, and no empty box drawn for it.
  if (members.size === 0) return { nodes, edges };

  const standIn = new Map<string, string>();
  const outNodes: TopoNode[] = nodes.filter((n) => !keyed.has(n.id));

  for (const [group, inside] of members) {
    const id = `${COLLAPSED_PREFIX}${group}`;
    for (const n of inside) standIn.set(n.id, id);
    // Top-left of what it replaces, so the box lands where the site was
    // rather than jumping to a corner.
    const x = Math.min(...inside.map((n) => n.position.x));
    const y = Math.min(...inside.map((n) => n.position.y));
    const devices = inside.filter(isDevice).length;
    outNodes.push({
      id,
      type: 'device',
      position: { x, y },
      width: 200,
      height: 96,
      // The box stands for what is in it, and is selected with it.
      ...(inside.some((n) => n.selected) ? { selected: true } : {}),
      data: {
        label: foldLabel(group, inside),
        deviceType: 'site',
        tags: [],
        addresses: [],
        locked: false,
        maintenance: false,
        showDetails: true,
        notes:
          `${inside.length} object${inside.length === 1 ? '' : 's'} folded in` +
          (devices === inside.length ? '' : `, ${devices} of them devices`) +
          `. Contains: ${inside.map(labelOf).filter(Boolean).join(', ')}`,
      } as DeviceNodeData,
    } as TopoNode);
  }

  const seen = new Set<string>();
  const outEdges: TopoEdge[] = [];
  for (const e of edges) {
    const source = standIn.get(e.source) ?? e.source;
    const target = standIn.get(e.target) ?? e.target;
    // Both ends folded into the same box: the link is inside it now.
    if (source === target) continue;
    if (source === e.source && target === e.target) {
      outEdges.push(e);
      continue;
    }
    const key = `${source}->${target}`;
    if (seen.has(key)) continue;
    seen.add(key);
    outEdges.push({ ...e, id: `${COLLAPSED_PREFIX}${e.id}`, source, target });
  }

  return { nodes: outNodes, edges: outEdges };
}

/** Whether an id belongs to a folded box rather than a real object. */
export function isCollapsed(id: string): boolean {
  return id.startsWith(COLLAPSED_PREFIX);
}

/** The group a folded box stands for. */
export function groupIdOf(collapsedNodeId: string): string {
  return collapsedNodeId.slice(COLLAPSED_PREFIX.length);
}
