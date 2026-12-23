/**
 * Undo history that survives closing the app.
 *
 * Kept on this machine only — the webview's IndexedDB, never the project file
 * or any export. History holds what was deleted, which is not something a
 * package sent to a colleague should carry.
 *
 * Each history entry shares every object that did not change with its
 * neighbours, so two hundred steps of a large diagram cost little more than
 * the diagram. Packing keeps that sharing: every device, link and page is
 * written once, and entries refer to it by index. Unpacking rebuilds the same
 * sharing.
 *
 * History belongs to one save. It is stored with the save's timestamp and
 * restored only when the project on disk still carries that timestamp — so an
 * undo can never step into the history of some other version of the file.
 */
import type { HistoryEntry, ProjectPage, TopoEdge, TopoNode } from '../state/store';

interface PackedPage {
  /** The page's own fields, without its nodes and edges. */
  shell: Omit<ProjectPage, 'nodes' | 'edges'>;
  nodes: number[];
  edges: number[];
}

interface PackedEntry {
  activePageId: string;
  pages: number[];
  probes: number;
  customShapes: number | null;
  /** Null for every entry written before the register existed. */
  ipam?: number | null;
  /** The rest of what a step holds, each null where the project has none. */
  racks: number | null;
  stacks: number | null;
  deviceTemplates: number | null;
  intentRules: number | null;
  assertions: number | null;
  lifecycle: number | null;
}

/** The parts of a step that are one object each, written once and referred
 *  to by index like everything else. */
const WHOLE = ['racks', 'stacks', 'deviceTemplates', 'intentRules', 'assertions', 'lifecycle'] as const;

export interface PackedHistory {
  /** 2 since a kept step holds all of a step. A history written as 1 held
   *  the pages, checks, shapes and register only; undone over a document it
   *  put those back and left the racks, stacks and tables as they are now,
   *  so it is not read. */
  version: 2;
  /** The `updatedAt` of the save this history belongs to. */
  stamp: number;
  /** Every distinct device, link, page, probe list and shape list, once. */
  pool: unknown[];
  past: PackedEntry[];
  future: PackedEntry[];
}

export function packHistory(stamp: number, past: HistoryEntry[], future: HistoryEntry[]): PackedHistory {
  const pool: unknown[] = [];
  const index = new Map<object, number>();
  const put = (obj: object, make: () => unknown): number => {
    const at = index.get(obj);
    if (at !== undefined) return at;
    // Reserved before `make`, which may put children of its own.
    const slot = pool.length;
    pool.push(null);
    index.set(obj, slot);
    pool[slot] = make();
    return slot;
  };
  const whole = (obj: object | undefined): number | null => (obj ? put(obj, () => obj) : null);
  const packEntry = (e: HistoryEntry): PackedEntry => ({
    activePageId: e.activePageId,
    pages: e.pages.map((page) =>
      put(page, () => {
        const { nodes, edges, ...shell } = page;
        return {
          shell,
          nodes: nodes.map((n) => put(n, () => n)),
          edges: edges.map((ed) => put(ed, () => ed)),
        } satisfies PackedPage;
      }),
    ),
    probes: put(e.probes, () => e.probes),
    customShapes: e.customShapes ? put(e.customShapes, () => e.customShapes) : null,
    ipam: e.ipam ? put(e.ipam, () => e.ipam) : null,
    racks: whole(e.racks),
    stacks: whole(e.stacks),
    deviceTemplates: whole(e.deviceTemplates),
    intentRules: whole(e.intentRules),
    assertions: whole(e.assertions),
    lifecycle: whole(e.lifecycle),
  });
  return { version: 2, stamp, pool, past: past.map(packEntry), future: future.map(packEntry) };
}

