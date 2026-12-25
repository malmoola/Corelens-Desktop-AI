/**
 * A ping sweep and what it found, kept outside the panel.
 *
 * The sweep goes on in the backend when its panel is off the screen. Its
 * rows were heard only by the panel: another tab for a minute, and a
 * running sweep came back with an empty table and no Stop. What it is
 * doing and what answered live here, as a Discover run's do in
 * `crawlRun`, and are let go of when the project is closed.
 */
import { ipc } from './ipc';
import type { SweepEvent, SweepHit } from './ipc';
import { kept } from './keptState';
import { onProjectLeft } from './projectLeft';
import type { SweptHost } from './sweepKnown';
import { inAddressOrder } from './sweepForm';
import { t } from '../i18n';

/** One address that answered, and whether it is ticked to be drawn.
 *  `macFromGateway`: the MAC was read from that gateway's ARP table.
 *  `snmp`: what the host said when asked over SNMP after the sweep. */
export type Hit = SweepHit & { picked: boolean; macFromGateway?: string; snmp?: SweptHost['snmp'] };

export const sweepHits = kept<Hit[]>(() => []);
export const sweepProgress = kept<{ done: number; total: number } | null>(() => null);
export const sweepRunning = kept(() => false);
export const sweepSummary = kept<string | null>(() => null);
/** Addresses already in the table, so one is listed once. */
export const sweepSeen = kept(() => new Set<string>());
/**
 * Which table the rows are. A new one with each sweep, each scan file read
 * and each project. A question asked of one table's hosts (the gateway's
 * ARP table, SNMP) can answer after the next table has replaced it, and
 * that table can list the same addresses for other hosts, in another
 * project even; the answer is written only into the table it was asked of.
 */
export const sweepTable = kept<object>(() => ({}));

/** What the last SNMP identification of these rows came to, kept with
 *  them so it is still there after another tab was shown. */
export const sweepSnmpNote = kept<string | null>(() => null);

/** The rows are a new table from here on, and what was said of the last
 *  table's rows goes with it. */
export function newSweepTable(): void {
  sweepTable.set({});
  sweepSnmpNote.set(null);
}

/** Changes the rows, only while they are still the table `table` was
 *  taken from. Says whether they were. */
export function updateSweepTable(table: object, change: (prev: Hit[]) => Hit[]): boolean {
  if (sweepTable.get() !== table) return false;
  sweepHits.set(change);
  return true;
}

let listening: Promise<void> | null = null;

/**
 * Rows heard since the table last took any. A big subnet answers in bursts,
 * and a table that copied itself and redrew for every row stuttered; rows
 * are added once a frame instead, together.
 */
let pending: Hit[] = [];
/** The frame that will add them, while one is asked for. */
let frame: object | null = null;

/** Adds the rows waiting for a frame now. */
export function flushSweepRows(): void {
  frame = null;
  if (!pending.length) return;
  const rows = pending;
  pending = [];
  sweepHits.set((prev) => [...prev, ...rows]);
}

function addOnNextFrame(row: Hit): void {
  pending.push(row);
  if (frame) return;
  const mine = {};
  frame = mine;
  const run = () => {
    // A frame asked for before the table was cleared adds nothing.
    if (frame === mine) flushSweepRows();
  };
  if (typeof requestAnimationFrame === 'function') requestAnimationFrame(run);
  else setTimeout(run, 16);
}

function dropPending(): void {
  pending = [];
  frame = null;
}
// Rows of a closed project are never added to the next one's table.
onProjectLeft(dropPending);

/**
 * Start a sweep and follow it, wherever it is started from: the listener
 * first, so no address that answers is missed; a new table; and the sweep
 * noted as under way, so its panel shows it and its Stop whenever it is on
 * the screen.
 */
export async function startSweepRun(...args: Parameters<typeof ipc.startSweep>): Promise<void> {
  // One at a time: a second would be refused, and must not clear the first one's rows here.
  if (sweepRunning.get()) throw new Error(t('sweep.alreadyRunning'));
  await watchSweepRuns();
  dropPending();
  newSweepTable();
  sweepHits.set([]);
  sweepSummary.set(null);
  sweepSeen.set(new Set());
  sweepRunning.set(true);
  try {
    await ipc.startSweep(...args);
  } catch (err) {
    sweepRunning.set(false);
    throw err;
  }
}

/** Start listening to the sweep, once. Safe to call from every mount. The
 *  promise is kept when the listener is in place: registering it is a round
 *  trip, and a sweep started before it lands is not heard. */
export function watchSweepRuns(): Promise<void> {
  if (listening) return listening;
  listening = ipc.onSweepEvent((e: SweepEvent) => {
    if (e.kind === 'started') {
      // A sweep that starts is a new table: the backend says so once, at
      // its beginning. What the one before found is not carried into it,
      // and an address that one listed is listed again by this one.
      dropPending();
      newSweepTable();
      sweepSeen.set(new Set());
      sweepHits.set([]);
      sweepProgress.set({ done: 0, total: e.total });
    } else if (e.kind === 'alive') {
      // The backend can repeat nothing, but a restarted sweep can, and a
      // duplicate row is worse than a missed one.
      const seen = sweepSeen.get();
      if (seen.has(e.ip)) return;
      seen.add(e.ip);
      addOnNextFrame({
        ip: e.ip,
        rttMs: e.rttMs,
        hostname: e.hostname ?? null,
        nameSource: e.nameSource ?? null,
        mac: e.mac ?? null,
        vendor: e.vendor ?? null,
        ports: e.ports ?? [],
        serial: e.serial ?? null,
        product: e.product ?? null,
        webServer: e.webServer ?? null,
        webTitle: e.webTitle ?? null,
        picked: true,
      });
    } else if (e.kind === 'progress') {
      sweepProgress.set({ done: e.done, total: e.total });
    } else if (e.kind === 'finished') {
      // The table is whole when the sweep says it is over, and put in
      // address order: dozens are asked at once, so the order they
      // answered in is no order at all.
      flushSweepRows();
      sweepHits.set((prev) => inAddressOrder(prev));
      sweepRunning.set(false);
      sweepSummary.set(e.cancelled ? `Stopped after ${t('plural.address', { count: e.scanned })} — ${e.alive} answered` : `${e.alive} of ${t('plural.address', { count: e.scanned })} answered`);
    }
  }).then(() => undefined, () => { listening = null; });
  return listening;
}
