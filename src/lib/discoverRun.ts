/**
 * A Discover-devices run on the collector, kept outside the panel.
 *
 * The panel unmounts when another tab is shown, and a run started from it
 * goes on in the backend. What the run is doing, which devices failed and
 * why, and its result when it ends live in the store, so the panel shows
 * them whenever it is mounted. One listener, started the first time a
 * panel or a run asks and never removed: the events must be heard with no
 * panel, and a run started from anywhere is followed.
 *
 * The same listener keeps the live list of the run's devices
 * (`discoverDevices`), for whichever collection run is under way: one
 * started by Discover, from the Collect view, or approved for an assistant.
 * A large run sends tens of events a second. They are gathered and written
 * to the store together, at most once in `FLUSH_MS`, so the window is not
 * redrawn for every command a device answers.
 */
import { rangesIn } from './collectAgain';
import { sweptLine } from './subnetScan';
import { leftOutLine } from './leftOut';
import { ipc } from './ipc';
import type { CollectionEvent, CollectionInput, CredentialInput } from './ipc';
import { STOPPED, newDiscoverDevices, nameDiscoverDevices, reduceDiscoverDevices, unreadReplies } from './discoverDevices';
import { crawlKeptLeftOut, crawlStatus, crawlSupportResult, crawlTable } from './crawlRun';
import { allNodes } from './pages';
import { onProjectLeft } from './projectLeft';
import { useStore } from '../state/store';
import { t } from '../i18n';
import { runName } from './runName';
import type { DeviceNodeData } from '../types/domain';
import { standsForDevice } from './deviceKind';

export type DiscoverRun = {
  /** `pending` until the backend names the run. */
  runId: string;
  status: string;
  failures: { address: string; reason: string }[];
  /** A preview of the plan: each seed recognised, nothing more sent, and nothing to draw. */
  planOnly?: boolean;
  /** Stop was pressed: what is said of the run is that, until it has ended. */
  stopping?: boolean;
  /** The subnets it was sent as its limit, which its result is judged by
   *  whatever the form says by then. */
  within?: string[];
};

/** The failure code of a device the collector's session engine gave out on. */
const ENGINE_FAILURE = 'engine';
/** The same failure in a run kept by an earlier version, named after the
 *  second session engine that version had. */
const EARLIER_ENGINE_FAILURE = 'sidecar';

/** A device's failure code as this version writes it: the earlier word
 *  for the session engine giving out reads as today's, every other code
 *  as it is. */
export function failureCode(code: string): string {
  return code === EARLIER_ENGINE_FAILURE ? ENGINE_FAILURE : code;
}

/** Whether a device's code says it failed. The run being stopped on it is
 *  no failure of the device: it is listed as not finished, and what it had
 *  answered is kept. */
export function failed(code: string | null | undefined): code is string {
  return !!code && code !== STOPPED;
}

/**
 * What a run that has ended came to, as its `finished` event counts it. The
 * event counts every address the run went to; the devices read are those
 * less the addresses that failed and the devices the run was stopped on.
 */
export function runTally(e: { devices: number; failed: number; stopped?: number }): { read: number; failed: number; stopped: number } {
  const stopped = e.stopped ?? 0;
  return { read: Math.max(0, e.devices - e.failed - stopped), failed: e.failed, stopped };
}

/** How many replies of a run could not be read, as its last line says it;
 *  nothing where every one was. */
export function unreadLine(count: number): string {
  return count > 0 ? t('discover.unread', { count }) : '';
}

/** A device's failure code, as the collector reports it, in words. A
 *  session that did not open is said by what stopped it: a port nobody
 *  answered on, one that refused, a login or a prompt that did not come in
 *  time. `timeout` is a command's alone. */
export function reasonFor(code: string): string {
  switch (failureCode(code)) {
    case 'auth':
      return t('discover.failure.auth');
    case 'enable_refused':
      return t('discover.failure.enable');
    case 'enable_missing':
      return t('discover.failure.enableMissing');
    case 'host_key':
      return t('discover.failure.hostKey');
    case 'timeout':
      return t('discover.failure.timeout');
    case 'no_answer':
      return t('discover.failure.noAnswer');
    case 'name_unknown':
      return t('discover.failure.nameUnknown');
    case 'connection_refused':
      return t('discover.failure.connectionRefused');
    case 'login_timeout':
      return t('discover.failure.loginTimeout');
    case 'no_prompt':
      return t('discover.failure.noPrompt');
    case 'windows_host':
      return t('discover.failure.windowsHost');
    case 'server_host':
      return t('discover.failure.serverHost');
    case 'error':
      return t('discover.failure.notOpened');
    case 'connection':
      return t('discover.failure.connection');
    case 'unrecognised':
      return t('discover.failure.unrecognised');
    case ENGINE_FAILURE:
      return t('discover.failure.engine');
    case 'store':
      return t('discover.failure.store');
    case 'budget':
      return t('discover.failure.budget');
    case 'unread':
      return t('discover.failure.unread');
    case STOPPED:
      return t('discover.failure.stopped');
    default:
      return t('discover.failure.other', { code });
  }
}