export function unpackHistory(packed: PackedHistory): { past: HistoryEntry[]; future: HistoryEntry[] } {
  const pages = new Map<number, ProjectPage>();
  const pageAt = (i: number): ProjectPage => {
    let page = pages.get(i);
    if (!page) {
      const p = packed.pool[i] as PackedPage;
      page = {
        ...p.shell,
        nodes: p.nodes.map((n) => packed.pool[n] as TopoNode),
        edges: p.edges.map((e) => packed.pool[e] as TopoEdge),
      } as ProjectPage;
      pages.set(i, page);
    }
    return page;
  };
  const unpackEntry = (e: PackedEntry): HistoryEntry => {
    const entry: HistoryEntry = {
      activePageId: e.activePageId,
      pages: e.pages.map(pageAt),
      probes: packed.pool[e.probes] as HistoryEntry['probes'],
      customShapes: e.customShapes === null ? undefined : (packed.pool[e.customShapes] as HistoryEntry['customShapes']),
      ipam: e.ipam == null ? undefined : (packed.pool[e.ipam] as HistoryEntry['ipam']),
    };
    // Each as its own key even when empty: Undo spreads a step over the
    // document, and a key left out would leave today's value standing.
    for (const key of WHOLE) {
      const at = e[key];
      (entry as unknown as Record<string, unknown>)[key] = at == null ? undefined : packed.pool[at];
    }
    return entry;
  };
  return { past: packed.past.map(unpackEntry), future: packed.future.map(unpackEntry) };
}

// ---------------------------------------------------------------- IndexedDB

const DB_NAME = 'corelens-history';
/** Where the history was kept under the app's earlier name. Read, never
 *  written: a project whose history is not under the current name yet finds
 *  it here until its next save puts it there. */
const PREVIOUS_DB_NAMES = ['coreview-history'];
const STORE = 'projects';

function openDb(name = DB_NAME): Promise<IDBDatabase> | null {
  if (typeof indexedDB === 'undefined') return null;
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(name, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(STORE);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function withStore<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>, name = DB_NAME): Promise<T | undefined> {
  const opening = openDb(name);
  if (!opening) return undefined;
  const db = await opening;
  try {
    return await new Promise<T>((resolve, reject) => {
      const req = run(db.transaction(STORE, mode).objectStore(STORE));
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
  } finally {
    db.close();
  }
}

/** Keeps a project's history for the save stamped `stamp`. Failure to store
 *  it is not an error the operator needs to see: undo still works this
 *  session, it just does not outlive it. */
export async function saveHistory(projectId: string, stamp: number, past: HistoryEntry[], future: HistoryEntry[]): Promise<void> {
  try {
    await withStore('readwrite', (s) => s.put(packHistory(stamp, past, future), projectId));
  } catch (err) {
    console.warn('undo history not kept:', err);
  }
}

/** The history kept for this project, if it belongs to the save stamped
 *  `stamp`; otherwise none. */
export async function loadHistory(
  projectId: string,
  stamp: number,
): Promise<{ past: HistoryEntry[]; future: HistoryEntry[] } | null> {
  try {
    let packed = (await withStore('readonly', (s) => s.get(projectId))) as PackedHistory | undefined;
    if (!packed) packed = await fromPreviousName(projectId);
    return keptHistory(packed, stamp);
  } catch {
    return null;
  }
}

/** What was kept, unpacked, when it is in the form read today and belongs
 *  to the save stamped `stamp`; otherwise none. */
export function keptHistory(
  packed: PackedHistory | undefined,
  stamp: number,
): { past: HistoryEntry[]; future: HistoryEntry[] } | null {
  if (!packed || packed.version !== 2 || packed.stamp !== stamp) return null;
  return unpackHistory(packed);
}

async function fromPreviousName(projectId: string): Promise<PackedHistory | undefined> {
  // Opening a database that is not there creates it, so ask first.
  const existing = typeof indexedDB.databases === 'function' ? await indexedDB.databases() : [];
  for (const name of PREVIOUS_DB_NAMES) {
    if (!existing.some((db) => db.name === name)) continue;
    const packed = (await withStore('readonly', (s) => s.get(projectId), name)) as PackedHistory | undefined;
    if (packed) return packed;
  }
  return undefined;
}

export async function deleteHistory(projectId: string): Promise<void> {
  try {
    await withStore('readwrite', (s) => s.delete(projectId));
  } catch {
    /* nothing kept, nothing to delete */
  }
}
