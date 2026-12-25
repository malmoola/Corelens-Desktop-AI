import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { entriesOf } from './ipam';
import { uid } from './id';
import { DEFAULT_PAGE_CANVAS, newPage } from './pages';
import { drawnSize } from './layoutFootprint';
import { edgeWithoutView, mapKeeping, nodeWithoutView } from './storedDocument';

/** Shapes that are boxes by definition and keep card proportions; everything
 *  else that is a device draws as a glyph, whose bounds are square since
 *  So the selection ring and resize corners sit on the drawn symbol. */
const BOXY = new Set(['rectangle', 'rounded', 'circle', 'diamond', 'cloud', 'text', 'zone', 'callout']);

/** The square a device glyph is drawn at when placed today. */
const GLYPH = drawnSize('glyph').width;

/** The shape a document was saved in introduced pages: one
 *  flat canvas, read here only on the way through `toPagesShape`. */
interface LegacyDocument {
  nodes?: TopoNode[];
  edges?: TopoEdge[];
  canvas?: ProjectPage['canvas'];
  probes?: ProjectDocument['probes'];
}

/**
 * Wraps a document saved into a single page named "Page 1" —
 * everything that was on it stays exactly where it was, just inside the new
 * shape. A no-op (beyond filling in a missing/stale activePageId) on a
 * document that already has pages, so this is safe to run unconditionally.
 */
function toPagesShape(raw: unknown): { doc: ProjectDocument; wrapped: boolean } {
  const r = (raw ?? {}) as Partial<ProjectDocument> & LegacyDocument;
  // Whatever belongs to the whole project — captured shapes, grid
  // snap, racks and anything added later — is carried over as it is. Rebuilding
  // the document from only the fields this function knows about dropped them
  // all on every open.
  const project: Partial<ProjectDocument> = { ...r };
  for (const own of ['nodes', 'edges', 'canvas', 'pages', 'activePageId', 'probes']) {
    delete (project as Record<string, unknown>)[own];
  }
  if (Array.isArray(r.pages) && r.pages.length > 0) {
    const activePageId =
      typeof r.activePageId === 'string' && r.pages.some((p) => p.id === r.activePageId)
        ? r.activePageId
        : r.pages[0]!.id;
    return { doc: { ...project, pages: r.pages, activePageId, probes: r.probes ?? [] }, wrapped: false };
  }
  const page: ProjectPage = {
    ...newPage('Page 1', uid()),
    nodes: r.nodes ?? [],
    edges: r.edges ?? [],
    canvas: r.canvas ?? { ...DEFAULT_PAGE_CANVAS },
  };
  return {
    doc: { ...project, pages: [page], activePageId: page.id, probes: r.probes ?? [] },
    wrapped: true,
  };
}

/**
 * A device as it is read on a page drawn as symbols: nothing of the view
 * it was saved from on it, and its symbol in a square.
 *
 * A symbol's box is square, so the selection ring and the corners sit on
 * what is drawn. One stored wider than it is tall is either from before
 * symbols were squared (the old default box) or was placed at a card's
 * footprint by something that did not ask how the page is drawn; either
 * way it is read as the square about the same middle, so it does not
 * appear to jump. A square a person resized (already w≈h) is left alone,
 * and so is every device on a page drawn as cards, where a box wider than
 * it is tall is the size it was given.
 */
function nodeAsRead(stored: TopoNode, cards: boolean): { node: TopoNode; squared: boolean } {
  const n = nodeWithoutView(stored);
  if (n.type !== 'device' || cards) return { node: n, squared: false };
  const d = n.data as DeviceNodeData;
  if (BOXY.has(d.deviceType)) return { node: n, squared: false };
  const w = n.width ?? 0;
  const h = n.height ?? 0;
  const wide = (w === 168 && h === 92) || (w > 0 && h > 0 && Math.abs(w - h) > 12);
  if (!wide) return { node: n, squared: false };
  const cx = n.position.x + w / 2;
  const cy = n.position.y + h / 2;
  return {
    node: { ...n, width: GLYPH, height: GLYPH, position: { x: cx - GLYPH / 2, y: cy - GLYPH / 2 } } as TopoNode,
    squared: true,
  };
}

