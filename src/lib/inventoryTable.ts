/**
 * The Inventory screen's table: every device in the project, what it is,
 * where it is, what software it runs, when a crawl last read it, and where
 * it stands against the lifecycle table.
 *
 * The rows are built from the same device list as the as-built device
 * table (`drawnDevices` in tableCsv.ts), so the two never disagree on which
 * devices there are.
 *
 * **Version drift is "differs from the most common", never "older".** A
 * release string is compared only as text against the release most devices
 * of the same vendor and model run; which of two releases is newer depends
 * on each vendor's numbering, and a guess at that would be a claim the
 * app cannot stand behind. Where no release is the most common (one device
 * each, or a tie), nothing is flagged.
 */
import { baselineSummary, matches, newestPerBaseline, verdictsFor } from './baselines';
import { toCsv } from './csv';
import type { BaselineVerdict } from './ipc';
import { LIFECYCLE_RANK, lifecycleState, type LifecycleRow, type LifecycleState } from './lifecycle';
import { matchesQuery, splitQuery, type QueryTerm } from './queryGrammar';
import { lastReadOf } from './inventory';
import { releaseOf } from './release';
import { drawnDevices, primaryAddressOf } from './tableCsv';
import { writeXlsx } from './xlsx';
import type { ProjectDocument } from '../state/store';
import { t, type MessageKey } from '../i18n';

export interface InventoryRow {
  nodeId: string;
  page: string;
  label: string;
  address: string;
  vendor: string;
  model: string;
  serial: string;
  /** What the device reported, whole: a `show version` first line or an
   *  SNMP description. */
  software: string;
  /** The release read from it (`releaseOf`). Empty when none is known. */
  release: string;
  site: string;
  /** The rack and the lowest U, as `R2 U12`. */
  rack: string;
  /** When a crawl last read the device's tables; null when none has. */
  lastRead: number | null;
  lifecycle: LifecycleState;
  /** Whether the release differs from the one most devices of the same
   *  vendor and model run. */
  drift: boolean;
  /** That most common release, where there is one. */
  usual: string | null;
  /** The device against its group's golden configurations, in a few words;
   *  empty where none applies or none has been judged. */
  baseline: string;
  /** Whether any of them differs; null where none applies. */
  baselineDiffers: boolean | null;
}

const norm = (s: string) => s.trim().toLowerCase().replace(/\s+/g, ' ');

/** Devices of one model are compared with each other; the vendor is part of
 *  the key so two vendors' look-alike model names stay apart. No model, no
 *  group. */
const modelKey = (vendor: string, model: string) => (model.trim() ? `${norm(vendor)}\u0000${norm(model)}` : null);

export interface ModelVersions {
  /** The vendor and model as one key, for choosing this model alone
   *  (`filterInventory`). */
  key: string;
  vendor: string;
  model: string;
  devices: number;
  /** Each release with how many run it, most first; a device that reports
   *  no version is counted under the empty release, last. */
  versions: { release: string; count: number }[];
  /** The single most common release, or null where none is (a tie, or no
   *  device of the model reports one). */
  usual: string | null;
}

type ModelRowFields = Pick<InventoryRow, 'vendor' | 'model' | 'release'>;

/** Each model on the project with the releases its devices run. */
export function modelVersions(rows: readonly ModelRowFields[]): ModelVersions[] {
  const groups = new Map<string, { vendor: string; model: string; counts: Map<string, number>; devices: number }>();
  for (const r of rows) {
    const key = modelKey(r.vendor, r.model);
    if (!key) continue;
    let g = groups.get(key);
    if (!g) {
      g = { vendor: r.vendor, model: r.model, counts: new Map(), devices: 0 };
      groups.set(key, g);
    }
    g.devices += 1;
    g.counts.set(r.release, (g.counts.get(r.release) ?? 0) + 1);
  }
  const out: ModelVersions[] = [];
  for (const [key, g] of groups) {
    const versions = [...g.counts.entries()]
      .map(([release, count]) => ({ release, count }))
      .sort((a, b) => Number(a.release === '') - Number(b.release === '') || b.count - a.count || a.release.localeCompare(b.release, undefined, { numeric: true }));
    const known = versions.filter((v) => v.release !== '');
    const top = known[0];
    const usual = top && (known.length === 1 || known[1]!.count < top.count) ? top.release : null;
    out.push({ key, vendor: g.vendor, model: g.model, devices: g.devices, versions, usual });
  }
  return out.sort((a, b) => a.model.localeCompare(b.model, undefined, { numeric: true }) || a.vendor.localeCompare(b.vendor));
}