/** The failures of a device that never took a connection: whatever its log
 *  ends with, the device itself said nothing. */
const NEVER_ANSWERED = new Set(['no_answer', 'name_unknown', 'connection_refused', 'windows_host', 'server_host']);

/**
 * What a failed device's log last says, to go beside why it failed, or null
 * where there is nothing to add: a device that never answered said nothing,
 * and that the SNMP login was not tried is about the run, not the device.
 */
export function lastSaid(failure: string, log: readonly string[]): string | null {
  if (NEVER_ANSWERED.has(failure)) return null;
  return [...log].reverse().map((l) => l.trim()).find((l) => l && !l.startsWith('SNMP was not tried')) ?? null;
}

type Store = ReturnType<typeof useStore.getState>;

/** The longest a run's events wait before the store is written. */
export const FLUSH_MS = 100;

let listening: Promise<void> | null = null;
const hosts = new Map<string, string>();
/** Events heard since the store was last written. */
let pending: CollectionEvent[] = [];
let timer: ReturnType<typeof setTimeout> | null = null;

function dropPending(): void {
  pending = [];
  if (timer !== null) clearTimeout(timer);
  timer = null;
}
// A closed project's events are never written into the next one's list.
onProjectLeft(() => {
  dropPending();
  hosts.clear();
});

/** What a device at an address is called on the diagram, looked up only
 *  when a batch has a new device in it. */
function diagramNames(): (address: string) => string | undefined {
  let byAddress: Map<string, string> | null = null;
  return (address) => {
    if (!byAddress) {
      byAddress = new Map();
      for (const node of allNodes(useStore.getState().doc)) {
        if (!standsForDevice(node)) continue;
        const d = node.data as DeviceNodeData;
        const label = d.label?.trim();
        if (!label) continue;
        for (const a of d.addresses ?? []) if (a.address && !byAddress.has(a.address)) byAddress.set(a.address, label);
      }
    }
    return byAddress.get(address);
  };
}

/** Writes what has been heard since the last write: the list's rows, and
 *  the run's status line and failures, in one change to the store. */
export function flushDiscoverEvents(): void {
  if (timer !== null) clearTimeout(timer);
  timer = null;
  if (!pending.length) return;
  const events = pending;
  pending = [];
  const store = useStore.getState();
  const patch: Partial<Store> = {};
  const list = store.discoverDevices;
  if (list) {
    const next = reduceDiscoverDevices(list, events, diagramNames());
    if (next !== list) patch.discoverDevices = next;
  }
  const run = store.discoverRun;
  if (run) {
    let status = run.status;
    let failures = run.failures;
    for (const e of events) {
      if (e.runId !== run.runId) continue;
      if (run.stopping && e.kind !== 'deviceDone') continue;
      // A device whose login port did not answer is dialled again.
      if (e.kind === 'device') status = t(e.phase === 'retrying' ? 'discover.retrying' : 'discover.collecting', { host: e.host });
      // The last command a device answered, so a stall says where.
      else if (e.kind === 'step') status = t('discover.collectingStep', { host: hosts.get(e.deviceId) ?? e.deviceId, cmd: e.cmd });
      // What a ticked subnet's sweep found.
      else if (e.kind === 'scanned') status = sweptLine(e);
      // Why a device failed, kept with its address.
      else if (e.kind === 'deviceDone' && failed(e.failure)) failures = [...failures, { address: e.host, reason: reasonFor(e.failure) }];
    }
    if (status !== run.status || failures !== run.failures) patch.discoverRun = { ...run, status, failures };
  }
  if (Object.keys(patch).length) useStore.setState(patch);
}

