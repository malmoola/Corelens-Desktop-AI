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

let watching = false;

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

/** Start listening to the sweep, once. Safe to call from every mount. */
export function watchSweepRuns(): void {
  if (watching) return;
  watching = true;
  void ipc.onSweepEvent((e: SweepEvent) => {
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
      // The table is whole when the sweep says it is over.
      flushSweepRows();
      sweepRunning.set(false);
      sweepSummary.set(e.cancelled ? `Stopped after ${e.scanned} addresses — ${e.alive} answered` : `${e.alive} of ${e.scanned} addresses answered`);
    }
  });
}