/** Every device in the project as a row, in page order, with the golden
 *  configurations' verdicts where they have been judged. */
export function inventoryRows(doc: Pick<ProjectDocument, 'pages'>, lifecycle: readonly LifecycleRow[], today: string, verdicts: readonly BaselineVerdict[] = []): InventoryRow[] {
  const base = drawnDevices(doc).map(({ id, d, page }): InventoryRow => {
    const software = d.osVersion?.trim() ?? '';
    const model = d.model?.trim() ?? '';
    const judged = newestPerBaseline(verdictsFor(verdicts, d));
    return {
      nodeId: id,
      page,
      label: d.label,
      address: primaryAddressOf(d)?.address ?? '',
      vendor: d.vendor?.trim() ?? '',
      model,
      serial: d.serial?.trim() ?? '',
      software,
      release: releaseOf(software),
      site: d.site?.trim() ?? '',
      rack: [d.rack?.trim(), d.rackU !== undefined ? `U${d.rackU}` : ''].filter(Boolean).join(' '),
      lastRead: lastReadOf(d.inventory),
      lifecycle: lifecycleState(model, lifecycle, today).state,
      drift: false,
      usual: null,
      baseline: baselineSummary(judged),
      baselineDiffers: judged.length ? judged.some((v) => !matches(v)) : null,
    };
  });
  const usual = new Map<string, string | null>();
  for (const m of modelVersions(base)) usual.set(modelKey(m.vendor, m.model)!, m.usual);
  return base.map((r) => {
    const key = modelKey(r.vendor, r.model);
    const u = key ? (usual.get(key) ?? null) : null;
    return { ...r, usual: u, drift: !!u && r.release !== '' && r.release !== u };
  });
}

// ------------------------------------------------------------------ filter

const FIELDS: Record<string, string> = {
  name: 'name', device: 'name',
  address: 'address', ip: 'address',
  vendor: 'vendor',
  model: 'model',
  serial: 'serial',
  version: 'version', release: 'version', software: 'version',
  site: 'site',
  rack: 'rack',
  lifecycle: 'lifecycle', state: 'lifecycle',
  drift: 'drift',
  page: 'page',
  golden: 'baseline', baseline: 'baseline',
};

/** Matched whole: `lifecycle:current` must not also find something else. */
const EXACT = new Set(['lifecycle', 'drift']);

/** The words a lifecycle state answers to: the one stored and short forms. */
const LIFECYCLE_WORDS: Record<LifecycleState, string[]> = {
  unsupported: ['unsupported', 'eos', 'support'],
  unsold: ['unsold', 'eol', 'sale'],
  current: ['current'],
  unknown: ['unknown'],
};

export function parseInventoryQuery(query: string): QueryTerm[] {
  return splitQuery(query, (name) => FIELDS[name] ?? null);
}

export function inventoryRowMatches(row: InventoryRow, terms: readonly QueryTerm[]): boolean {
  if (terms.length === 0) return true;
  return matchesQuery(terms, {
    text: [row.label, row.address, row.vendor, row.model, row.serial, row.software, row.site, row.rack].join(' '),
    values: (field) => {
      switch (field) {
        case 'name': return [row.label];
        case 'address': return [row.address];
        case 'vendor': return [row.vendor];
        case 'model': return [row.model];
        case 'serial': return [row.serial];
        case 'version': return [row.release, row.software];
        case 'site': return [row.site];
        case 'rack': return [row.rack];
        case 'lifecycle': return LIFECYCLE_WORDS[row.lifecycle];
        case 'drift': return row.drift ? ['yes', 'true'] : ['no', 'false'];
        case 'page': return [row.page];
        // The words in the cell, and whether it differs, matches or has none.
        case 'baseline': return [row.baseline, row.baselineDiffers === null ? 'none' : row.baselineDiffers ? 'differs' : 'matches'];
        default: return [];
      }
    },
    exact: (field) => EXACT.has(field),
  });
}

