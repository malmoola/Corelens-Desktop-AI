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

function when(ms: number | null, format: TimeFormat): string | null {
  return ms === null || !Number.isFinite(ms) ? null : formatTime(ms, format);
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
export function coverageLabel(coverage: Coverage, format: TimeFormat = 'local-24'): string {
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
