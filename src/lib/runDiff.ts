/**
 * Comparing two runs and writing the comparison out.
 *
 * - **Two validation sessions**: per check, availability, average and 95th
 *   percentile response time before and after, and what got worse. A latency
 *   regression is a real change — the average up by a quarter *and* at least
 *   5 ms, or the 95th percentile up by half and at least 10 ms — so a check
 *   going from 1 ms to 2 ms is not reported as doubling.
 * - **Two crawls**: devices that appeared or went, firmware that changed,
 *   ports that went up or down, neighbours gained or lost, routes added or
 *   withdrawn.
 *
 * - **Two collection runs**: devices, links, neighbours, routes and overlays
 *   as the Rust comparison words them, then every fact of every table a
 *   device returned in both, grouped by device and then table, with each
 *   column's value on either side.
 *
 * All come out as rows, and rows go to Markdown or CSV.
 */
import { t } from '../i18n';
import { csvCell } from './csv';
import type { CollectionDiff, CrawledDevice, FactChange } from './ipc';
import { incompleteNote, readInPart } from './incomplete';
import { cabledNeighbours } from './neighbourKinds';

export interface ProbeSummary {
  probeId: string;
  samples: number;
  healthy: number;
  warning: number;
  down: number;
  avgRttMs: number | null;
  p95RttMs: number | null;
}

export interface DiffRow {
  subject: string;
  change: string;
  before: string;
  after: string;
  /** Worse, better or neither — for sorting and for the eye. */
  tone: 'worse' | 'better' | 'neutral';
  /** A row about one fact of one device's table: which, and each column. */
  fact?: { device: string; table: string; key: string; columns: FactChange['columns'] };
}

const up = (s: ProbeSummary) => {
  const judged = s.healthy + s.warning + s.down;
  return judged ? ((s.healthy + s.warning) / judged) * 100 : null;
};
const pct = (v: number | null) => (v === null ? '—' : `${Math.round(v * 10) / 10}%`);
const ms = (v: number | null) => (v === null ? '—' : `${Math.round(v * 10) / 10} ms`);

export function diffSessions(before: readonly ProbeSummary[], after: readonly ProbeSummary[], nameOf: (probeId: string) => string): DiffRow[] {
  const rows: DiffRow[] = [];
  const a = new Map(before.map((s) => [s.probeId, s]));
  const b = new Map(after.map((s) => [s.probeId, s]));
  for (const [id, s] of b) {
    const was = a.get(id);
    const name = nameOf(id);
    if (!was) {
      rows.push({ subject: name, change: 'Only in the second session', before: '—', after: `${pct(up(s))} up, ${ms(s.avgRttMs)}`, tone: 'neutral' });
      continue;
    }
    const [ua, ub] = [up(was), up(s)];
    if (ua !== null && ub !== null && Math.abs(ub - ua) >= 1) {
      rows.push({ subject: name, change: ub < ua ? 'Less available' : 'More available', before: pct(ua), after: pct(ub), tone: ub < ua ? 'worse' : 'better' });
    }
    if (was.avgRttMs !== null && s.avgRttMs !== null) {
      const d = s.avgRttMs - was.avgRttMs;
      if (d >= 5 && s.avgRttMs >= was.avgRttMs * 1.25) {
        rows.push({ subject: name, change: 'Slower on average', before: ms(was.avgRttMs), after: ms(s.avgRttMs), tone: 'worse' });
      } else if (-d >= 5 && was.avgRttMs >= s.avgRttMs * 1.25) {
        rows.push({ subject: name, change: 'Faster on average', before: ms(was.avgRttMs), after: ms(s.avgRttMs), tone: 'better' });
      }
    }
    if (was.p95RttMs !== null && s.p95RttMs !== null) {
      const d = s.p95RttMs - was.p95RttMs;
      if (d >= 10 && s.p95RttMs >= was.p95RttMs * 1.5) {
        rows.push({ subject: name, change: 'Slower at the 95th percentile', before: ms(was.p95RttMs), after: ms(s.p95RttMs), tone: 'worse' });
      }
    }
  }
  for (const [id, s] of a) {
    if (!b.has(id)) rows.push({ subject: nameOf(id), change: 'Only in the first session', before: `${pct(up(s))} up, ${ms(s.avgRttMs)}`, after: '—', tone: 'neutral' });
  }
  return sortRows(rows);
}

