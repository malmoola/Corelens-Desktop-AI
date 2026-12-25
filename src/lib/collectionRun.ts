/**
 * A collection run on the Collect tab, kept outside the panel.
 *
 * The panel unmounts when another tab is shown, and a run started from it
 * goes on in the backend. Whether one is running, the last two hundred lines
 * of what the collector said, and which run just finished live in the
 * store, so the panel shows them whenever it is mounted. One listener,
 * started the first time the panel asks and never removed: the events must
 * be heard with no panel. The same move as the Discover run, and like it
 * the lines are written to the store together, a batch at a time.
 */
import { sweptLine } from './subnetScan';
import { ipc, type CollectionEvent } from './ipc';
import { onProjectLeft } from './projectLeft';
import { useStore } from '../state/store';
import { t } from '../i18n';
import { capabilityName, commandStatus, platformName } from './discoveryNames';
import { reasonFor } from './discoverRun';

const hosts = new Map<string, string>();

/** One line of the live log for an event, or nothing for the quiet ones. */
export function describeCollectionEvent(e: CollectionEvent): string | null {
  const host = 'deviceId' in e ? (hosts.get(e.deviceId) ?? e.deviceId) : '';
  switch (e.kind) {
    case 'identified':
      return t('collect.identified', { host, os: platformName(e.os), probe: e.probe });
    case 'probe':
      return e.flags.length ? t('collect.probed', { host, cmd: e.cmd, flags: e.flags.map(capabilityName).join(', ') }) : t('collect.probedNothing', { host, cmd: e.cmd });
    case 'planned':
      return t('collect.planned', { host, steps: t('plural.command', { count: e.steps }), skipped: e.skipped });
    case 'step':
      return t('collect.stepDone', { host, cmd: e.context ? `${e.cmd} [${e.context}]` : e.cmd, status: commandStatus(e.status), rows: t('plural.row', { count: e.rows }), ms: e.durationMs });
    case 'deviceDone':
      return e.failure ? t('collect.deviceFailed', { host: e.host, failure: reasonFor(e.failure) }) : t('collect.deviceDone', { host: e.host, commands: t('plural.command', { count: e.commands }) });
    case 'finished':
      return e.cancelled ? t('collect.cancelled', { devices: t('plural.device', { count: e.devices }) }) : t('collect.finished', { devices: t('plural.device', { count: e.devices }), failed: e.failed });
    case 'failed':
      return t('collect.failed', { error: e.error });
    case 'scanned':
      return sweptLine(e);
    default:
      return null;
  }
}

let watching = false;

/** The longest a run's lines wait before the store is written. A large run
 *  says tens of things a second, and a write for each redrew the window. */
export const LOG_FLUSH_MS = 100;
/** How many lines of the log are kept. */
const KEPT_LINES = 200;
/** Lines heard since the store was last written. */
let waiting: string[] = [];
let timer: ReturnType<typeof setTimeout> | null = null;

/** The log with the lines that were waiting, and none waiting any more. */
function takeWaiting(live: string[]): string[] {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  if (!waiting.length) return live;
  const lines = waiting;
  waiting = [];
  return [...live, ...lines].slice(-KEPT_LINES);
}

/** Writes the lines heard since the last write, together. */
export function flushCollectionLog(): void {
  const store = useStore.getState();
  const live = takeWaiting(store.collectionRun.live);
  if (live !== store.collectionRun.live) store.setCollectionRun({ live });
}

// A closed project's lines are never written into the next one's log.
onProjectLeft(() => {
  waiting = [];
  if (timer !== null) clearTimeout(timer);
  timer = null;
});

/** Start listening, once. Safe to call from every mount. */
export function watchCollectionRuns(): void {
  if (watching) return;
  watching = true;
  void ipc.onCollectionEvent((e: CollectionEvent) => {
    if (e.kind === 'device') hosts.set(e.deviceId, e.host);
    const line = describeCollectionEvent(e);
    if (line) waiting.push(line);
    if (e.kind === 'failed' || e.kind === 'finished') {
      // The end is written at once, with every line heard before it.
      const store = useStore.getState();
      const run = store.collectionRun;
      const live = takeWaiting(run.live);
      // A run collected again that failed has nothing to compare.
      if (e.kind === 'failed') store.setCollectionRun({ live, busy: false, finished: run.finished, again: null });
      else store.setCollectionRun({ live, busy: false, finished: e.runId });
    } else if (line && timer === null) {
      timer = setTimeout(flushCollectionLog, LOG_FLUSH_MS);
    }
  });
}
