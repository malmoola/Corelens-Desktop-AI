/**
 * A page as it prints: views that are hidden or set not to print left out,
 * the links to what is left out with them, and management links where the
 * page hides them. Every drawing export reads a page through this.
 */
import type { ProjectPage, TopoEdge, TopoNode } from '../state/store';
import { withoutHiddenManagement } from './drawnLinks';
import { allPrinted, isPrinted, layersOf } from './layers';

export function printedPage(page: Pick<ProjectPage, 'nodes' | 'edges' | 'canvas'>): { nodes: TopoNode[]; edges: TopoEdge[] } {
  const layers = layersOf(page.canvas.layers);
  // Management links the page hides are not in the document either.
  const pageEdges = withoutHiddenManagement(page.edges, page.canvas.hideManagement);
  if (allPrinted(layers)) {
    return { nodes: page.nodes, edges: pageEdges };
  }
  const nodes = page.nodes.filter((n) => isPrinted((n.data as { layers?: string[] }).layers, layers));
  const alive = new Set(nodes.map((n) => n.id));
  const edges = pageEdges.filter(
    (e) =>
      isPrinted((e.data as { layers?: string[] } | undefined)?.layers, layers) &&
      alive.has(e.source) &&
      alive.has(e.target),
  );
  return { nodes, edges };
}