function hear(e: CollectionEvent): void {
  const store = useStore.getState();
  if (e.kind === 'started') {
    // No project, no run of its to follow.
    if (!store.meta) return;
    // What the run before left unwritten is written before its list goes.
    flushDiscoverEvents();
    hosts.clear();
    const now = useStore.getState();
    const patch: Partial<Store> = {};
    // A run that starts is a new list, and the older engine's table is not
    // this run's. The one exception is the list the start's own answer made
    // a moment ago, where that came before this event.
    const made = now.discoverDevices;
    if (!made || made.runId !== e.runId || made.ended || made.rows.size) patch.discoverDevices = newDiscoverDevices(e.runId, e.planOnly);
    // The run is named by when it began as it is kept, which is what the
    // timeline lists it by: not by this window's clock when Discover was pressed.
    const mine = now.discoverRun && (now.discoverRun.runId === 'pending' || now.discoverRun.runId === e.runId) ? now.discoverRun : null;
    if (mine && (mine.runId !== e.runId || (e.startedMs !== undefined && mine.startedMs !== e.startedMs))) {
      patch.discoverRun = { ...mine, runId: e.runId, ...(e.startedMs !== undefined ? { startedMs: e.startedMs } : {}) };
    }
    if (Object.keys(patch).length) useStore.setState(patch);
    crawlTable.set((table) => (table.size ? new Map() : table));
    // Stop was pressed before there was a run to stop: this is it.
    if (mine?.stopping) void ipc.cancelCollection().catch(() => {});
    return;
  }
  const mine = store.discoverRun?.runId === e.runId;
  if (!mine && store.discoverDevices?.runId !== e.runId) return;
  if (e.kind === 'device') hosts.set(e.deviceId, e.host);
  pending.push(e);
  if (e.kind !== 'finished' && e.kind !== 'failed') {
    if (timer === null) timer = setTimeout(flushDiscoverEvents, FLUSH_MS);
    return;
  }
  // The end is written at once, with everything heard before it.
  flushDiscoverEvents();
  if (!mine) return;
  const run = useStore.getState().discoverRun;
  if (!run) return;
  if (run.keepDiagnostic && e.kind === 'finished') nameKeptReplies(e.runId);
  // An address that did not answer and is another address of a device the
  // run read was told as failed while that was not known, and is not one.
  const others = new Set((e.kind === 'finished' && e.others ? e.others : []).map((o) => o.host));
  const failures = others.size ? run.failures.filter((f) => !others.has(f.address)) : run.failures;
  if (e.kind === 'failed') {
    useStore.setState({ discoverRun: null, pendingCrawlResult: { devices: [], notVisited: [], label: e.error, failures } });
    return;
  }
  const tally = runTally(e);
  const read = t('plural.device', { count: tally.read });
  // A preview has no tables to build a topology from: it says where its plan is.
  if (run.planOnly) {
    useStore.setState({
      discoverRun: null,
      pendingCrawlResult: {
        devices: [],
        notVisited: [],
        label: t('discover.planPreviewed', { devices: read, failed: tally.failed, run: runName(run.startedMs ?? Date.now()) }),
        failures,
        planOnly: true,
        cancelled: e.cancelled,
      },
    });
    return;
  }
  // The last device has ended and the run is not over for the page: the
  // result is still to be built, and no device is being collected.
  useStore.setState({ discoverRun: { ...run, status: t('discover.building') } });
  // The topology takes a while to build for a large run. Its answer is this
  // run's and this project's only: by the time it comes the project may have
  // been left, or another run begun, and neither is handed it or ended by it.
  const still = () => useStore.getState().discoverRun?.runId === e.runId;
  void ipc
    .collectionTopology(e.runId, { collapseBundles: true, collapseStacks: true, placeholders: true, minConfidence: 0 })
    .then((topo) => {
      if (!still()) return;
      // A run the device limit cut short says so before anything else.
      const cut = leftOutLine(topo.leftOut);
      // A run that was stopped says so, and what it kept of the devices it was stopped on.
      const collected = e.cancelled
        ? t('discover.stopped', { devices: read, partial: tally.stopped, failed: tally.failed, run: runName(run.startedMs ?? Date.now()) })
        : t('discover.collected', { devices: read, failed: tally.failed, run: runName(run.startedMs ?? Date.now()) });
      // Replies a device gave and nothing was read from: what the run
      // concludes is missing them, and each device's row names its own.
      const kept = useStore.getState().discoverDevices;
      const notRead = kept?.runId === e.runId ? unreadLine(unreadReplies(kept.rows.values())) : '';
      const patch: Partial<Store> = {
        pendingCrawlResult: {
          devices: topo.devices,
          notVisited: topo.notVisited,
          label: [cut, collected, notRead].filter(Boolean).join(' '),
          failures,
          leftOut: topo.leftOut,
          cancelled: e.cancelled,
          within: run.within,
          // Its tables are as old as the run's end, as the run is kept:
          // the same time the kept run's result carries when it is opened
          // again, so one reading is one reading however it is opened.
          ...(e.finishedMs !== undefined ? { readAt: e.finishedMs } : {}),
        },
        discoverRun: null,
      };
      // What each device turned out to be called, on its row of the list.
      const list = useStore.getState().discoverDevices;
      if (list?.runId === e.runId) {
        const names = new Map<string, string>();
        for (const d of topo.devices) if (d.address && d.hostname) names.set(d.address, d.hostname);
        const named = nameDiscoverDevices(list, names);
        if (named !== list) patch.discoverDevices = named;
      }
      useStore.setState(patch);
    })
    .catch((err: unknown) => {
      if (!still()) return;
      useStore.setState({
        discoverRun: null,
        pendingCrawlResult: { devices: [], notVisited: [], label: err instanceof Error ? err.message : String(err), failures, cancelled: e.cancelled },
      });
    });
}

