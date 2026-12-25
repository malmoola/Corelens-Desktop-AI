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

/** The states of the list: the crawl table's, `planned` for a device of a
 *  run that only plans, which is recognised and asked nothing more, and
 *  `another` for an address of a device that was read on another one. */
export type DiscoverRowState = CrawlRowState | 'planned' | 'another';

/** The collector's word for a device the run was stopped on: not a failure
 *  of the device, and what it had answered by then is kept. */
export const STOPPED = 'stopped';

export interface DiscoverDeviceRow {
  /** The collector's own id for the device, one per address. */
  id: string;
  address: string;
  /** What the device is called, once anything says. */
  name?: string;
  /** The system it runs, as the collector recognised it. */
  system?: string;
  state: DiscoverRowState;
  /** The phase the collector named, where it is not plain collecting. */
  phase?: string;
  /** The command it answered last. */
  cmd?: string;
  /** Why it failed, as the collector's code; `stopped` where the run was
   *  stopped on it, which is no failure. */
  failure?: string;
  /** The device this address turned out to be another address of: nothing
   *  answered on it, and the device was read on the one it is named by. */
  anotherOf?: string;
  /** Whether it answered anything, once the run is done with it. Absent
   *  where nothing said. */
  answered?: boolean;
  /** Commands its plan holds, once it has one. */
  planned: number | null;
  /** The commands it answered and nothing was read from, once it is done. */
  unread?: readonly string[];
  /** What nothing was read of because the device refused every command for
   *  it, in words, once it is done. */
  missing?: readonly string[];
  /** Commands answered, those it refused among them, and commands that
   *  timed out or failed. */
  done: number;
  refused?: number;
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
  /** The run only plans: a device it is done with was planned, not read. */
  planOnly?: boolean;
}

const FINISHED: ReadonlySet<DiscoverRowState> = new Set(['planned', 'collected', 'failed', 'skipped', 'another']);

/** A device no longer being worked on. */
export function rowFinished(row: Pick<DiscoverDeviceRow, 'state'>): boolean {
  return FINISHED.has(row.state);
}

/** A new, empty list for a run that has just started. `planOnly`: the run
 *  only plans. */
export function newDiscoverDevices(runId: string, planOnly = false): DiscoverDevices {
  return { runId, rows: new Map(), sweeps: [], ended: false, ...(planOnly ? { planOnly } : {}) };
}

/** How a device the run is done with ended: stopped on is not finished,
 *  and is no failure; one of a run that only plans was planned. */
function endedAs(failure: string | null, planOnly: boolean | undefined): DiscoverRowState {
  if (failure === STOPPED) return 'skipped';
  if (failure) return 'failed';
  return planOnly ? 'planned' : 'collected';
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
        else if (phase.includes('login')) put({ ...base, state: 'authenticating', phase, cmd: undefined, planned: null, done: 0, refused: 0, failed: 0 });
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
          ...(e.status === 'unsupported' ? { refused: (was.refused ?? 0) + 1 } : {}),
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
          state: endedAs(e.failure, list.planOnly),
          failure: e.failure ?? undefined,
          answered: e.answered,
          ...(e.unread?.length ? { unread: e.unread } : {}),
          ...(e.refused?.length ? { missing: e.refused } : {}),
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
        // An address that did not answer and is a read device's is no
        // device that failed, as the run now knows.
        for (const o of (e.kind === 'finished' && e.others) || []) {
          const was = get(o.deviceId);
          if (was) put({ ...was, state: 'another', failure: undefined, anotherOf: o.of });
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
  return { ...list, rows: rows ?? list.rows, sweeps: sweeps ?? list.sweeps, ended, cancelled };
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

/** Where a row is listed: a device being worked on, one that failed, any other. */
function listedIn(row: Pick<DiscoverDeviceRow, 'state'>): number {
  if (!rowFinished(row)) return 0;
  return row.state === 'failed' ? 1 : 2;
}

/** The rows as they are listed: devices being worked on first, then the
 *  ones that failed, then the rest, each group in the order its devices
 *  were first seen. The list shows a few rows of a long run at a time, and
 *  a device that failed is the one to look at: it is never below every
 *  device that was read. */
export function discoverDeviceRows(list: DiscoverDevices): DiscoverDeviceRow[] {
  return [...list.rows.values()].sort((a, b) => listedIn(a) - listedIn(b) || a.order - b.order);
}

/** How many rows are in each state. */
export function discoverDeviceCounts(list: DiscoverDevices): Partial<Record<DiscoverRowState, number>> {
  const out: Partial<Record<DiscoverRowState, number>> = {};
  for (const r of list.rows.values()) out[r.state] = (out[r.state] ?? 0) + 1;
  return out;
}

/** How many replies of a run were answered and not read. */
export function unreadReplies(devices: Iterable<{ unread?: readonly string[] }>): number {
  let n = 0;
  for (const d of devices) n += d.unread?.length ?? 0;
  return n;
}

/** The states a collection run puts a device in, in the order they are counted. */
export const DISCOVER_STATES: readonly DiscoverRowState[] = ['dialling', 'authenticating', 'retrying', 'collecting', 'planned', 'collected', 'failed', 'skipped', 'another'];

/**
 * The counts of the list's heading, as the chips that filter by state: one
 * for each state a device is in, in the order they are counted. A state
 * chosen as a filter keeps its chip when the last device has left it (a run
 * that ended has none collecting), so that the filter can always be taken
 * off where it was put on.
 */
export function discoverStateChips(
  counts: Partial<Record<DiscoverRowState, number>>,
  chosen: ReadonlySet<DiscoverRowState>,
): { state: DiscoverRowState; count: number; on: boolean }[] {
  return DISCOVER_STATES
    .filter((state) => (counts[state] ?? 0) > 0 || chosen.has(state))
    .map((state) => ({ state, count: counts[state] ?? 0, on: chosen.has(state) }));
}

/** The rows in the states chosen: all of them where none is. */
export function rowsInStates<R extends { state: DiscoverRowState }>(rows: readonly R[], chosen: ReadonlySet<DiscoverRowState>): readonly R[] {
  return chosen.size === 0 ? rows : rows.filter((r) => chosen.has(r.state));
}

/** A row's bar: what share of its commands were answered, refused by the
 *  device, failed, and are still to come. A device that answered more than its first plan held (a
 *  command asked again, or added once more was known) is measured against
 *  what it was asked. Nothing to show before it has a plan or an answer. */
export function rowProgress(row: Pick<DiscoverDeviceRow, 'planned' | 'done' | 'refused' | 'failed'>): { total: number; done: number; refused: number; failed: number; remaining: number } | null {
  const asked = row.done + row.failed;
  const total = Math.max(row.planned ?? 0, asked);
  if (total === 0) return null;
  const refused = row.refused ?? 0;
  return { total, done: row.done - refused, refused, failed: row.failed, remaining: total - asked };
}
