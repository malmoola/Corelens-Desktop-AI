/**
 * Evidence handles and coverage, in words.
 *
 * A fact of a collection run is named by a handle that says what the fact
 * is, never where the database keeps it:
 *
 * - `ev:<run>/<device>/<seq>/<table>/<h12>`, a row of a typed table, `seq`
 *   being its line in the command log (0 when no line stands behind it);
 * - `ev:<run>/link/<a_dev>:<a_if>~<b_dev>:<b_if>/<h12>`, a link Corelens
 *   derived, and `ev:<run>/l3/…` a layer-3 adjacency.
 *
 * `h12` is the first 12 hex digits of the SHA-256 of the fact as canonical
 * JSON. The backend resolves a handle (`cite_resolve`); this file takes one
 * apart and says what a cite, a kept reply and a table's coverage mean.
 */
import type { Cite, CiteResolved, Coverage, RawReply } from './ipc';
import { tableName } from './discoveryNames';
import { formatTime, type TimeFormat } from './timeFormat';
import { t } from '../i18n';

export type Handle =
  | { kind: 'row'; run: string; device: string; seq: number; table: string; h12: string }
  | { kind: 'link' | 'l3'; run: string; ends: string; h12: string };

const H12 = /^[0-9a-f]{12}$/;

/** A handle taken apart, or `null` for text that is not one. */
export function parseHandle(text: string): Handle | null {
  const trimmed = text.trim();
  if (!trimmed.startsWith('ev:')) return null;
  const rest = trimmed.slice(3);
  const slash = rest.indexOf('/');
  if (slash <= 0) return null;
  const run = rest.slice(0, slash);
  const tail = rest.slice(slash + 1);
  for (const kind of ['link', 'l3'] as const) {
    if (!tail.startsWith(`${kind}/`)) continue;
    const body = tail.slice(kind.length + 1);
    const last = body.lastIndexOf('/');
    if (last < 0) return null;
    const ends = body.slice(0, last);
    const h12 = body.slice(last + 1);
    return H12.test(h12) && ends.includes('~') ? { kind, run, ends, h12 } : null;
  }
  const parts = tail.split('/');
  if (parts.length !== 4) return null;
  const [device = '', seqText = '', table = '', h12 = ''] = parts;
  if (!device || !/^\d+$/.test(seqText) || !/^[a-z0-9_]+$/.test(table) || !H12.test(h12)) return null;
  return { kind: 'row', run, device, seq: Number(seqText), table, h12 };
}

/** Characters a handle never holds: what stands around it in prose,
 *  Markdown and JSON. */
