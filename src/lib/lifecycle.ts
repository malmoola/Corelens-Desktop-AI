/**
 * A lifecycle table the operator supplies.
 *
 * Device42 and SolarWinds report end-of-sale and end-of-support by looking
 * the model up with the vendor. Corelens makes no such call and never will;
 * what it can do is read a table the operator keeps — a CSV of model,
 * end-of-sale date, end-of-support date — and say which drawn devices are
 * past either date. The table is the operator's own, stored in the project,
 * and nothing ships pre-filled. A model that is not in the table is
 * reported as unknown, never as fine.
 */
import { parseCsv, toCsv } from './csv';
import { allNodes } from './pages';
import type { ProjectDocument } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { isDevice } from './deviceKind';

export interface LifecycleRow {
  /** The model as the vendor writes it; matched case-insensitively, and a
   *  table row may be a prefix (`WS-C2960X`) of a drawn model. */
  model: string;
  /** ISO dates, `YYYY-MM-DD`, or empty where the vendor has not said. */
  endOfSale: string;
  endOfSupport: string;
  note: string;
}

export type LifecycleState = 'unsupported' | 'unsold' | 'current' | 'unknown';

export interface LifecycleVerdict {
  nodeId: string;
  label: string;
  model: string;
  state: LifecycleState;
  endOfSale: string;
  endOfSupport: string;
  /** The table row that decided it, as its model. */
  matched: string | null;
}

const norm = (s: string) => s.trim().toLowerCase().replace(/\s+/g, ' ');

/**
 * What a heading has to say to be a column, the most telling wording first.
 *
 * A vendor's bulletin carries more than two dates: the day the end was
 * announced, the end of sale, the last day of support. The first heading
 * that loosely matched used to be taken, so "End-of-Life Announcement Date"
 * was read as the end of support and a model was past support, years early,
 * from the day its end was announced. Each column is the heading that says
 * it most plainly, a heading that names an announcement is neither date, and
 * one that names support is not the end of sale for carrying "(EOS)".
 */
const HEADERS: Record<keyof LifecycleRow, { says: RegExp[]; not?: RegExp }> = {
  model: { says: [/^(model|product|part|sku|pid)/i] },
  endOfSale: { says: [/sale|last.?day.?to.?order|end.?of.?order/i, /eos\b/i], not: /announce|support/i },
  endOfSupport: { says: [/support/i, /end.?of.?life|eol\b/i], not: /announce/i },
  note: { says: [/note|comment|remark/i] },
};

/** A date as `YYYY-MM-DD`, from that, or from `DD/MM/YYYY` or `MM/DD/YYYY`
 *  where the day cannot be mistaken for a month; anything else is dropped
 *  rather than guessed. */
export function isoDate(raw: string): string {
  const t = raw.trim();
  const iso = /^(\d{4})-(\d{2})-(\d{2})/.exec(t);
  if (iso) return `${iso[1]}-${iso[2]}-${iso[3]}`;
  const slash = /^(\d{1,2})[/.](\d{1,2})[/.](\d{4})$/.exec(t);
  if (slash) {
    const a = Number(slash[1]);
    const b = Number(slash[2]);
    const y = slash[3];
    // Only one reading if one number cannot be a month.
    if (a > 12 && b <= 12) return `${y}-${String(b).padStart(2, '0')}-${String(a).padStart(2, '0')}`;
    if (b > 12 && a <= 12) return `${y}-${String(a).padStart(2, '0')}-${String(b).padStart(2, '0')}`;
  }
  return '';
}

/** Reads the operator's CSV. Columns are found by their headings; a file
 *  with no model column is refused with the reason. */
