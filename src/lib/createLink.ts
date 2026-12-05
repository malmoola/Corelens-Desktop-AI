/**
 * A new link drawn by hand between two objects on the page: what it is made
 * of, and making it in one step.
 *
 * Each end may be placed (a point of its device's outline, saved as a
 * bearing, and the port's name when it was put on a port) or left for the
 * layout to place, which is what a drop on a device's middle means.
 */
import type { Anchor } from './floatingAnchor';
import { isCollapsed } from './collapse';
import { activePage } from './pages';
import { uid } from './id';
import { t } from '../i18n';
import { STATUS_COLOR_DARK } from '../theme';
import { useStore, type TopoEdge, type TopoNode } from '../state/store';

/** One end of a link being drawn. */
export interface NewLinkEnd {
  id: string;
  anchor?: Anchor;
  port?: string;
}

export type LinkRefusal = 'self' | 'folded';

/** Whether an object is an annotation: a line of text, a callout or a note.
 *  A line to or from one is a leader, not a cable. */
function isAnnotation(n: TopoNode | undefined): boolean {
  if (!n) return false;
  if (n.type === 'note') return true;
  const kind = (n.data as { deviceType?: string }).deviceType;
  return kind === 'text' || kind === 'callout';
}

/**
 * The link two ends make, or why none is: a link from an object to itself is
 * never what someone meant to draw, and a folded group's box stands for
 * several devices and is none of them, so a link to it has nowhere to be
 * kept.
 */
export function buildLink(
  source: NewLinkEnd,
  target: NewLinkEnd,
  nodes: readonly TopoNode[],
  id: string,
  folded: (nodeId: string) => boolean = isCollapsed,
): TopoEdge | LinkRefusal {
  if (source.id === target.id) return 'self';
  if (folded(source.id) || folded(target.id)) return 'folded';
  const byId = (x: string) => nodes.find((n) => n.id === x);
  const leader = isAnnotation(byId(source.id)) || isAnnotation(byId(target.id));
  const placed = Boolean(source.anchor || target.anchor);
  return {
    id,
    source: source.id,
    target: target.id,
    sourceHandle: null,
    targetHandle: null,
    type: 'live',
    data: {
      ...(leader ? { kind: 'leader' as const } : {}),
      sourcePortLabel: source.port ?? '',
      targetPortLabel: target.port ?? '',
      label: '',
      // A leader to a note is straight on purpose — a curved pointer at a
      // label is just harder to follow — and it points at nothing, so it has
      // no direction. A link between two devices names neither: `addEdge`
      // gives it the page's link style.
      ...(leader
        ? {
            pathType: 'straight' as const,
            direction: 'none' as const,
            width: 2,
            // A stored default, not a drawn one: what is saved must not depend
            // on which ground the person who drew it was using.
            color: STATUS_COLOR_DARK.unknown,
          }
        : {}),
      enabled: true,
      maintenance: false,
      healthRule: leader ? { type: 'manual' } : { type: 'both-endpoints' },
      // A placed end stays on its bearing as the devices move.
      ...(source.anchor ? { sourceAnchor: source.anchor } : {}),
      ...(target.anchor ? { targetAnchor: target.anchor } : {}),
      ...(placed ? { pinnedSides: true } : {}),
    },
  } as unknown as TopoEdge;
}

/** Makes the link on the page being drawn, as one step to undo, and selects
 *  it. A link to a folded group is refused with a message; one to itself
 *  makes nothing. Returns the new link's id, or null. */
export function createLink(source: NewLinkEnd, target: NewLinkEnd): string | null {
  const store = useStore.getState();
  const made = buildLink(source, target, activePage(store.doc).nodes, uid());
  if (made === 'folded') {
    store.setStatusMessage(t('canvas.linkToFolded'));
    return null;
  }
  if (made === 'self') return null;
  store.addEdge(made);
  useStore.getState().select(null, made.id);
  return made.id;
}