/**
 * Start listening, once. Safe to call from every mount. The promise is
 * kept when the listener is in place: registering it is a round trip to
 * the backend, and a run started before it lands would not be heard.
 */
export function watchDiscoverRuns(): Promise<void> {
  listening ??= ipc.onCollectionEvent(hear).then(
    () => undefined,
    () => {
      // Not registered: the next caller tries again.
      listening = null;
    },
  );
  return listening;
}

/**
 * Stops the run, and says at once that it was asked to: the button and the
 * status line show it from the press, while the devices being read end. A
 * press before the backend has the run finds nothing there to stop, so the
 * run that comes of that start is stopped as it begins.
 */
export function stopDiscoverRun(): void {
  const run = useStore.getState().discoverRun;
  if (run && !run.stopping) useStore.setState({ discoverRun: { ...run, stopping: true, status: t('discover.stopping') } });
  void ipc.cancelCollection().catch(() => {
    // Not asked after all: Stop can be pressed again.
    const now = useStore.getState().discoverRun;
    if (now?.stopping) useStore.setState({ discoverRun: { ...now, stopping: undefined } });
  });
}

/**
 * Start a run and note it in the store; the listener does the rest. The
 * listener is started here too, so a run is followed whatever started it,
 * with no panel on the screen.
 */
/** Where a run that kept every reply put them, under the diagnostic tick:
 *  the run's folder and how many replies its log points into it. */
function nameKeptReplies(runId: string): void {
  void ipc
    .collectionRun(runId)
    .then((d) => {
      const folder = d?.run?.diagnosticDir;
      if (!folder) return;
      crawlSupportResult.set({ folder, files: (d.log ?? []).filter((l) => l.rawRef).length, repliesOnly: true });
    })
    .catch(() => {});
}

export async function startDiscoverRun(input: CollectionInput, credentials: CredentialInput | undefined, backup?: CredentialInput, keptLeftOut = 0): Promise<void> {
  // One collection runs at a time. A second is refused, and must not take
  // the place of the first here: its end would then be heard by nobody.
  if (useStore.getState().discoverRun) throw new Error(t('discover.alreadyRunning'));
  await watchDiscoverRuns();
  if (useStore.getState().discoverRun) throw new Error(t('discover.alreadyRunning'));
  const mine = { runId: 'pending', status: t('discover.starting'), failures: [], planOnly: input.planOnly || undefined, keepDiagnostic: input.keepDiagnostic || undefined, startedMs: Date.now(), within: rangesIn(input.follow?.subnetLimit) };
  // A folder named for an earlier run is not this one's.
  if (input.keepDiagnostic) crawlSupportResult.set(null);
  crawlKeptLeftOut.set(keptLeftOut);
  // Nor are the devices listed of one: until this run has a list of its
  // own there is none, and a start that is stopped leaves none behind.
  if (useStore.getState().discoverDevices) useStore.setState({ discoverDevices: null });
  useStore.getState().setDiscoverRun(mine);
  try {
    const runId = await ipc.startCollection(input, credentials, backup);
    const now = useStore.getState();
    // The project was left while the run was starting: nothing of it is noted.
    if (!now.discoverRun) return;
    const patch: Partial<Store> = {};
    if (now.discoverRun.runId === 'pending') patch.discoverRun = { ...now.discoverRun, runId };
    // The answer can come before the run's first event does.
    if (now.discoverDevices?.runId !== runId) patch.discoverDevices = newDiscoverDevices(runId, input.planOnly);
    if (Object.keys(patch).length) useStore.setState(patch);
    if (now.discoverRun.stopping) void ipc.cancelCollection().catch(() => {});
  } catch (err) {
    // Still this start: stopped or not, no run came of it.
    if (useStore.getState().discoverRun?.startedMs === mine.startedMs) {
      useStore.getState().setDiscoverRun(null);
      // Nor is the form's line left saying that it is starting or stopping.
      crawlStatus.set(null);
    }
    throw err;
  }
}
