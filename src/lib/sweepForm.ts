/**
 * The ping sweep's form kept with the project, and its table sorted and
 * filtered.
 *
 * The form came back as its defaults after a look at another tab, and
 * started from a guess at a home network rather than this machine's own.
 * The subnets and the options are kept as two settings of the project;
 * nothing of a login is, because the sweep takes none.
 *
 * The table lists hosts in the order they answered, which, with dozens
 * asked at once, is no order at all. It is put in address order when the
 * sweep ends, can be sorted by any column, and filtered with the grammar
 * every other list uses.
 */
import { matchesQuery, splitQuery, type QueryTerm } from './queryGrammar';

/** The choices the form offers. */
export const SWEEP_TIMEOUTS = [500, 1000, 2000, 4000] as const;
export const SWEEP_AT_ONCE = [16, 64, 128, 256] as const;

/** How a sweep is run, as the form holds it. `ports` is the port list as
 *  typed; empty means the common ones. */
export type SweepOptions = { timeoutMs: number; concurrency: number; identify: boolean; scanPorts: boolean; ports: string };

export const SWEEP_DEFAULTS: SweepOptions = { timeoutMs: 1000, concurrency: 64, identify: true, scanPorts: true, ports: '' };

/** The longest port list kept: a list of ports, not a document. */
const PORTS_KEPT = 400;

/** The subnets as a setting: comma-separated, nothing for none. */
export function sweepSubnetsToSetting(subnets: readonly string[]): string | null {
  const kept = subnets.map((s) => s.trim()).filter(Boolean);
  return kept.length ? kept.join(',') : null;
}

/** The subnets kept, or null where none were. */
export function sweepSubnetsFromSetting(value: string | null | undefined): string[] | null {
  const kept = (value ?? '').split(',').map((s) => s.trim()).filter(Boolean);
  return kept.length ? kept : null;
}

/** The options as a setting: nothing while they are the defaults. */
export function sweepOptionsToSetting(o: SweepOptions): string | null {
  const ports = o.ports.trim().slice(0, PORTS_KEPT);
  const same = o.timeoutMs === SWEEP_DEFAULTS.timeoutMs && o.concurrency === SWEEP_DEFAULTS.concurrency
    && o.identify === SWEEP_DEFAULTS.identify && o.scanPorts === SWEEP_DEFAULTS.scanPorts && ports === '';
  if (same) return null;
  return JSON.stringify({ timeoutMs: o.timeoutMs, concurrency: o.concurrency, identify: o.identify, scanPorts: o.scanPorts, ports });
}

/** The options kept, each one the form offers or its default; the defaults
 *  where nothing readable was kept. */
export function sweepOptionsFromSetting(value: string | null | undefined): SweepOptions {
  if (!value) return { ...SWEEP_DEFAULTS };
  try {
    const k: unknown = JSON.parse(value);
    if (!k || typeof k !== 'object' || Array.isArray(k)) return { ...SWEEP_DEFAULTS };
    const o = k as Record<string, unknown>;
    const pick = (v: unknown, from: readonly number[], fallback: number) => (typeof v === 'number' && from.includes(v) ? v : fallback);
    return {
      timeoutMs: pick(o.timeoutMs, SWEEP_TIMEOUTS, SWEEP_DEFAULTS.timeoutMs),
      concurrency: pick(o.concurrency, SWEEP_AT_ONCE, SWEEP_DEFAULTS.concurrency),
      identify: typeof o.identify === 'boolean' ? o.identify : SWEEP_DEFAULTS.identify,
      scanPorts: typeof o.scanPorts === 'boolean' ? o.scanPorts : SWEEP_DEFAULTS.scanPorts,
      ports: typeof o.ports === 'string' ? o.ports.slice(0, PORTS_KEPT) : '',
    };
  } catch {
    return { ...SWEEP_DEFAULTS };
  }
}

// ------------------------------------------------------------------ order

