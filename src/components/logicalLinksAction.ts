/** Hiding and showing a page's logical links, from wherever it is asked. */
import { activePage } from '../lib/pages';
import { isLogicalLink } from '../lib/linkStyle';
import { useStore, type TopoEdge } from '../state/store';
import { t } from '../i18n';

const counts = new WeakMap<readonly TopoEdge[], number>();
/** How many of a page's links are logical, counted once for each list. */
export function logicalLinks(edges: readonly TopoEdge[]): number {
  let n = counts.get(edges);
  if (n === undefined) {
    n = edges.filter((e) => isLogicalLink(e.data)).length;
    counts.set(edges, n);
  }
  return n;
}

/**
 * Hides the open page's logical links, or shows them again. Nothing is
 * deleted. One that is selected is let go of first: a link nobody can see
 * must not be what the next Delete takes.
 */
export function hideLogicalLinks(hide: boolean): void {
  const s = useStore.getState();
  const { edges } = activePage(s.doc);
  if (hide) {
    const going = edges.filter((e) => isLogicalLink(e.data));
    if (going.some((e) => e.id === s.selectedEdgeId)) s.select(null, null);
    const selected = going.filter((e) => e.selected);
    if (selected.length > 0) s.onEdgesChange(selected.map((e) => ({ id: e.id, type: 'select', selected: false })));
  }
  s.setCanvas({ hideLogical: hide || undefined });
  s.setStatusMessage(t(hide ? 'drawn.logicalHidden' : 'drawn.logicalShown', { count: logicalLinks(edges) }));
}
