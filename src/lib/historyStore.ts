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
 * written once, and entries refer to it by number. Unpacking rebuilds the
 * same sharing.
 *
 * What is kept is one piece of text. An object handed to IndexedDB is copied
 * part by part on the thread the canvas draws on, which for a thousand
 * devices held the window still for a sixth of a second at every save. A
 * piece of text is copied in one go; and each object's part of it is written
 * out once and kept for as long as the object is, so a save after one edit
 * writes out the one device that changed. A stencil's picture, which every
 * device drawn with it carries, is kept once beside the text (`longStrings`).
 *
 * History belongs to one save. It is stored with the save's timestamp and
 * restored only when the project on disk still carries that timestamp — so an
 * undo can never step into the history of some other version of the file.
 */
import type { HistoryEntry, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import { fatten, leanJson, LongStrings } from './longStrings';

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
  /** The racks, the stacks and the device templates: absent from every
   *  entry written before they were kept, null where the project had none. */
  racks?: number | null;
  stacks?: number | null;
  deviceTemplates?: number | null;
  intentRules?: number | null;
  assertions?: number | null;
  lifecycle?: number | null;
}

/** The parts of a step that are one object each. */
const WHOLE = ['racks', 'stacks', 'deviceTemplates', 'intentRules', 'assertions', 'lifecycle'] as const;

/** The history as it was kept before it was kept as text: still read. */
export interface PooledHistory {
  version: 1;
  /** The `updatedAt` of the save this history belongs to. */
  stamp: number;
  /** Every distinct device, link, page, probe list and shape list, once. */
  pool: unknown[];
  past: PackedEntry[];
  future: PackedEntry[];
}

export interface PackedHistory {
  version: 2;
  /** The `updatedAt` of the save this history belongs to. */
  stamp: number;
  /** The long strings the text refers to, each once, by number. */
  strings: Record<number, string>;
  /** A `HistoryText`, as JSON, its long strings replaced by their marks. */
  text: string;
}

/** What `PackedHistory.text` holds. */
interface HistoryText {
  /** Every distinct device, link, probe list and the like, once, by number. */
  pool: Record<string, unknown>;
  /** Every distinct page, once, by number. */
  pages: Record<string, PackedPage>;
  past: PackedEntry[];
  future: PackedEntry[];
}

/*
 * What is remembered from one save to the next, for as long as the objects
 * themselves are: the number each was given, and its text. The document's
 * objects are never changed in place (a change makes a new one), which is
 * what lets an object's text be kept.
 */
let nextNumber = 1;
const numberOf = new WeakMap<object, number>();
/** A piece of the text, and the long strings it refers to. */
interface Written {
  text: string;
  longs: readonly number[];
}
const NO_LONGS: readonly number[] = [];
const textOf = new WeakMap<object, Written>();
const jsonOf = new WeakMap<object, Written>();
const longStrings = new LongStrings();
interface PageNote extends Written {
  number: number;
  nodes: readonly TopoNode[];
  edges: readonly TopoEdge[];
  nodeNumbers: number[];
  edgeNumbers: number[];
}
const noteOf = new WeakMap<ProjectPage, PageNote>();

/** A value written out, its long strings by their marks. */
function write(value: unknown): Written {
  let longs: number[] | null = null;
  const text = leanJson(value, (long) => {
    const n = longStrings.numberOf(long);
    (longs ??= []).push(n);
    return n;
  });
  return { text: text ?? 'null', longs: longs ?? NO_LONGS };
}

/** A value's JSON, kept for an object so a page's settings are not written
 *  out again for every step that left them alone. */
function json(value: unknown): Written {
  if (value === null || typeof value !== 'object') return write(value);
  let written = jsonOf.get(value);
  if (!written) {
    written = write(value);
    jsonOf.set(value, written);
  }
  return written;
}

