/**
 * Pages: more than one independent drawing in one project.
 *
 * Unlike a view (src/lib/layers.ts) — a filter over one shared canvas, where
 * an object can be on more than one and nothing has to move between them —
 * a page is a completely separate canvas: its own devices, links, layout,
 * grid, snap, colour choice and views. A rack elevation and a logical
 * topology are not the same drawing shown two ways; they are two drawings
 * that happen to describe the same site.
 *
 * Monitoring is deliberately not part of this: a project's probes stay one
 * flat list regardless of which page a device is drawn on — which
 * page something is drawn on is not the same question as whether it is
 * being checked.
 */
import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';

export const DEFAULT_PAGE_CANVAS: ProjectPage['canvas'] = {
  gridEnabled: true,
  // Dots for a page made from now on; a page saved before this said
  // nothing and keeps reading as lines, so nobody's habit moves under them.
  gridStyle: 'dots',
  snapEnabled: true,
  nodeStyle: 'glyph',
};

export function newPage(name: string, id: string): ProjectPage {
  // A new page folds parallel links; one saved before that was possible
  // says nothing and draws each, so nobody's diagram changes under them.
  return { id, name, nodes: [], edges: [], canvas: { ...DEFAULT_PAGE_CANVAS, foldParallel: true } };
}

/** The page being viewed and edited, falling back to the first page — a
 *  document always has at least one, but a stale activePageId (its page
 *  since removed) must not leave nothing selected. */
export function activePage(doc: ProjectDocument): ProjectPage {
  return doc.pages.find((p) => p.id === doc.activePageId) ?? doc.pages[0]!;
}

/** Patches the active page, and only the active page. */
export function withPage(doc: ProjectDocument, patch: Partial<ProjectPage>): ProjectDocument {
  const id = activePage(doc).id;
  return { ...doc, pages: doc.pages.map((p) => (p.id === id ? { ...p, ...patch } : p)) };
}

/*
 * These are asked for by every device and link on the canvas, once per
 * store change — and dragging a device changes the store every frame. Built
 * afresh each time, that was every device flattening and searching every
 * device: a million steps a frame at 1,000 devices, and dragging ran at two
 * frames a second. So each is built once per version of the page list and
 * shared by everything that asks during that change.
 *
 * Keyed on `doc.pages`, which is replaced whenever any page changes, so a
 * cached answer can never be a stale one. The arrays returned are shared:
 * read them, never mutate them.
 */
const nodesByPages = new WeakMap<ProjectPage[], TopoNode[]>();
const edgesByPages = new WeakMap<ProjectPage[], TopoEdge[]>();
const nodeIndexByPages = new WeakMap<ProjectPage[], Map<string, TopoNode>>();
const edgeIndexByPages = new WeakMap<ProjectPage[], Map<string, TopoEdge>>();

/** Every node across every page — for the things that do not care which
 *  page a device is drawn on: monitoring, status, event history. */
/** Only the pages are read, so a caller can subscribe to those alone. */
export function allNodes(doc: Pick<ProjectDocument, 'pages'>): TopoNode[] {
  let got = nodesByPages.get(doc.pages);
  if (!got) {
    got = doc.pages.flatMap((p) => p.nodes);
    nodesByPages.set(doc.pages, got);
  }
  return got;
}

/** Every link across every page. See allNodes. */
export function allEdges(doc: Pick<ProjectDocument, 'pages'>): TopoEdge[] {
  let got = edgesByPages.get(doc.pages);
  if (!got) {
    got = doc.pages.flatMap((p) => p.edges);
    edgesByPages.set(doc.pages, got);
  }
  return got;
}

const pageNodeIndexes = new WeakMap<TopoNode[], Map<string, TopoNode>>();

/** A node on one page by id, without searching. Keyed on the page's
 *  own node list, so a link reading its two ends from here re-renders only
 *  when one of them changes, not whenever any device anywhere moves. */