/**
 * The rows the screen shows: those the typed filter matches and, where a
 * model is chosen (a `ModelVersions.key`), only that vendor's model. The
 * model is compared whole, not as text the way `model:` is, so choosing
 * one model does not also show another whose name merely starts the same.
 */
export function filterInventory(rows: readonly InventoryRow[], terms: readonly QueryTerm[], model: string | null): InventoryRow[] {
  return rows.filter((r) => (model === null || modelKey(r.vendor, r.model) === model) && inventoryRowMatches(r, terms));
}

// -------------------------------------------------------------------- sort

export type InventoryColumn = 'label' | 'address' | 'vendor' | 'model' | 'serial' | 'release' | 'site' | 'rack' | 'lastRead' | 'lifecycle' | 'baseline';

export const INVENTORY_COLUMNS: readonly InventoryColumn[] = ['label', 'address', 'vendor', 'model', 'serial', 'release', 'site', 'rack', 'lastRead', 'lifecycle', 'baseline'];

const byText = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });

/**
 * The rows sorted by one column, `dir` 1 ascending and -1 descending. An
 * empty cell goes last either way: a column sorted to find the oldest read
 * should not open on the devices never read. Ties fall back to the name.
 */
export function sortInventory(rows: readonly InventoryRow[], key: InventoryColumn, dir: 1 | -1): InventoryRow[] {
  const empty = (r: InventoryRow) => (key === 'lastRead' ? r.lastRead === null : key === 'lifecycle' ? false : r[key] === '');
  const compare = (a: InventoryRow, b: InventoryRow): number => {
    if (key === 'lastRead') return (a.lastRead ?? 0) - (b.lastRead ?? 0);
    if (key === 'lifecycle') return LIFECYCLE_RANK[a.lifecycle] - LIFECYCLE_RANK[b.lifecycle];
    return byText(a[key], b[key]);
  };
  return [...rows].sort((a, b) => {
    const ea = empty(a);
    const eb = empty(b);
    if (ea !== eb) return ea ? 1 : -1;
    return dir * compare(a, b) || byText(a.label, b.label);
  });
}

// ------------------------------------------------------------------ export

const STATE_KEY = (s: LifecycleState): MessageKey => `lifecycle.state.${s}` as MessageKey;

/** The table as a header and rows, the columns the screen shows and the
 *  whole software text beside the release. */
export function inventoryTableRows(rows: readonly InventoryRow[]): unknown[][] {
  return [
    [
      t('inventory.col.label'), t('inventory.col.address'), t('inventory.col.vendor'), t('inventory.col.model'),
      t('inventory.col.serial'), t('inventory.col.software'), t('inventory.col.release'), t('inventory.col.usual'),
      t('inventory.col.site'), t('inventory.col.rack'), t('inventory.col.lastRead'), t('inventory.col.lifecycle'), t('inventory.col.baseline'), t('inventory.col.page'),
    ],
    // The time read is ISO 8601 whatever the Times setting: a CSV is sorted
    // and compared by other tools.
    ...rows.map((r) => [
      r.label, r.address, r.vendor, r.model, r.serial, r.software, r.release, r.drift ? (r.usual ?? '') : '',
      r.site, r.rack, r.lastRead ? new Date(r.lastRead).toISOString() : '', t(STATE_KEY(r.lifecycle)), r.baseline, r.page,
    ]),
  ];
}

export function inventoryCsv(rows: readonly InventoryRow[]): string {
  return toCsv(inventoryTableRows(rows));
}

export function inventoryWorkbook(rows: readonly InventoryRow[], when = new Date()): Uint8Array {
  return writeXlsx([{ name: t('nav.inventory'), rows: inventoryTableRows(rows) }], when);
}