/** An IPv4 address as a number, or null for anything else. */
function v4(ip: string): number | null {
  const m = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(ip.trim());
  if (!m) return null;
  const parts = m.slice(1).map(Number);
  if (parts.some((p) => p > 255)) return null;
  return parts.reduce((n, p) => n * 256 + p, 0);
}

/** Two addresses in address order: IPv4 by number, then anything else as text. */
export function byAddress(a: string, b: string): number {
  const x = v4(a);
  const y = v4(b);
  if (x !== null && y !== null) return x - y;
  if (x !== null) return -1;
  if (y !== null) return 1;
  return a.localeCompare(b, undefined, { numeric: true });
}

/** The rows in address order. */
export function inAddressOrder<T extends { ip: string }>(rows: readonly T[]): T[] {
  return [...rows].sort((a, b) => byAddress(a.ip, b.ip));
}

/** The columns a sweep's table sorts by. */
export type SweepColumn = 'address' | 'name' | 'mac' | 'maker' | 'model' | 'switchPort' | 'ports' | 'rtt';

export const SWEEP_COLUMNS: readonly SweepColumn[] = ['address', 'name', 'mac', 'maker', 'model', 'switchPort', 'ports', 'rtt'];

/** What one row shows, as the table and its filter read it. */
export type SweepCells = { address: string; name: string; mac: string; maker: string; model: string; switchPort: string; ports: number[]; rtt: number | null };

const byText = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });

/**
 * The rows sorted by one column, `dir` 1 ascending and -1 descending. An
 * empty cell goes last either way; ties fall back to the address.
 */
export function sortSweep<T extends { ip: string }>(rows: readonly T[], key: SweepColumn, dir: 1 | -1, cells: (row: T) => SweepCells): T[] {
  const of = new Map(rows.map((r) => [r, cells(r)]));
  const empty = (c: SweepCells) => (key === 'rtt' ? c.rtt === null : key === 'ports' ? c.ports.length === 0 : key === 'address' ? false : c[key] === '');
  const compare = (a: SweepCells, b: SweepCells): number => {
    if (key === 'address') return byAddress(a.address, b.address);
    if (key === 'rtt') return (a.rtt ?? 0) - (b.rtt ?? 0);
    if (key === 'ports') return a.ports.length - b.ports.length || (a.ports[0] ?? 0) - (b.ports[0] ?? 0);
    return byText(a[key], b[key]);
  };
  return [...rows].sort((ra, rb) => {
    const a = of.get(ra)!;
    const b = of.get(rb)!;
    const ea = empty(a);
    const eb = empty(b);
    if (ea !== eb) return ea ? 1 : -1;
    return dir * compare(a, b) || byAddress(a.address, b.address);
  });
}

// ----------------------------------------------------------------- filter

const FIELDS: Record<string, string> = {
  address: 'address', ip: 'address',
  name: 'name',
  mac: 'mac',
  maker: 'maker', vendor: 'maker', manufacturer: 'maker',
  model: 'model',
  switch: 'switchPort', port: 'port',
};

/** The typed filter, in terms. */
export function parseSweepQuery(query: string): QueryTerm[] {
  return splitQuery(query, (name) => FIELDS[name] ?? null);
}

/** Whether a row matches every term: words anywhere, `port:22` an open
 *  port exactly, the other fields by part of their text. */
export function sweepRowMatches(c: SweepCells, terms: readonly QueryTerm[]): boolean {
  return matchesQuery(terms, {
    text: [c.address, c.name, c.mac, c.maker, c.model, c.switchPort, ...c.ports.map(String)].join(' '),
    values: (field) => {
      switch (field) {
        case 'address': return [c.address];
        case 'name': return [c.name];
        case 'mac': return [c.mac];
        case 'maker': return [c.maker];
        case 'model': return [c.model];
        case 'switchPort': return [c.switchPort];
        case 'port': return c.ports.map(String);
        default: return [];
      }
    },
    exact: (field) => field === 'port',
  });
}