export function pageNodeById(page: ProjectPage, id: string): TopoNode | undefined {
  let index = pageNodeIndexes.get(page.nodes);
  if (!index) {
    index = new Map();
    for (const n of page.nodes) if (!index.has(n.id)) index.set(n.id, n);
    pageNodeIndexes.set(page.nodes, index);
  }
  return index.get(id);
}

const pageEdgeIndexes = new WeakMap<TopoEdge[], Map<string, TopoEdge>>();

/** A link on one page by id, without searching. See pageNodeById. */
export function pageEdgeById(page: ProjectPage, id: string): TopoEdge | undefined {
  let index = pageEdgeIndexes.get(page.edges);
  if (!index) {
    index = new Map();
    for (const e of page.edges) if (!index.has(e.id)) index.set(e.id, e);
    pageEdgeIndexes.set(page.edges, index);
  }
  return index.get(id);
}

/** A node on any page by id, without searching. The first page's
 *  wins if an id were ever repeated, as `allNodes(doc).find` did. */
export function nodeById(doc: ProjectDocument, id: string): TopoNode | undefined {
  let index = nodeIndexByPages.get(doc.pages);
  if (!index) {
    index = new Map();
    for (const n of allNodes(doc)) if (!index.has(n.id)) index.set(n.id, n);
    nodeIndexByPages.set(doc.pages, index);
  }
  return index.get(id);
}

/** A link on any page by id. See nodeById. */
export function edgeById(doc: ProjectDocument, id: string): TopoEdge | undefined {
  let index = edgeIndexByPages.get(doc.pages);
  if (!index) {
    index = new Map();
    for (const e of allEdges(doc)) if (!index.has(e.id)) index.set(e.id, e);
    edgeIndexByPages.set(doc.pages, index);
  }
  return index.get(id);
}

/**
 * `name`, or what a page of that name is called where it is taken: "Core 2"
 * beside "Core". A name that is only a page's number is not one somebody
 * chose, so where it is taken the page is numbered on as a new one is:
 * "Page 1 2" is no name for the second of two.
 */
export function freePageName(pages: readonly Pick<ProjectPage, 'name'>[], name: string): string {
  const base = name.trim();
  const taken = new Set(pages.map((p) => p.name.trim().toLowerCase()));
  if (base && !taken.has(base.toLowerCase())) return base;
  if (!base || /^page \d+$/i.test(base)) return nextPageName(pages);
  let n = 2;
  while (taken.has(`${base} ${n}`.toLowerCase())) n += 1;
  return `${base} ${n}`;
}

/**
 * The name a page is given when it is added without one: "Page" and a
 * number, counted on from the pages there are and never one already on a
 * tab. A page added to "Page 1" was called just "Page", and the one after
 * it "Page 2", so the tabs read Page 1, Page, Page 2.
 */
export function nextPageName(pages: readonly Pick<ProjectPage, 'name'>[]): string {
  const taken = new Set(pages.map((p) => p.name.trim().toLowerCase()));
  let n = pages.length + 1;
  while (taken.has(`page ${n}`)) n += 1;
  return `Page ${n}`;
}

/**
 * Adds a page, with a name that is not already taken — the same rule
 * src/lib/layers.ts uses for views. Becomes the active page: a page you just
 * added is the one you meant to start drawing on.
 *
 * `content` is additive and exists for generated pages: Path
 * Intelligence builds a small diagram of one application's path and needs it
 * to arrive as a page like any other — named uniquely, inheriting the link
 * style, made active — rather than through a second page mechanism of its own.
 * Existing callers pass nothing and get exactly what they got before.
 */
export function withNewPage(
  doc: ProjectDocument,
  name: string,
  id: string,
  content?: { nodes: TopoNode[]; edges: TopoEdge[] },
): ProjectDocument {
  const page = newPage(freePageName(doc.pages, name), id);
  if (content) {
    page.nodes = content.nodes;
    page.edges = content.edges;
  }
  // A new page inherits how this diagram draws links. The style is per page
  // because the canvas is, but "the default look of a link" is a property of
  // the diagram: saving it and then adding a page — which is what an import of
  // a multi-page drawing does for you — left the new page drawing links in the
  // built-in grey, and the setting looked as though it had not saved.
  const style = activePage(doc).canvas.linkStyle;
  if (style) page.canvas = { ...page.canvas, linkStyle: { ...style } };
  return { ...doc, pages: [...doc.pages, page], activePageId: id };
}

