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

/** One address that answered, and whether it is ticked to be drawn. */
export type Hit = SweepHit & { picked: boolean; macFromGateway?: string };

export const sweepHits = kept<Hit[]>(() => []);
export const sweepProgress = kept<{ done: number; total: number } | null>(() => null);
export const sweepRunning = kept(() => false);
export const sweepSummary = kept<string | null>(() => null);
/** Addresses already in the table, so one is listed once. */
export const sweepSeen = kept(() => new Set<string>());

let watching = false;

/** Start listening to the sweep, once. Safe to call from every mount. */
export function watchSweepRuns(): void {
  if (watching) return;
  watching = true;
  void ipc.onSweepEvent((e: SweepEvent) => {
    if (e.kind === 'started') {
      // A sweep that starts is a new table: the backend says so once, at
      // its beginning. What the one before found is not carried into it,
      // and an address that one listed is listed again by this one.
      sweepSeen.set(new Set());
      sweepHits.set([]);
      sweepProgress.set({ done: 0, total: e.total });
    } else if (e.kind === 'alive') {
      // The backend can repeat nothing, but a restarted sweep can, and a
      // duplicate row is worse than a missed one.
      const seen = sweepSeen.get();
      if (seen.has(e.ip)) return;
      seen.add(e.ip);
      sweepHits.set((prev) => [
        ...prev,
        {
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
        },
      ]);
    } else if (e.kind === 'progress') {
      sweepProgress.set({ done: e.done, total: e.total });
    } else if (e.kind === 'finished') {
      sweepRunning.set(false);
      sweepSummary.set(e.cancelled ? `Stopped after ${e.scanned} addresses — ${e.alive} answered` : `${e.alive} of ${e.scanned} addresses answered`);
    }
  });
}
