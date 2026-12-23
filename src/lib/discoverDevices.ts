/**
 * The live list of a collection run: one row per device, from the run's own
 * events, saying where each device is, how many of its planned commands it
 * has answered, and why it failed if it did.
 *
 * A pure reducer over a batch of events. A run of several hundred devices
 * sends tens of events a second, so the caller gathers them and reduces a
 * batch at a time: one copy of the map per batch, and a row that did not
 * change keeps its identity, so only the rows that moved are drawn again.
 *
 * Rows hold what the collector said, not sentences: the words are chosen
 * where the row is shown.
 */
import type { CollectionEvent } from './ipc';
import type { CrawlRowState } from './crawlTable';

export interface DiscoverDeviceRow {
  /** The collector's own id for the device, one per address. */
  id: string;
  address: string;
  /** What the device is called, once anything says. */
  name?: string;
  /** The system it runs, as the collector recognised it. */
  system?: string;
  state: CrawlRowState;
  /** The phase the collector named, where it is not plain collecting. */
  phase?: string;
  /** The command it answered last. */
  cmd?: string;
  /** Why it failed, as the collector's code. */
  failure?: string;
  /** Commands its plan holds, once it has one. */
  planned: number | null;
  /** Commands answered, and commands that timed out or failed. */
  done: number;
  failed: number;
  /** Order first seen, so rows do not jump about within their group. */
  order: number;
}

export interface DiscoverDevices {
  runId: string;
  rows: ReadonlyMap<string, DiscoverDeviceRow>;
  /** What each swept subnet came to, in the order they were swept. */
  sweeps: readonly { subnet: string; tried: number; answered: number }[];
  /** The run is over: no row is still at work. */
  ended: boolean;
  /** It was stopped before it finished. */
  cancelled?: boolean;
}

const FINISHED: ReadonlySet<CrawlRowState> = new Set(['collected', 'failed', 'skipped']);

/** A device no longer being worked on. */
export function rowFinished(row: Pick<DiscoverDeviceRow, 'state'>): boolean {
  return FINISHED.has(row.state);
}

/** A new, empty list for a run that has just started. */
export function newDiscoverDevices(runId: string): DiscoverDevices {
  return { runId, rows: new Map(), sweeps: [], ended: false };
}

/** A command the device answered, or one that was deliberately not asked:
 *  either way it is not waited for any more. Anything else did not come. */
function answered(status: string): boolean {
  return status === 'ok' || status === 'unsupported' || status === 'skipped';
}

/**
 * The list after a batch of events. Events of another run are ignored, and
 * so is anything said of a device before the run named its address.
 * `nameOf` gives a name already known for an address (the diagram's).
 */