const key = (s: string) => s.trim().toLowerCase();

/**
 * Which device of one run is which device of the other.
 *
 * By serial where both runs read one: that is the device, whatever it is
 * called and wherever it was reached. Otherwise by name, and where a run
 * holds several devices of one name, by name and address together. Paired by
 * name alone, each run kept the last device of a name: of two switches both
 * still called `Switch` one was compared with itself and the other never,
 * so an upgrade of it, or its loss, was not reported.
 */
function pairCrawls(before: readonly CrawledDevice[], after: readonly CrawledDevice[]): { was: CrawledDevice | null; now: CrawledDevice | null }[] {
  const serial = (d: CrawledDevice) => (d.serial ?? '').trim().toLowerCase();
  const left = new Set(before);
  const take = (d: CrawledDevice | undefined) => {
    if (d) left.delete(d);
    return d ?? null;
  };
  const pairs: { was: CrawledDevice | null; now: CrawledDevice | null }[] = [];
  const unmatched: CrawledDevice[] = [];
  for (const now of after) {
    const s = serial(now);
    const same = s ? [...left].find((d) => serial(d) === s) : undefined;
    if (same) pairs.push({ was: take(same), now });
    else unmatched.push(now);
  }
  for (const now of unmatched) {
    // Not one a serial says is another device.
    const named = [...left].filter((d) => key(d.hostname) === key(now.hostname) && !(serial(d) && serial(now)));
    const at = named.find((d) => (d.address ?? '').trim() === (now.address ?? '').trim());
    const others = unmatched.filter((d) => key(d.hostname) === key(now.hostname)).length;
    // One of a name on each side is that device; of several, the one at the same address.
    pairs.push({ was: take(at ?? (named.length === 1 && others === 1 ? named[0] : undefined)), now });
  }
  for (const was of left) pairs.push({ was, now: null });
  return pairs;
}

export function diffCrawls(before: readonly CrawledDevice[], after: readonly CrawledDevice[]): DiffRow[] {
  const rows: DiffRow[] = [];
  // A name that several devices of either run share is said with its address.
  const shared = new Set<string>();
  for (const run of [before, after]) {
    const seen = new Set<string>();
    for (const d of run) {
      if (seen.has(key(d.hostname))) shared.add(key(d.hostname));
      seen.add(key(d.hostname));
    }
  }
  const called = (d: CrawledDevice) => (shared.has(key(d.hostname)) && d.address ? `${d.hostname} (${d.address})` : d.hostname);
  for (const { was, now } of pairCrawls(before, after)) {
    if (!now) {
      rows.push({ subject: called(was!), change: 'Device gone', before: [was!.platform, was!.address].filter(Boolean).join(', '), after: '—', tone: 'worse' });
      continue;
    }
    // The rows below name the device as `d.hostname`: with its address where the name is shared.
    const d = { ...now, hostname: called(now) };
    if (!was) {
      rows.push({ subject: d.hostname, change: 'Device appeared', before: '—', after: [d.platform, d.address].filter(Boolean).join(', '), tone: 'neutral' });
      continue;
    }
    if ((was.version ?? '') !== (d.version ?? '') && was.version && d.version) {
      rows.push({ subject: d.hostname, change: 'Firmware changed', before: was.version, after: d.version, tone: 'neutral' });
    }
    const ports = new Map((was.ports ?? []).map((p) => [p.port, p.status]));
    for (const p of d.ports ?? []) {
      const old = ports.get(p.port);
      if (old && old !== p.status) {
        rows.push({ subject: `${d.hostname} ${p.port}`, change: p.status === 'connected' ? 'Port came up' : old === 'connected' ? 'Port went down' : 'Port changed', before: old, after: p.status, tone: old === 'connected' ? 'worse' : 'neutral' });
      }
    }
    // What it is cabled to. The next hop of its default route is a route,
    // compared with the routes below.
    const nb = (x: CrawledDevice) => new Map(cabledNeighbours(x).map((n) => [`${key(n.shortName || n.deviceId)}@${n.localInterface ?? ''}`, n]));
    // A reading that was cut short may only not have got to its neighbours
    // or its routes: nothing is lost that the later crawl did not read,
    // and nothing gained that the earlier one did not. The row says which
    // crawl read the device in part instead.
    const [cutBefore, cutNow] = [readInPart(was), readInPart(d)];
    if (cutBefore || cutNow) {
      rows.push({
        subject: d.hostname,
        change: t('crawl.incomplete.diff'),
        before: cutBefore ? incompleteNote(cutBefore) : '—',
        after: cutNow ? incompleteNote(cutNow) : '—',
        tone: 'neutral',
      });
    }
    const [na, nbb] = [nb(was), nb(d)];
    for (const [k2, n] of nbb) {
      if (!na.has(k2) && !cutBefore) rows.push({ subject: d.hostname, change: 'Neighbour gained', before: '—', after: `${n.shortName || n.deviceId} on ${n.localInterface ?? '?'}`, tone: 'neutral' });
    }
    for (const [k2, n] of na) {
      if (!nbb.has(k2) && !cutNow) rows.push({ subject: d.hostname, change: 'Neighbour lost', before: `${n.shortName || n.deviceId} on ${n.localInterface ?? '?'}`, after: '—', tone: 'worse' });
    }
    const route = (x: CrawledDevice) => new Map((x.routes ?? []).map((r) => [`${r.prefix} via ${r.nextHops.join(',') || r.interface || 'connected'}`, r]));
    const [ra, rb] = [route(was), route(d)];
    for (const k2 of rb.keys()) if (!ra.has(k2) && !cutBefore) rows.push({ subject: d.hostname, change: 'Route added', before: '—', after: k2, tone: 'neutral' });
    for (const k2 of ra.keys()) if (!rb.has(k2) && !cutNow) rows.push({ subject: d.hostname, change: 'Route withdrawn', before: k2, after: '—', tone: 'worse' });
  }
  return sortRows(rows);
}