/**
 * Pages as they are read, whether from a stored document or from a step of
 * its kept undo history: every object without the view it was saved from,
 * every symbol in its square. `squared` is how many symbols were read into
 * one. A page that needed nothing is handed back as it was.
 */
export function pagesAsRead(pages: readonly ProjectPage[]): { pages: ProjectPage[]; squared: number } {
  let squared = 0;
  const read = mapKeeping(pages, (page): ProjectPage => {
    // A page drawn as cards shows every device as a box, resized freely.
    const cards = (page.canvas?.nodeStyle ?? 'glyph') === 'card';
    const nodes = mapKeeping(page.nodes ?? [], (stored) => {
      const { node, squared: was } = nodeAsRead(stored, cards);
      if (was) squared += 1;
      return node;
    });
    const edges = mapKeeping(page.edges ?? [], edgeWithoutView);
    return nodes === page.nodes && edges === page.edges ? page : { ...page, nodes, edges };
  });
  return { pages: read, squared };
}

/**
 * Bring a document up to date as it is read.
 *
 * Nothing here is a change the person made, and none of it is a reason to
 * write the project out again: a document is read the same way every time
 * it is opened, and is stored in today's shape by the next save its owner
 * causes. Opening a project that somebody only wants to look at must not
 * rewrite it, least of all one kept in a folder other people open too.
 *
 * `changed` counts what was brought up to date. `reshaped` counts the part
 * of it that makes this a different document from the one its kept undo
 * history was taken from (the wrapping into pages, links taken out, the
 * register's records): such a document starts with no history. What
 * `pagesAsRead` does is not in `reshaped`, because a kept history is read
 * through it too.
 */
export function migrateDocument(raw: unknown): { doc: ProjectDocument; changed: number; reshaped: number } {
  const { doc: wrappedDoc, wrapped } = toPagesShape(raw);
  let reshaped = wrapped ? 1 : 0;

  const read = pagesAsRead(wrappedDoc.pages);
  /** Links taken out below, whose checks go with them. */
  const dangling = new Set<string>();
  const pages = read.pages.map((page): ProjectPage => {
    // A link drawn onto a group folded into one box was stored against the
    // box's own id, which no document has: it can never be drawn again, and
    // is taken out here with whatever check was put on it.
    const edges = page.edges.filter((e) => !isFoldedBox(e.source) && !isFoldedBox(e.target));
    if (edges.length === page.edges.length) return page;
    reshaped += page.edges.length - edges.length;
    for (const e of page.edges) if (isFoldedBox(e.source) || isFoldedBox(e.target)) dangling.add(e.id);
    return { ...page, edges };
  });

  // The address register's held addresses became records with a kind.
  // `reservations` shipped in 6bfeee6 and lasted one morning, so this will
  // find it in very few projects — but dropping it silently would lose the
  // only part of the register a person had typed by hand.
  let ipam = wrappedDoc.ipam;
  if (ipam?.reservations?.length) {
    ipam = { ...ipam, entries: entriesOf(ipam), reservations: undefined };
    reshaped += 1;
  }

  const probes = dangling.size ? wrappedDoc.probes.filter((p) => !dangling.has(p.objectId)) : wrappedDoc.probes;
  return { doc: { ...wrappedDoc, pages, probes, ...(ipam ? { ipam } : {}) }, changed: reshaped + read.squared, reshaped };
}

/** Whether an id is a folded group's own box and not anything in the
 *  document (`lib/collapse` names them; said again here, where the store's
 *  types are all this file may lean on). */
function isFoldedBox(id: string): boolean {
  return id.startsWith('collapsed:');
}