const STOPS = /[\s"'`[\]()<>{},;|*\\]/;
const HEX = /^[0-9a-f]$/;

/** A piece of a chat answer: words, or a handle as the model wrote it. */
export type AnswerPart = { text: string } | { handle: string };

/**
 * An answer cut into its words and its handles, the way the backend finds
 * them when it checks the answer: `ev:` at the start of a word, up to the
 * last `/` and twelve hex digits with nothing alphanumeric after them; a
 * full stop after the hash is not part of it.
 */
export function splitHandles(text: string): AnswerPart[] {
  const parts: AnswerPart[] = [];
  let plain = 0;
  let from = 0;
  for (;;) {
    const at = text.indexOf('ev:', from);
    if (at < 0) break;
    from = at + 3;
    if (at > 0 && /[\p{L}\p{N}_-]/u.test(text[at - 1] ?? '')) continue;
    let end = at;
    while (end < text.length && !STOPS.test(text[end] ?? '')) end++;
    const word = text.slice(at, end);
    let cut = -1;
    for (let k = word.lastIndexOf('/'); k >= 0; k = word.lastIndexOf('/', k - 1)) {
      const hash = word.slice(k + 1, k + 13);
      const after = word[k + 13];
      if (hash.length === 12 && [...hash].every((c) => HEX.test(c)) && (after === undefined || !/[\p{L}\p{N}]/u.test(after))) {
        cut = k + 13;
        break;
      }
      if (k === 0) break;
    }
    if (cut < 0) continue;
    if (at > plain) parts.push({ text: text.slice(plain, at) });
    parts.push({ handle: word.slice(0, cut) });
    plain = at + cut;
    from = plain;
  }
  if (plain < text.length) parts.push({ text: text.slice(plain) });
  return parts;
}

/**
 * A handle as a chip shows it: the table and the device, or the link's
 * ends. The table by the name a person reads (`MAC table` for
 * `mac_table`), and the device by `deviceName` where whoever shows the
 * chip knows what the device is called: a handle holds the collector's own
 * name for it, which nobody typed and nothing else on the screen says.
 */
export function handleChip(handle: string, deviceName: (id: string) => string = (id) => id): string {
  const h = parseHandle(handle);
  if (!h) return handle;
  if (h.kind === 'row') return t('cite.chipRow', { table: tableName(h.table), device: deviceName(h.device) });
  return t(h.kind === 'link' ? 'cite.chipLink' : 'cite.chipL3', { ends: h.ends.replace('~', ' ↔ ') });
}

/**
 * What each device a set of facts cites is called. A fact names its device
 * as the run read it; the cites behind it name the collector's own id for
 * the device the row was read from. Where every cite of a fact is of one
 * device, that device is the fact's, and its id is read as the fact's
 * name; an id no fact settles is left as it is.
 */
export function citedDeviceNames(facts: readonly { device: string; cites: readonly Pick<Cite, 'device'>[] }[]): (id: string) => string {
  const names = new Map<string, string>();
  for (const f of facts) {
    const ids = new Set(f.cites.map((c) => c.device));
    if (ids.size !== 1 || !f.device) continue;
    const [id] = [...ids];
    if (id !== undefined && !names.has(id)) names.set(id, f.device);
  }
  return (id) => names.get(id) ?? id;
}

/** A time as the reader's chosen format gives it, or as a document's own
 *  clock writes it. */
export type TimeWords = TimeFormat | ((ms: number) => string);

function when(ms: number | null, format: TimeWords): string | null {
  if (ms === null || !Number.isFinite(ms)) return null;
  return typeof format === 'function' ? format(ms) : formatTime(ms, format);
}

/**
 * Where a fact came from in one line: the command and the device, and the
 * time with what it means — Corelens's clock when the reply arrived, or
 * when the files were imported.
 */
export function citeLabel(cite: Cite, format: TimeFormat = 'local-24'): string {
  const what = t('cite.fromCommand', { command: cite.command ?? t('cite.noCommand'), device: cite.device });
  const time = when(cite.at, format);
  if (time === null) return t('cite.withoutTime', { what });
  return t(cite.atKind === 'import' ? 'cite.imported' : 'cite.replied', { what, time });
}

/** What became of the reply a fact was read from. */
export function rawLabel(raw: RawReply): string | null {
  switch (raw.state) {
    case 'kept':
      return null;
    case 'notKept':
      return t('cite.rawNotKept', { count: raw.keptRuns });
    case 'none':
      return t('cite.rawNone');
  }
}

/** A resolved handle in one line. */
export function resolvedLabel(resolved: CiteResolved, format: TimeFormat = 'local-24'): string {
  if (resolved.state === 'changed') return t('cite.changed');
  if (resolved.cite.table === 'l3' && resolved.derivedFrom.length === 0) {
    // An adjacency records no rows of its own: it is the subnet both ends
    // share, and the routing protocols that confirm it.
    const subnet = typeof resolved.row.subnet === 'string' ? resolved.row.subnet : '';
    const protos = typeof resolved.row.proto === 'string' ? resolved.row.proto.split(',').filter(Boolean) : [];
    return protos.length > 0 ? t('cite.derivedL3Confirmed', { subnet, proto: protos.join(', ') }) : t('cite.derivedL3', { subnet });
  }
  if (resolved.cite.table === 'link' || resolved.cite.table === 'l3') {
    if (resolved.derivedFrom.length === 0) return t('cite.derivedUnrecorded');
    const from = resolved.derivedFrom.map((e) => t('cite.fromCommand', { command: e.cmd ?? e.command, device: e.device })).join('; ');
    return t('cite.derived', { count: resolved.derivedFrom.length, from });
  }
  return citeLabel(resolved.cite, format);
}

const NOT_RUN = {
  skipped: 'coverage.notRun.skipped',
  refused: 'coverage.notRun.refused',
  unsupported: 'coverage.notRun.unsupported',
  planSkipped: 'coverage.notRun.planSkipped',
  notSent: 'coverage.notRun.notSent',
  notCaptured: 'coverage.notRun.notCaptured',
  deviceFailed: 'coverage.notRun.deviceFailed',
} as const;

/**
 * Why a table holds what it does, never an empty table read as a pass:
 * found nothing when asked, failed, not asked and why, or nothing on this
 * platform feeds it.
 */
export function coverageLabel(coverage: Coverage, format: TimeWords = 'local-24'): string {
  switch (coverage.state) {
    case 'collected':
      return t('coverage.collected', { count: coverage.rows });
    case 'ranEmpty': {
      const time = when(coverage.at, format);
      if (time === null) return t('coverage.ranEmptyUntimed', { command: coverage.command });
      return t(coverage.atKind === 'import' ? 'coverage.ranEmptyImported' : 'coverage.ranEmpty', { command: coverage.command, time });
    }
    case 'failed':
      return coverage.error
        ? t('coverage.failedBecause', { command: coverage.command, status: coverage.status, error: coverage.error })
        : t('coverage.failed', { command: coverage.command, status: coverage.status });
    case 'notRun': {
      const key = NOT_RUN[coverage.status as keyof typeof NOT_RUN] ?? 'coverage.notRun.other';
      const said = t(key, { command: coverage.command ?? t('cite.noCommand'), status: coverage.status });
      return coverage.reason ? t('coverage.because', { said, reason: coverage.reason }) : said;
    }
    case 'notPlanned':
      return t('coverage.notPlanned');
  }
}