/**
 * The two crawls a report compares: the newest two that ran to their end,
 * the later first.
 *
 * A crawl still running, cut off or stopped by hand holds part of the
 * network. Set against a whole one, every device it had not reached yet is
 * "gone": a crawl closed ten seconds in, with three devices read, gave
 * thirty-seven devices lost in a report made to hand over. `later` is how
 * many such crawls are newer than the later of the pair, `whole` and
 * `partial` how many of each there are in all.
 */
export function wholeCrawls<T extends { takenAt: number; status: string }>(runs: readonly T[]): { pair: [T, T] | null; whole: number; partial: number; later: number } {
  const sorted = runs.slice().sort((a, b) => b.takenAt - a.takenAt);
  const whole = sorted.filter((r) => r.status === 'complete');
  const pair: [T, T] | null = whole.length >= 2 ? [whole[0]!, whole[1]!] : null;
  return { pair, whole: whole.length, partial: sorted.length - whole.length, later: pair ? sorted.indexOf(pair[0]) : 0 };
}

/**
 * The facts in the order they are read: device, then table, then key, each
 * fact once whatever its side, numbers within them in number order. A
 * backend that sends no facts gives none.
 */
export function groupedFacts(d: Pick<CollectionDiff, 'facts'>): FactChange[] {
  const order = { changed: 0, new: 1, lost: 2 } as const;
  // Numbers in names, ports and addresses in number order: Gi1/0/2 before Gi1/0/10.
  const cmp = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true });
  return (d.facts ?? [])
    .slice()
    .sort((x, y) => cmp(x.device, y.device) || cmp(x.table, y.table) || cmp(x.key, y.key) || order[x.change] - order[y.change]);
}

/** One side of a fact as `column: value`, one column after another. */
const side = (columns: FactChange['columns'], which: 'before' | 'after') =>
  columns.filter((c) => c[which] !== '').map((c) => `${c.column}: ${c[which]}`).join('; ');

/**
 * A comparison of two collection runs as rows: the changes to devices,
 * links, neighbours, routes and overlays, then the facts by device and
 * table. A fact that went is marked worse.
 */