/**
 * Removing a page removes what was drawn on it — unlike removing a view,
 * which only removes a filter and leaves the network alone (a view is not a
 * container; a page is). Its probes are cascaded away with it, the same as
 * deleting the devices directly would.
 *
 * Refuses to remove the last page: a project with no pages at all is not a
 * smaller project, it is a broken one.
 */
export function withoutPage(doc: ProjectDocument, id: string): ProjectDocument {
  if (doc.pages.length <= 1) return doc;
  const removed = doc.pages.find((p) => p.id === id);
  if (!removed) return doc;
  const pages = doc.pages.filter((p) => p.id !== id);
  const goneIds = new Set([
    ...removed.nodes.map((n) => n.id),
    ...removed.edges.map((e) => e.id),
  ]);
  return {
    ...doc,
    pages,
    activePageId: doc.activePageId === id ? pages[0]!.id : doc.activePageId,
    probes: doc.probes.filter((p) => !goneIds.has(p.objectId)),
  };
}

/** Renames a page, refusing a blank name — an unnamed page is confusing in
 *  a tab strip in a way an unnamed view never was in a list with an icon. */
export function renamePage(doc: ProjectDocument, id: string, name: string): ProjectDocument {
  const trimmed = name.trim();
  if (!trimmed) return doc;
  return { ...doc, pages: doc.pages.map((p) => (p.id === id ? { ...p, name: trimmed } : p)) };
}

/**
 * A copy of one page with fresh ids throughout, so it shares no group
 * membership or link endpoint with the original — the same reasoning
 * src/lib/clipboard.ts's paste uses for a copied selection. No probes are
 * carried over, matching how paste never carries over monitoring either: a
 * duplicate is a starting point, not a live copy. Placed right after the
 * original and made active.
 */
export function duplicatePage(
  doc: ProjectDocument,
  id: string,
  newId: () => string,
): ProjectDocument {
  const source = doc.pages.find((p) => p.id === id);
  if (!source) return doc;

  const remap = new Map<string, string>();
  for (const n of source.nodes) remap.set(n.id, newId());

  const nodes = source.nodes.map((n) => {
    const data = { ...(n.data as Record<string, unknown>) };
    delete data.groupId;
    // Another box, so not in the original's rack U, as with paste.
    delete data.rackU;
    return { ...n, id: remap.get(n.id)!, data } as TopoNode;
  });
  const edges = source.edges.map((e) => ({
    ...e,
    id: newId(),
    source: remap.get(e.source)!,
    target: remap.get(e.target)!,
  })) as TopoEdge[];

  const copy: ProjectPage = {
    id: newId(),
    name: freePageName(doc.pages, `${source.name} copy`),
    nodes,
    edges,
    canvas: JSON.parse(JSON.stringify(source.canvas)) as ProjectPage['canvas'],
  };
  const at = doc.pages.findIndex((p) => p.id === id);
  const pages = [...doc.pages];
  pages.splice(at + 1, 0, copy);
  return { ...doc, pages, activePageId: copy.id };
}

/** Moves one page to a new position in the tab strip. */
export function reorderPages(doc: ProjectDocument, fromIndex: number, toIndex: number): ProjectDocument {
  if (fromIndex === toIndex || fromIndex < 0 || fromIndex >= doc.pages.length) return doc;
  const pages = [...doc.pages];
  const moved = pages.splice(fromIndex, 1)[0]!;
  pages.splice(Math.max(0, Math.min(toIndex, pages.length)), 0, moved);
  return { ...doc, pages };
}

/** Switches which page is being viewed and edited. A no-op for an id the
 *  document does not have, rather than leaving nothing active. */
export function setActivePage(doc: ProjectDocument, id: string): ProjectDocument {
  if (!doc.pages.some((p) => p.id === id)) return doc;
  return { ...doc, activePageId: id };
}