export function packHistory(stamp: number, past: HistoryEntry[], future: HistoryEntry[]): PackedHistory {
  const pool: string[] = [];
  const pages: string[] = [];
  const pooled = new Set<number>();
  // The long strings this history refers to.
  const strings: Record<number, string> = {};
  const using = (longs: readonly number[]): void => {
    for (const n of longs) strings[n] ??= longStrings.at(n)!;
  };
  // The version of each page packed last, by the page's id: the next version
  // differs from it by the one or two objects its step changed, and what is
  // the same object in the same place is not looked up again.
  const last = new Map<string, PageNote>();

  /** An object's number, and its text into the pool the first time. */
  const put = (obj: object): number => {
    let n = numberOf.get(obj);
    if (n === undefined) {
      n = nextNumber++;
      numberOf.set(obj, n);
    }
    if (!pooled.has(n)) {
      pooled.add(n);
      let written = textOf.get(obj);
      if (!written) {
        const own = write(obj);
        written = { text: `"${n}":${own.text}`, longs: own.longs };
        textOf.set(obj, written);
      }
      if (written.longs.length) using(written.longs);
      pool.push(written.text);
    }
    return n;
  };
  /** The numbers of a page's objects; `was` is the version packed before. */
  const numbers = <T extends object>(list: readonly T[], was: readonly T[] | undefined, wasNumbers: number[] | undefined): number[] => {
    const out = new Array<number>(list.length);
    for (let i = 0; i < list.length; i++) {
      const x = list[i]!;
      out[i] = was && wasNumbers && was[i] === x ? wasNumbers[i]! : put(x);
    }
    return out;
  };
  /** A page packed at an earlier save: only what this pool lacks is put. */
  const putAgain = <T extends object>(list: readonly T[], was: readonly T[] | undefined): void => {
    for (let i = 0; i < list.length; i++) if (!was || was[i] !== list[i]) put(list[i]!);
  };
  const paged = new Set<number>();
  const putPage = (page: ProjectPage): number => {
    let note = noteOf.get(page);
    if (note && paged.has(note.number)) return note.number;
    const was = last.get(page.id);
    if (note) {
      putAgain(page.nodes, was?.nodes);
      putAgain(page.edges, was?.edges);
    } else {
      const { nodes, edges, ...shell } = page;
      const nodeNumbers = numbers(nodes, was?.nodes, was?.nodeNumbers);
      const edgeNumbers = numbers(edges, was?.edges, was?.edgeNumbers);
      const longs: number[] = [];
      const fields = Object.entries(shell)
        .filter(([, v]) => v !== undefined)
        .map(([k, v]) => {
          const written = json(v);
          longs.push(...written.longs);
          return `${JSON.stringify(k)}:${written.text}`;
        });
      const number = nextNumber++;
      note = {
        number,
        nodes,
        edges,
        nodeNumbers,
        edgeNumbers,
        longs,
        text: `"${number}":{"shell":{${fields.join(',')}},"nodes":[${nodeNumbers.join(',')}],"edges":[${edgeNumbers.join(',')}]}`,
      };
      noteOf.set(page, note);
    }
    if (note.longs.length) using(note.longs);
    paged.add(note.number);
    pages.push(note.text);
    last.set(page.id, note);
    return note.number;
  };
  const orNone = (obj: object | undefined): number | null => (obj ? put(obj) : null);
  const packEntry = (e: HistoryEntry): PackedEntry => ({
    activePageId: e.activePageId,
    pages: e.pages.map(putPage),
    probes: put(e.probes),
    customShapes: orNone(e.customShapes),
    ipam: orNone(e.ipam),
    racks: orNone(e.racks),
    stacks: orNone(e.stacks),
    deviceTemplates: orNone(e.deviceTemplates),
    intentRules: orNone(e.intentRules),
    assertions: orNone(e.assertions),
    lifecycle: orNone(e.lifecycle),
  });
  const entries = { past: past.map(packEntry), future: future.map(packEntry) };
  return {
    version: 2,
    stamp,
    strings,
    text: `{"pool":{${pool.join(',')}},"pages":{${pages.join(',')}},"past":${JSON.stringify(entries.past)},"future":${JSON.stringify(entries.future)}}`,
  };
}

export function unpackHistory(packed: PackedHistory | PooledHistory): { past: HistoryEntry[]; future: HistoryEntry[] } {
  // The earlier form names its objects by their place in a list, this one by
  // number: read the same way.
  const kept: HistoryText | PooledHistory =
    packed.version === 1 ? packed : fatten(JSON.parse(packed.text) as HistoryText, (n) => packed.strings[n]);
  const pool = kept.pool as Record<number, unknown>;
  const packedPages = ('pages' in kept ? kept.pages : kept.pool) as Record<number, PackedPage>;
  const pages = new Map<number, ProjectPage>();
  const pageAt = (i: number): ProjectPage => {
    let page = pages.get(i);
    if (!page) {
      const p = packedPages[i]!;
      page = {
        ...p.shell,
        nodes: p.nodes.map((n) => pool[n] as TopoNode),
        edges: p.edges.map((e) => pool[e] as TopoEdge),
      } as ProjectPage;
      pages.set(i, page);
    }
    return page;
  };
  const at = <T>(i: number | null | undefined): T | undefined => (i == null ? undefined : (pool[i] as T));
  const unpackEntry = (e: PackedEntry): HistoryEntry => {
    const entry: HistoryEntry = {
      activePageId: e.activePageId,
      pages: e.pages.map(pageAt),
      probes: pool[e.probes] as HistoryEntry['probes'],
      customShapes: at(e.customShapes),
      ipam: at(e.ipam),
    };
    // A step kept in this form says what there was of each, none included,
    // as an own key: Undo spreads a step over the document, and a key left
    // out would leave today's value standing. One kept in the earlier form
    // says nothing of them.
    if (packed.version === 2) for (const key of WHOLE) (entry as unknown as Record<string, unknown>)[key] = at(e[key]);
    return entry;
  };
  return { past: kept.past.map(unpackEntry), future: kept.future.map(unpackEntry) };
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
    let packed = (await withStore('readonly', (s) => s.get(projectId))) as Kept | undefined;
    if (!packed) packed = await fromPreviousName(projectId);
    return keptHistory(packed, stamp);
  } catch {
    return null;
  }
}

/** What was kept, unpacked, when it is in the form written today and belongs
 *  to the save stamped `stamp`; otherwise none. The earlier form held the
 *  pages, checks, shapes and register only: undone over a document it put
 *  those back and left the racks, stacks and tables as they are now, so it
 *  is not offered. */
export function keptHistory(packed: Kept | undefined, stamp: number): { past: HistoryEntry[]; future: HistoryEntry[] } | null {
  if (!packed || packed.version !== 2 || packed.stamp !== stamp) return null;
  return unpackHistory(packed);
}

/** What a project's slot may hold: this form or the earlier one. */
type Kept = PackedHistory | PooledHistory;

async function fromPreviousName(projectId: string): Promise<Kept | undefined> {
  // Opening a database that is not there creates it, so ask first.
  const existing = typeof indexedDB.databases === 'function' ? await indexedDB.databases() : [];
  for (const name of PREVIOUS_DB_NAMES) {
    if (!existing.some((db) => db.name === name)) continue;
    const packed = (await withStore('readonly', (s) => s.get(projectId), name)) as Kept | undefined;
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