export function asDiffRows(d: CollectionDiff): DiffRow[] {
  const changes: DiffRow[] = d.changes.map((c) => ({
    subject: c.subject,
    change: t(`collect.diff.${c.change}`, { kind: t(`collect.diff.kind.${c.kind}`) }),
    before: c.before,
    after: c.after,
    tone: c.change === 'lost' ? 'worse' : 'neutral',
  }));
  const facts: DiffRow[] = groupedFacts(d).map((f) => ({
    subject: [f.device, f.table, f.key].filter(Boolean).join(' '),
    change: t(`collect.diff.fact.${f.change}`, { table: f.table }),
    before: side(f.columns, 'before'),
    after: side(f.columns, 'after'),
    tone: f.change === 'lost' ? 'worse' : 'neutral',
    fact: { device: f.device, table: f.table, key: f.key, columns: f.columns },
  }));
  return [...changes, ...facts];
}

function sortRows(rows: DiffRow[]): DiffRow[] {
  const rank = { worse: 0, better: 1, neutral: 2 } as const;
  return rows.sort((x, y) => rank[x.tone] - rank[y.tone] || x.subject.localeCompare(y.subject) || x.change.localeCompare(y.change));
}

/**
 * The rows as a Markdown document. Rows about facts follow the others,
 * under a heading per device, one line per column that differs.
 */
export function diffMarkdown(title: string, firstLabel: string, secondLabel: string, rows: readonly DiffRow[]): string {
  const cell = (s: string) => s.replace(/\|/g, '\\|').replace(/\r?\n/g, ' ');
  const head = `# ${title}\n\nFirst: ${firstLabel}  \nSecond: ${secondLabel}\n\n`;
  if (rows.length === 0) return `${head}No differences.\n`;
  const plain = rows.filter((r) => !r.fact);
  const facts = rows.filter((r) => r.fact);
  const parts: string[] = [];
  if (plain.length) {
    parts.push(`| What | Change | First | Second |\n| --- | --- | --- | --- |\n${plain
      .map((r) => `| ${cell(r.subject)} | ${cell(r.change)} | ${cell(r.before)} | ${cell(r.after)} |`)
      .join('\n')}\n`);
  }
  if (facts.length) {
    const devices = [...new Set(facts.map((r) => r.fact!.device))];
    parts.push(`## Facts by device and table\n\n${devices
      .map((device) => `### ${cell(device)}\n\n| Table | Key | Change | Column | First | Second |\n| --- | --- | --- | --- | --- | --- |\n${facts
        .filter((r) => r.fact!.device === device)
        .flatMap((r) => factLines(r).map((l) => `| ${cell(l.table)} | ${cell(l.key)} | ${cell(r.change)} | ${cell(l.column)} | ${cell(l.before)} | ${cell(l.after)} |`))
        .join('\n')}\n`)
      .join('\n')}`);
  }
  return `${head}${parts.join('\n')}`;
}

/** A fact row as one line per column; a fact with no column is one line. */
function factLines(r: DiffRow): { table: string; key: string; column: string; before: string; after: string }[] {
  const f = r.fact!;
  if (f.columns.length === 0) return [{ table: f.table, key: f.key, column: '', before: '', after: '' }];
  return f.columns.map((c) => ({ table: f.table, key: f.key, column: c.column, before: c.before, after: c.after }));
}

/**
 * The rows as CSV, spreadsheet-safe. Where any row is about a fact, four
 * columns more say its device, table, key and column, one line per column
 * that differs.
 */
export function diffCsv(rows: readonly DiffRow[]): string {
  const withFacts = rows.some((r) => r.fact);
  const head = withFacts ? ['What', 'Change', 'First', 'Second', 'Device', 'Table', 'Key', 'Column'] : ['What', 'Change', 'First', 'Second'];
  const lines = rows.flatMap((r) => {
    if (!r.fact) return [withFacts ? [r.subject, r.change, r.before, r.after, '', '', '', ''] : [r.subject, r.change, r.before, r.after]];
    return factLines(r).map((l) => [r.subject, r.change, l.before, l.after, r.fact!.device, l.table, l.key, l.column]);
  });
  return [head, ...lines].map((r) => r.map(csvCell).join(',')).join('\r\n');
}
