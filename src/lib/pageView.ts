import type { ProjectPage, TopoEdge, TopoNode } from '../state/store';
import { collapseView, type CollapsedView } from './collapse';
import { withoutHiddenLinks } from './drawnLinks';
import { allPrinted, isPrinted, isVisible, layersOf } from './layers';

/** The objects on the views that are shown (or, while printing, printed). */
function onShownLayers(
  nodes: TopoNode[],
  canvas: Pick<ProjectPage['canvas'], 'layers'>,
  printing: boolean,
): { shown: TopoNode[]; anyHidden: boolean; shows: (of: string[] | undefined) => boolean } {
  const layers = layersOf(canvas.layers);
  const shows = (of: string[] | undefined) => (printing ? isPrinted : isVisible)(of, layers);
  const anyHidden = printing ? !allPrinted(layers) : layers.some((l) => !l.visible);
  const shown = anyHidden ? nodes.filter((n) => shows((n.data as { layers?: string[] }).layers)) : nodes;
  return { shown, anyHidden, shows };
}

/**
 * The page as it is being looked at: the views that are hidden (or, while
 * printing, not printed) taken out, management and logical links out where
 * the page hides them, and folded groups drawn as their boxes. Everything after
 * this (folding, routing, hops) reasons about the diagram as it is seen.
 */
export function pageView(
  nodes: TopoNode[],
  edges: TopoEdge[],
  canvas: Pick<ProjectPage['canvas'], 'layers' | 'hideManagement' | 'hideLogical'>,
  folded: Set<string>,
  printing: boolean,
): CollapsedView {
  const open = openPage(nodes, edges, canvas, printing);
  // Which side a link leaves by, and where on it, is `layoutLinks`' answer
  // — worked out for the page as drawn, folded boxes included — so the
  // links themselves pass through untouched and none is handed a new object
  // because a device somewhere else moved.
  return collapseView(open.nodes, open.edges, folded);
}

/** The same with every folded group open: what a folded box is made from. */
export function openPage(
  nodes: TopoNode[],
  edges: TopoEdge[],
  canvas: Pick<ProjectPage['canvas'], 'layers' | 'hideManagement' | 'hideLogical'>,
  printing: boolean,
): CollapsedView {
  const { shown, anyHidden, shows } = onShownLayers(nodes, canvas, printing);
  const alive = new Set(shown.map((n) => n.id));
  const drawnEdges = withoutHiddenLinks(edges, canvas);
  const shownEdges = anyHidden
    ? drawnEdges.filter(
        (e) =>
          shows((e.data as { layers?: string[] } | undefined)?.layers) &&
          // A link whose device is on a hidden view has nowhere to land.
          alive.has(e.source) &&
          alive.has(e.target),
      )
    : drawnEdges;
  return { nodes: shown, edges: shownEdges };
}

/** The objects of `pageView` alone, without its links: what a frame of a
 *  drag needs, since a drag moves objects and changes no link. */
export function pageViewNodes(
  nodes: TopoNode[],
  canvas: Pick<ProjectPage['canvas'], 'layers'>,
  folded: Set<string>,
  printing: boolean,
): TopoNode[] {
  return collapseView(onShownLayers(nodes, canvas, printing).shown, [], folded).nodes;
}