export function reduceDiscoverDevices(
  list: DiscoverDevices,
  events: readonly CollectionEvent[],
  nameOf?: (address: string) => string | undefined,
): DiscoverDevices {
  let rows: Map<string, DiscoverDeviceRow> | null = null;
  let sweeps: DiscoverDevices['sweeps'] | null = null;
  let ended = list.ended;
  let cancelled = list.cancelled;
  const get = (id: string) => (rows ?? list.rows).get(id);
  const put = (row: DiscoverDeviceRow) => {
    rows ??= new Map(list.rows);
    rows.set(row.id, row);
  };
  for (const e of events) {
    if (e.runId !== list.runId) continue;
    switch (e.kind) {
      case 'device': {
        const was = get(e.deviceId);
        const said = e.name?.trim() || undefined;
        // The run always names a phase; an event without one is a dial.
        const phase = e.phase ?? 'connecting';
        // A visit begins, or begins again: what an earlier one counted is
        // not this one's. Any other phase of a finished device is a late
        // line, and a device that has finished stays finished.
        const fresh = !was || phase === 'connecting';
        if (was && !fresh && rowFinished(was)) break;
        const base: DiscoverDeviceRow = fresh
          ? {
              id: e.deviceId,
              address: e.host,
              name: said ?? was?.name ?? nameOf?.(e.host),
              system: was?.system,
              state: 'dialling',
              planned: null,
              done: 0,
              failed: 0,
              order: was?.order ?? (rows ?? list.rows).size,
            }
          : { ...was, name: said ?? was.name };
        if (phase === 'connecting') put(base);
        else if (phase === 'retrying') put({ ...base, state: 'retrying', phase: undefined, cmd: undefined });
        // Another login is a new session, with its own plan.
        else if (phase.includes('login')) put({ ...base, state: 'authenticating', phase, cmd: undefined, planned: null, done: 0, failed: 0 });
        else put({ ...base, state: 'collecting', phase, cmd: undefined });
        break;
      }
      case 'identified': {
        const was = get(e.deviceId);
        if (!was || rowFinished(was)) break;
        put({ ...was, state: 'collecting', system: e.os, phase: undefined });
        break;
      }
      case 'probe': {
        const was = get(e.deviceId);
        if (!was || rowFinished(was)) break;
        put({ ...was, state: 'collecting', cmd: e.cmd, phase: undefined });
        break;
      }
      case 'planned': {
        const was = get(e.deviceId);
        if (!was || rowFinished(was)) break;
        put({ ...was, state: 'collecting', planned: e.steps, phase: undefined });
        break;
      }
      case 'step': {
        const was = get(e.deviceId);
        if (!was || rowFinished(was)) break;
        const ok = answered(e.status);
        put({
          ...was,
          state: 'collecting',
          phase: undefined,
          cmd: e.context ? `${e.cmd} [${e.context}]` : e.cmd,
          done: was.done + (ok ? 1 : 0),
          failed: was.failed + (ok ? 0 : 1),
        });
        break;
      }
      case 'deviceDone': {
        const was = get(e.deviceId);
        put({
          ...(was ?? { id: e.deviceId, address: e.host, name: nameOf?.(e.host), planned: null, done: 0, failed: 0, order: (rows ?? list.rows).size }),
          name: e.name?.trim() || was?.name || nameOf?.(e.host),
          system: e.os ?? was?.system,
          state: e.failure ? 'failed' : 'collected',
          failure: e.failure ?? undefined,
          phase: undefined,
        });
        break;
      }
      case 'scanned':
        sweeps = [...(sweeps ?? list.sweeps), { subnet: e.subnet, tried: e.tried, answered: e.answered }];
        break;
      case 'finished':
      case 'failed': {
        // Nothing is at work once the run is over: a device it left
        // part-way is said to be unfinished, not shown busy for good.
        for (const row of (rows ?? list.rows).values()) {
          if (!rowFinished(row)) put({ ...row, state: 'skipped', phase: undefined });
        }
        ended = true;
        cancelled = e.kind === 'finished' ? e.cancelled : cancelled;
        break;
      }
      default:
        break;
    }
  }
  if (!rows && !sweeps && ended === list.ended && cancelled === list.cancelled) return list;
  return { runId: list.runId, rows: rows ?? list.rows, sweeps: sweeps ?? list.sweeps, ended, cancelled };
}

/** Names for the rows that have none yet, by address: what the finished
 *  run's own reading of each device says it is called. */
export function nameDiscoverDevices(list: DiscoverDevices, names: ReadonlyMap<string, string>): DiscoverDevices {
  let rows: Map<string, DiscoverDeviceRow> | null = null;
  for (const row of list.rows.values()) {
    const name = names.get(row.address);
    if (!name || row.name === name) continue;
    rows ??= new Map(list.rows);
    rows.set(row.id, { ...row, name });
  }
  return rows ? { ...list, rows } : list;
}

/** The rows as they are listed: devices being worked on first, then the
 *  rest, each group in the order its devices were first seen. */
export function discoverDeviceRows(list: DiscoverDevices): DiscoverDeviceRow[] {
  return [...list.rows.values()].sort((a, b) => Number(rowFinished(a)) - Number(rowFinished(b)) || a.order - b.order);
}

/** How many rows are in each state. */
export function discoverDeviceCounts(list: DiscoverDevices): Partial<Record<CrawlRowState, number>> {
  const out: Partial<Record<CrawlRowState, number>> = {};
  for (const r of list.rows.values()) out[r.state] = (out[r.state] ?? 0) + 1;
  return out;
}

/** A row's bar: what share of its commands were answered, failed, and are
 *  still to come. A device that answered more than its first plan held (a
 *  command asked again, or added once more was known) is measured against
 *  what it was asked. Nothing to show before it has a plan or an answer. */
export function rowProgress(row: Pick<DiscoverDeviceRow, 'planned' | 'done' | 'failed'>): { total: number; done: number; failed: number; remaining: number } | null {
  const asked = row.done + row.failed;
  const total = Math.max(row.planned ?? 0, asked);
  if (total === 0) return null;
  return { total, done: row.done, failed: row.failed, remaining: total - asked };
}
