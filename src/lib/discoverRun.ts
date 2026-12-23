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
import { sweptLine } from './subnetScan';
import { leftOutLine } from './leftOut';
import { ipc } from './ipc';
import type { CollectionEvent, CollectionInput, CredentialInput } from './ipc';
import { newDiscoverDevices, nameDiscoverDevices, reduceDiscoverDevices } from './discoverDevices';
import { crawlTable } from './crawlRun';
import { allNodes } from './pages';
import { onProjectLeft } from './projectLeft';
import { useStore } from '../state/store';
import { t } from '../i18n';
import type { DeviceNodeData } from '../types/domain';

export type DiscoverRun = {
  /** `pending` until the backend names the run. */
  runId: string;
  status: string;
  failures: { address: string; reason: string }[];
  /** A preview of the plan: each seed recognised, nothing more sent, and nothing to draw. */
  planOnly?: boolean;
};

/** A device's failure code, as the collector reports it, in words. */
export function reasonFor(code: string): string {
  switch (code) {
    case 'auth':
      return t('discover.failure.auth');
    case 'host_key':
      return t('discover.failure.hostKey');
    case 'timeout':
      return t('discover.failure.timeout');
    case 'connection':
      return t('discover.failure.connection');
    case 'unrecognised':
      return t('discover.failure.unrecognised');
    case 'sidecar':
      return t('discover.failure.sidecar');
    case 'store':
      return t('discover.failure.store');
    case 'budget':
      return t('discover.failure.budget');
    case 'unread':
      return t('discover.failure.unread');
    default:
      return t('discover.failure.other', { code });
  }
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
        if (node.type !== 'device') continue;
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
      // A device whose login port did not answer is dialled again.
      if (e.kind === 'device') status = t(e.phase === 'retrying' ? 'discover.retrying' : 'discover.collecting', { host: e.host });
      // The last command a device answered, so a stall says where.
      else if (e.kind === 'step') status = t('discover.collectingStep', { host: hosts.get(e.deviceId) ?? e.deviceId, cmd: e.cmd });
      // What a ticked subnet's sweep found.
      else if (e.kind === 'scanned') status = sweptLine(e);
      // Why a device failed, kept with its address.
      else if (e.kind === 'deviceDone' && e.failure) failures = [...failures, { address: e.host, reason: reasonFor(e.failure) }];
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
    if (!made || made.runId !== e.runId || made.ended || made.rows.size) patch.discoverDevices = newDiscoverDevices(e.runId);
    if (now.discoverRun?.runId === 'pending') patch.discoverRun = { ...now.discoverRun, runId: e.runId };
    if (Object.keys(patch).length) useStore.setState(patch);
    crawlTable.set((table) => (table.size ? new Map() : table));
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
  const failures = run.failures;
  if (e.kind === 'failed') {
    useStore.setState({ discoverRun: null, pendingCrawlResult: { devices: [], notVisited: [], label: e.error, failures } });
    return;
  }
  // A preview has no tables to build a topology from: it says where its plan is.
  if (run.planOnly) {
    useStore.setState({
      discoverRun: null,
      pendingCrawlResult: {
        devices: [],
        notVisited: [],
        label: t('discover.planPreviewed', { devices: t('plural.device', { count: e.devices }), failed: e.failed, run: e.runId }),
        failures,
      },
    });
    return;
  }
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
      const collected = t('discover.collected', { devices: t('plural.device', { count: e.devices }), failed: e.failed, run: e.runId });
      const patch: Partial<Store> = {
        pendingCrawlResult: {
          devices: topo.devices,
          notVisited: topo.notVisited,
          label: cut ? `${cut} ${collected}` : collected,
          failures,
          leftOut: topo.leftOut,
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
        pendingCrawlResult: { devices: [], notVisited: [], label: err instanceof Error ? err.message : String(err), failures },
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
 * Start a run and note it in the store; the listener does the rest. The
 * listener is started here too, so a run is followed whatever started it,
 * with no panel on the screen.
 */
export async function startDiscoverRun(input: CollectionInput, credentials: CredentialInput | undefined, backup?: CredentialInput): Promise<void> {
  // One collection runs at a time. A second is refused, and must not take
  // the place of the first here: its end would then be heard by nobody.
  if (useStore.getState().discoverRun) throw new Error(t('discover.alreadyRunning'));
  await watchDiscoverRuns();
  if (useStore.getState().discoverRun) throw new Error(t('discover.alreadyRunning'));
  const mine = { runId: 'pending', status: t('discover.starting'), failures: [], planOnly: input.planOnly || undefined };
  useStore.getState().setDiscoverRun(mine);
  try {
    const runId = await ipc.startCollection(input, credentials, backup);
    const now = useStore.getState();
    // The project was left while the run was starting: nothing of it is noted.
    if (!now.discoverRun) return;
    const patch: Partial<Store> = {};
    if (now.discoverRun.runId === 'pending') patch.discoverRun = { ...now.discoverRun, runId };
    // The answer can come before the run's first event does.
    if (now.discoverDevices?.runId !== runId) patch.discoverDevices = newDiscoverDevices(runId);
    if (Object.keys(patch).length) useStore.setState(patch);
  } catch (err) {
    if (useStore.getState().discoverRun === mine) useStore.getState().setDiscoverRun(null);
    throw err;
  }
}
