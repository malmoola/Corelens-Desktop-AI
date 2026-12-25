/**
 * What a document has that the copy in the project's storage has not, and
 * the document whole again from the two.
 *
 * The copy of unsaved work is written every couple of seconds while
 * something is being drawn, on the thread the page is drawn on. Written
 * whole, a page of a thousand devices with their tables was nearly four
 * million characters: a tenth of a second each time, and a larger one did
 * not fit in what the browser engine keeps for a page, so there was no copy
 * at all. What was drawn since the last save is a few objects.
 *
 * A change to a document replaces what it changes and shares the rest, so
 * what is the same object is the same. A canvas keeps its own marks on the
 * objects it shows (what is selected, what it measured); those are of the
 * window, make a new object of nearly every device as a page is first
 * drawn, and are never looked at here.
 */
import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import { EDGE_VIEW, NODE_VIEW } from './storedDocument';

type Fields = Record<string, unknown>;

/** The fields that differ, and the names of those that are there no more. */
interface Patch {
  set?: Fields;
  gone?: string[];
}
/** What differs in a list whose items have ids: each item that is new or
 *  changed, and every id in order where the list holds others than it did,
 *  or the same in another order. */
interface ListChange {
  put: (Patch & { id: string })[];
  order?: string[];
}
interface PageChange extends Patch {
  id: string;
  nodes?: ListChange;
  edges?: ListChange;
}
export interface DocumentChange extends Patch {
  pages: PageChange[];
  probes?: ListChange;
}

const has = (o: object, k: string) => Object.prototype.hasOwnProperty.call(o, k);

function patchOf(base: object | undefined, now: object, skip: readonly string[]): Patch {
  const was = (base ?? {}) as Fields;
  const is = now as Fields;
  const set: Fields = {};
  const gone: string[] = [];
  for (const k of Object.keys(is)) if (!skip.includes(k) && is[k] !== undefined && (!has(was, k) || is[k] !== was[k])) set[k] = is[k];
  // A field that is there and undefined is not written, so it is gone too.
  for (const k of Object.keys(was)) if (!skip.includes(k) && was[k] !== undefined && is[k] === undefined) gone.push(k);
  return { ...(Object.keys(set).length ? { set } : {}), ...(gone.length ? { gone } : {}) };
}

function patched<T extends object>(base: T | undefined, patch: Patch): T {
  if (base && !patch.set && !patch.gone) return base;
  const out = { ...(base ?? {}), ...(patch.set ?? {}) } as Fields;
  for (const k of patch.gone ?? []) delete out[k];
  return out as T;
}

/** Undefined where nothing differs; null where the list cannot be told
 *  apart by its ids (an id missing, or there twice). */
function listChange<T extends { id: string }>(base: readonly T[], now: readonly T[], skip: readonly string[]): ListChange | undefined | null {
  if (base === now) return undefined;
  const was = new Map(base.map((x) => [x.id, x]));
  const ids = new Set(now.map((x) => x.id));
  if (was.size !== base.length || ids.size !== now.length || ids.has(undefined as unknown as string)) return null;
  const put: ListChange['put'] = [];
  for (const item of now) {
    const before = was.get(item.id);
    if (before === item) continue;
    const patch = patchOf(before, item, [...skip, 'id']);
    if (!before || patch.set || patch.gone) put.push({ id: item.id, ...patch });
  }
  const same = base.length === now.length && base.every((x, i) => x.id === now[i]!.id);
  if (same && put.length === 0) return undefined;
  return { put, ...(same ? {} : { order: now.map((x) => x.id) }) };
}

/** The list whole again; null where it names an item neither side has. */
function listWith<T extends { id: string }>(base: readonly T[], change: ListChange | undefined): T[] | null {
  if (!change) return base as T[];
  const items = new Map<string, T>(base.map((x) => [x.id, x]));
  for (const { id, set, gone } of change.put) {
    items.set(id, patched(items.get(id), { set: { ...set, id }, gone }));
  }
  const order = change.order ?? base.map((x) => x.id);
  const out: T[] = [];
  for (const id of order) {
    const item = items.get(id);
    if (!item) return null;
    out.push(item);
  }
  return out;
}

const PAGE_LISTS = ['id', 'nodes', 'edges'];
const DOCUMENT_LISTS = ['pages', 'probes'];

/** What `now` has that `base` has not, or null where that cannot be said
 *  and the document is to be written whole. */
export function changeOf(base: ProjectDocument, now: ProjectDocument): DocumentChange | null {
  const was = new Map(base.pages.map((p) => [p.id, p]));
  if (was.size !== base.pages.length || new Set(now.pages.map((p) => p.id)).size !== now.pages.length) return null;
  const pages: PageChange[] = [];
  for (const page of now.pages) {
    const before = was.get(page.id);
    if (before === page) {
      pages.push({ id: page.id });
      continue;
    }
    const nodes = listChange<TopoNode>(before?.nodes ?? [], page.nodes ?? [], NODE_VIEW);
    const edges = listChange<TopoEdge>(before?.edges ?? [], page.edges ?? [], EDGE_VIEW);
    if (nodes === null || edges === null) return null;
    pages.push({ id: page.id, ...patchOf(before, page, PAGE_LISTS), ...(nodes ? { nodes } : {}), ...(edges ? { edges } : {}) });
  }
  const probes = listChange(base.probes ?? [], now.probes ?? [], []);
  if (probes === null) return null;
  return { ...patchOf(base, now, DOCUMENT_LISTS), pages, ...(probes ? { probes } : {}) };
}

/** The document `changeOf` was asked about, from the same base; null where
 *  the base is not the one it was taken from. */
export function withChange(base: ProjectDocument, change: DocumentChange): ProjectDocument | null {
  if (!Array.isArray(change?.pages)) return null;
  const was = new Map(base.pages.map((p) => [p.id, p]));
  const pages: ProjectPage[] = [];
  for (const { id, set, gone, nodes, edges } of change.pages) {
    const before = was.get(id);
    if (!before && !set) return null;
    const nodesNow = listWith<TopoNode>(before?.nodes ?? [], nodes);
    const edgesNow = listWith<TopoEdge>(before?.edges ?? [], edges);
    if (!nodesNow || !edgesNow) return null;
    pages.push({ ...patched<ProjectPage>(before, { set, gone }), id, nodes: nodesNow, edges: edgesNow });
  }
  const probes = listWith(base.probes ?? [], change.probes);
  if (!probes) return null;
  return { ...patched(base, { set: change.set, gone: change.gone }), pages, probes };
}