export function readLifecycleCsv(text: string): { rows: LifecycleRow[]; problems: string[]; read: Partial<Record<'model' | 'endOfSale' | 'endOfSupport', string>> } {
  const grid = parseCsv(text).filter((r) => r.some((c) => c.trim()));
  const problems: string[] = [];
  const head = grid[0] ?? [];
  const column = (key: keyof LifecycleRow) => {
    const { says, not } = HEADERS[key];
    for (const wording of says) {
      const i = head.findIndex((h) => wording.test(h.trim()) && !(not && not.test(h)));
      if (i >= 0) return i;
    }
    return -1;
  };
  const at = { model: column('model'), endOfSale: column('endOfSale'), endOfSupport: column('endOfSupport'), note: column('note') };
  // Which heading was read as which, so it can be seen and not assumed.
  const named = (i: number) => (i >= 0 ? { v: (head[i] ?? '').trim() } : null);
  const read = {
    ...(named(at.model) ? { model: named(at.model)!.v } : {}),
    ...(named(at.endOfSale) ? { endOfSale: named(at.endOfSale)!.v } : {}),
    ...(named(at.endOfSupport) ? { endOfSupport: named(at.endOfSupport)!.v } : {}),
  };
  if (at.model < 0) return { rows: [], problems: ['No model column: the first row needs a heading such as Model, Product or Part.'], read };
  if (at.endOfSale < 0 && at.endOfSupport < 0) problems.push('No end-of-sale or end-of-support column was found; every row will read as unknown.');
  const rows: LifecycleRow[] = [];
  const seen = new Set<string>();
  grid.slice(1).forEach((r, i) => {
    const model = (r[at.model] ?? '').trim();
    if (!model) return;
    const key = norm(model);
    if (seen.has(key)) {
      problems.push(`Row ${i + 2}: ${model} is listed twice; the first is kept.`);
      return;
    }
    seen.add(key);
    const date = (idx: number) => {
      if (idx < 0) return '';
      const raw = (r[idx] ?? '').trim();
      if (!raw) return '';
      const d = isoDate(raw);
      if (!d) problems.push(`Row ${i + 2}: "${raw}" is not a date this reads (YYYY-MM-DD).`);
      return d;
    };
    rows.push({ model, endOfSale: date(at.endOfSale), endOfSupport: date(at.endOfSupport), note: at.note < 0 ? '' : (r[at.note] ?? '').trim() });
  });
  return { rows, problems, read };
}

/** The table row for a drawn model: an exact match first, then the longest
 *  row whose model is a prefix of it. */
export function lifecycleFor(model: string, rows: readonly LifecycleRow[]): LifecycleRow | null {
  const m = norm(model);
  if (!m) return null;
  const exact = rows.find((r) => norm(r.model) === m);
  if (exact) return exact;
  let best: LifecycleRow | null = null;
  for (const r of rows) {
    const rm = norm(r.model);
    if (rm && m.startsWith(rm) && (!best || rm.length > norm(best.model).length)) best = r;
  }
  return best;
}

/** One model against the table: past support, past sale, current, or not
 *  in the table (also a row with neither date). */
export function lifecycleState(model: string, rows: readonly LifecycleRow[], today: string): { state: LifecycleState; row: LifecycleRow | null } {
  const row = lifecycleFor(model, rows);
  let state: LifecycleState = 'unknown';
  if (row) {
    if (row.endOfSupport && row.endOfSupport <= today) state = 'unsupported';
    else if (row.endOfSale && row.endOfSale <= today) state = 'unsold';
    else if (row.endOfSale || row.endOfSupport) state = 'current';
  }
  return { state, row };
}

/** Worst first, for sorting. */
export const LIFECYCLE_RANK: Record<LifecycleState, number> = { unsupported: 0, unsold: 1, current: 2, unknown: 3 };

/** Every drawn device against the table, worst first: past support, past
 *  sale, current, then the models the table does not know. */
export function lifecycleVerdicts(doc: Pick<ProjectDocument, 'pages'>, rows: readonly LifecycleRow[], today: string): LifecycleVerdict[] {
  const out: LifecycleVerdict[] = [];
  for (const n of allNodes(doc)) {
    if (!isDevice(n)) continue;
    const d = n.data as DeviceNodeData;
    const model = d.model?.trim() ?? '';
    const { state, row } = lifecycleState(model, rows, today);
    out.push({ nodeId: n.id, label: d.label, model, state, endOfSale: row?.endOfSale ?? '', endOfSupport: row?.endOfSupport ?? '', matched: row?.model ?? null });
  }
  return out.sort((a, b) => LIFECYCLE_RANK[a.state] - LIFECYCLE_RANK[b.state] || a.label.localeCompare(b.label));
}

export function lifecycleCsv(verdicts: readonly LifecycleVerdict[]): string {
  return toCsv([
    ['Device', 'Model', 'State', 'End of sale', 'End of support', 'Matched'],
    ...verdicts.map((v) => [v.label, v.model, v.state, v.endOfSale, v.endOfSupport, v.matched ?? '']),
  ]);
}
