import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { entriesOf } from './ipam';
import { uid } from './id';
import { DEFAULT_PAGE_CANVAS, newPage } from './pages';

/** Shapes that are boxes by definition and keep card proportions; everything
 *  else that is a device draws as a glyph, whose bounds are square since
 *  So the selection ring and resize corners sit on the drawn symbol. */
const BOXY = new Set(['rectangle', 'rounded', 'circle', 'diamond', 'cloud', 'text', 'zone', 'callout']);

/** The square a device glyph is drawn at when placed today. */
const GLYPH = 76;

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
 * Bring a document up to date on open.
 *
 * Two steps, in order: first the page wrapping (above), then the
 * device-glyph squaring, which now runs across every page drawn as symbols
 * rather than one flat node list. Both are idempotent, so opening an
 * already-migrated document changes nothing.
 */
export function migrateDocument(raw: unknown): { doc: ProjectDocument; changed: number } {
  const { doc: wrappedDoc, wrapped } = toPagesShape(raw);
  let changed = wrapped ? 1 : 0;

  /** Links taken out below, whose checks go with them. */
  const dangling = new Set<string>();
  const pages = wrappedDoc.pages.map((page): ProjectPage => {
    // A page drawn as cards shows every device as a box, resized freely: a
    // device wider than it is tall there is the size it was given, and
    // squaring it would undo that at every open.
    const cards = (page.canvas?.nodeStyle ?? 'glyph') === 'card';
    const nodes = page.nodes.map((n): TopoNode => {
      if (n.type !== 'device' || cards) return n;
      const d = n.data as DeviceNodeData;
      if (BOXY.has(d.deviceType)) return n;
      const w = n.width ?? 0;
      const h = n.height ?? 0;
      // The tell of an un-migrated glyph: the old default box, or any node
      // wider than it is tall by more than a little. A deliberately-resized
      // square glyph (already w≈h) is left alone.
      const isOldBox = (w === 168 && h === 92) || (w > 0 && h > 0 && Math.abs(w - h) > 12);
      if (!isOldBox) return n;
      changed += 1;
      // Keep the centre so the device does not appear to jump.
      const cx = n.position.x + w / 2;
      const cy = n.position.y + h / 2;
      return {
        ...n,
        width: GLYPH,
        height: GLYPH,
        position: { x: cx - GLYPH / 2, y: cy - GLYPH / 2 },
      } as TopoNode;
    });
    // A link drawn onto a group folded into one box was stored against the
    // box's own id, which no document has: it can never be drawn again, and
    // is taken out here with whatever check was put on it.
    const edges = page.edges.filter((e) => !isFoldedBox(e.source) && !isFoldedBox(e.target));
    if (edges.length !== page.edges.length) {
      changed += page.edges.length - edges.length;
      for (const e of page.edges) if (isFoldedBox(e.source) || isFoldedBox(e.target)) dangling.add(e.id);
      return { ...page, nodes, edges };
    }
    return { ...page, nodes };
  });

  // The address register's held addresses became records with a kind.
  // `reservations` shipped in 6bfeee6 and lasted one morning, so this will
  // find it in very few projects — but dropping it silently would lose the
  // only part of the register a person had typed by hand.
  let ipam = wrappedDoc.ipam;
  if (ipam?.reservations?.length) {
    ipam = { ...ipam, entries: entriesOf(ipam), reservations: undefined };
    changed += 1;
  }

  const probes = dangling.size ? wrappedDoc.probes.filter((p) => !dangling.has(p.objectId)) : wrappedDoc.probes;
  return { doc: { ...wrappedDoc, pages, probes, ...(ipam ? { ipam } : {}) }, changed };
}

/** Whether an id is a folded group's own box and not anything in the
 *  document (`lib/collapse` names them; said again here, where the store's
 *  types are all this file may lean on). */
function isFoldedBox(id: string): boolean {
  return id.startsWith('collapsed:');
}
