import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';

/**
 * What is on a device, a note or a link only while a canvas is showing it:
 * whether it is selected, whether it is being dragged or resized, and the
 * size the canvas last measured it at. The canvas keeps these on the object
 * itself, which is how it is handed them back on the next draw; they say
 * something about a window, not about the network, and they differ from
 * one computer to the next.
 */
export const NODE_VIEW = ['selected', 'dragging', 'resizing', 'measured'] as const;
export const EDGE_VIEW = ['selected'] as const;

/** `o` without the named fields; `o` itself when it has none of them. */
function without<T extends object>(o: T, fields: readonly string[]): T {
  let out: Record<string, unknown> | null = null;
  for (const field of fields) {
    if (!(field in o)) continue;
    out ??= { ...(o as Record<string, unknown>) };
    delete out[field];
  }
  return (out ?? o) as T;
}

/** `items` with `each` applied; `items` itself when nothing came back different. */
export function mapKeeping<T>(items: readonly T[], each: (item: T) => T): T[] {
  let out: T[] | null = null;
  for (let i = 0; i < items.length; i += 1) {
    const next = each(items[i]!);
    if (next !== items[i] && !out) out = items.slice(0, i);
    out?.push(next);
  }
  return out ?? (items as T[]);
}

/** A device or note as it is written and read: nothing of the view on it. */
export const nodeWithoutView = (n: TopoNode): TopoNode => without(n, NODE_VIEW);

/** A link as it is written and read: nothing of the view on it. */
export const edgeWithoutView = (e: TopoEdge): TopoEdge => without(e, EDGE_VIEW);

/** A page with nothing of the view on its objects; the page itself when
 *  there was nothing to take off. */
export function pageWithoutView(page: ProjectPage): ProjectPage {
  const nodes = mapKeeping(page.nodes ?? [], nodeWithoutView);
  const edges = mapKeeping(page.edges ?? [], edgeWithoutView);
  return nodes === page.nodes && edges === page.edges ? page : { ...page, nodes, edges };
}

/**
 * The document as it is written: to the project's own storage, to the copy
 * kept in a shared folder, to the copy kept against a crash, to a file.
 *
 * What is selected, and what a canvas measured, stay with the window they
 * belong to. Written out, a project opened with its last selection still
 * marked (and the inspector on it), and the same drawing saved from two
 * computers differed by whatever each had measured. The document itself is
 * handed back when there is nothing to take off, so a save of a page nobody
 * has selected anything on copies nothing.
 */
export function withoutViewState(doc: ProjectDocument): ProjectDocument {
  if (!doc || typeof doc !== 'object') return doc;
  if (Array.isArray(doc.pages)) {
    const pages = mapKeeping(doc.pages, pageWithoutView);
    return pages === doc.pages ? doc : { ...doc, pages };
  }
  // A document stored before there were pages keeps its devices and links
  // on itself. A copy kept aside is made from what is stored, in whatever
  // shape that is, before anything has read it into today's.
  const flat = doc as unknown as { nodes?: TopoNode[]; edges?: TopoEdge[] };
  if (!Array.isArray(flat.nodes) && !Array.isArray(flat.edges)) return doc;
  const nodes = Array.isArray(flat.nodes) ? mapKeeping(flat.nodes, nodeWithoutView) : flat.nodes;
  const edges = Array.isArray(flat.edges) ? mapKeeping(flat.edges, edgeWithoutView) : flat.edges;
  return nodes === flat.nodes && edges === flat.edges ? doc : ({ ...doc, nodes, edges } as unknown as ProjectDocument);
}
