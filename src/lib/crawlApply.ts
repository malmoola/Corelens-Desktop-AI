/**
 * The document after a discovery's accepted changes are written to one of
 * its pages.
 *
 * What the review applies and what the assistant draws go through here, so
 * a run is written the same way whoever asked: the changes applied, what
 * earlier draws left behind folded away, new links in the page's link
 * style, and the checks on anything removed gone with it.
 *
 * Pure: a document in, a document out. No check is added here.
 */
import { foldEarlierDraws } from './earlierDraws';
import { linkStyleDefaults } from './linkDefaults';
import { applyChanges, type Change } from './reconcile';
import type { ProjectDocument, TopoEdge, TopoNode } from '../state/store';

export interface CrawlApplied {
  doc: ProjectDocument;
  /** The devices this added that are on the page afterwards. */
  added: TopoNode[];
  /** How many links it added. */
  links: number;
  /** How many devices it updated with what the run read. */
  updated: number;
  /** How many links already drawn it corrected, and how many went into
   *  the port-channel they are cables of. */
  corrected: { links: number; folded: number };
  /** What earlier draws left behind and this one folded away. */
  tidied: { devices: number; links: number };
}

export function crawlChangesOn(doc: ProjectDocument, pageId: string, accepted: readonly Change[]): CrawlApplied {
  const page = doc.pages.find((p) => p.id === pageId);
  if (!page || accepted.length === 0) return { doc, added: [], links: 0, updated: 0, corrected: { links: 0, folded: 0 }, tidied: { devices: 0, links: 0 } };
  const before = new Set(page.edges.map((e) => e.id));
  const applied = applyChanges(page, accepted);
  // What earlier draws left behind goes with this one. Nothing with a
  // check on it is folded away.
  const next = foldEarlierDraws(applied, new Set(doc.probes.map((p) => p.objectId)));
  // New links take the page's link style, as a link drawn by hand does.
  const style = linkStyleDefaults(page.canvas.linkStyle);
  const edges = next.edges.map((e) => (before.has(e.id) ? e : ({ ...e, data: { ...style, ...(e.data ?? {}) } } as TopoEdge)));
  const kept = new Set([...next.nodes.map((n) => n.id), ...edges.map((e) => e.id)]);
  const removed = new Set([...page.nodes, ...page.edges].map((o) => o.id).filter((id) => !kept.has(id)));
  return {
    doc: {
      ...doc,
      pages: doc.pages.map((p) => (p.id === pageId ? { ...p, nodes: next.nodes, edges } : p)),
      // Checks on anything removed go with it.
      probes: removed.size ? doc.probes.filter((p) => !removed.has(p.objectId)) : doc.probes,
    },
    added: applied.added.filter((n) => kept.has(n.id)),
    links: edges.filter((e) => !before.has(e.id)).length,
    updated: new Set(accepted.filter((c) => c.kind === 'changed' && c.patch).map((c) => c.patch!.id)).size,
    corrected: {
      links: new Set(accepted.filter((c) => c.kind === 'changed' && c.subject === 'link').map((c) => c.id)).size,
      folded: new Set(accepted.filter((c) => c.kind === 'changed' && c.subject === 'link').flatMap((c) => c.removeEdgeIds ?? [])).size,
    },
    tidied: { devices: next.devices, links: next.links },
  };
}
