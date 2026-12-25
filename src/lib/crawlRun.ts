/**
 * A Discover run and what it found, kept outside the panel.
 *
 * The panel is unmounted when another dock tab, the Addresses screen or
 * Help is shown, and a crawl started from it goes on in the backend. Its
 * events and its result used to be heard only by the panel: left for a
 * minute, the panel came back idle, with no Stop and an empty table, and
 * a result that arrived meanwhile was never shown and could not be loaded.
 * A finished run's results went the same way before they were applied,
 * the panel's own Back up button among the ways to lose them.
 *
 * What a run is doing and what it found live here, for both engines and
 * for walk files: read by the panel whenever it is mounted, written by
 * one listener that is started once and never removed, and let go of when
 * the project is closed. Nothing typed as a password is kept.
 */
import { ipc } from './ipc';
import type { CrawlEvent, CrawlFailure, CrawlResult, CrawledDevice, DeviceClassName, Incomplete, LeftOut, RefusedAtLogin, Neighbor } from './ipc';
import { reduceCrawlTable, type CrawlTable } from './crawlTable';
import { readInPart } from './incomplete';
import { isWayOut } from './neighbourKinds';
import { reasonWithoutAddress } from './failures';
import { kept } from './keptState';
import type { Change } from './reconcile';
import { sweptLine } from './subnetScan';
import { useStore } from '../state/store';
import { t } from '../i18n';

/** One line of the results table. */
export type Row = {
  key: string;
  name: string;
  address: string;
  probeTarget: string;
  klass: DeviceClassName;
  platform: string | null;
  reached: boolean;
  /** How the device answered, so the table never overstates what is known.
   *  `route`: nothing answered and nothing heard it; a default route names
   *  its address as the next hop. `null`: a neighbour reported it. */
  via: 'ssh' | 'snmp' | 'reported' | 'route' | null;
  /** Why its reading was cut short and what was not read; absent for a
   *  device read in full. */
  incomplete?: Incomplete;
  /** It refused the run's login, or its enable password. */
  refused?: RefusedAtLogin;
  picked: boolean;
};

/** What a run found, as the review builds from it. */
/** `cancelled`: the run was stopped before it finished. `readAt`: when the
 *  result was read, once for the result: the date its tables carry onto a
 *  device, however often the result is compared with the page. */
export type Found = { devices: CrawledDevice[]; notVisited: Neighbor[]; firstSeenKeys?: CrawlResult['firstSeenKeys']; cancelled?: boolean; readAt?: number;
  /** The subnets the run was held inside, as it was sent them, none for a
   *  run with no boundary; absent where nothing says, and the form's are taken. */
  within?: string[] };

/** A classic crawl is under way. */
export const classicRunning = kept(() => false);
export const crawlStatus = kept<string | null>(() => null);
/** A second factor is being waited for. */
export const crawlPush = kept<string | null>(() => null);
/** The live table: each address and how far it has got. */
export const crawlTable = kept<CrawlTable>(() => new Map());
export const crawlRows = kept<Row[]>(() => []);
/** Row keys already in the table, so a device is listed once. */
export const crawlSeenKeys = kept(() => new Set<string>());
// Written only by the final result, never by the event stream. The two
// arrive on separate channels with no ordering between them, so letting
// both write produced a list that disagreed with its own count.
export const crawlFailures = kept<CrawlFailure[]>(() => []);
/** Live count while the crawl runs, so failures are visible before it ends. */
export const crawlLiveFailed = kept(() => 0);
/** What a collection run did not visit, and why. */
export const crawlLeftOut = kept<LeftOut | null>(() => null);
export const crawlResult = kept<Found | null>(() => null);
export const crawlDebugLogPath = kept<string | null>(() => null);
/** `repliesOnly`: a collection run's folder, which holds the replies and no debug log. */
export const crawlSupportResult = kept<{ folder: string; files: number; problem?: string | null; repliesOnly?: boolean } | null>(() => null);
/** How many logins the project keeps were left out of the last run started,
 *  by either engine, the vault being locked. */
export const crawlKeptLeftOut = kept<number>(() => 0);
/** Whether Discover's form holds a seed and a login it could start with,
 *  for the first-crawl tour. Two yes-or-no answers only: never the seed,
 *  the username or anything typed as a password. */
export const crawlForm = kept<{ seed: boolean; login: boolean }>(() => ({ seed: false, login: false }));
/** The review of what a run would change, and what is ticked in it. */
export const crawlReview = kept<{ changes: Change[]; ticked: Set<string>; dangling: number } | null>(() => null);

/** A crawl's devices, then the neighbours it only heard about, as table rows —
 *  skipping any key already shown. Shared by a live crawl and by walk files
 *  read from disk. */
export function resultRows(r: { devices: CrawledDevice[]; notVisited: Neighbor[]; failures?: readonly CrawlFailure[] }, seen: Set<string>): Row[] {
  // A crawl that names its failures says there which login was refused.
  const refusedAt = new Map((r.failures ?? []).flatMap((f): [string, RefusedAtLogin][] =>
    f.kind === 'auth-rejected' ? [[f.address, 'login']] : f.kind === 'enable-refused' ? [[f.address, 'enable']]
      : f.kind === 'enable-missing' ? [[f.address, 'enable-missing']] : []));
  const next: Row[] = [];
  const add = (row: Row) => {
    if (seen.has(row.key)) return;
    seen.add(row.key);
    next.push(row);
  };
  // Two devices that were each reached, under one name at two addresses,
  // are two rows: the second is keyed by its name and address. Keyed by
  // name alone it was never listed, and so could not be ticked or drawn.
  const reachedAt = new Map<string, string>();
  const keyOf = (d: CrawledDevice) => {
    const first = reachedAt.get(d.hostname);
    if (first === undefined) reachedAt.set(d.hostname, d.address);
    return first === undefined || first === d.address ? d.hostname : `${d.hostname}@${d.address}`;
  };
  // What a controller lists as its own is described by it, and so is an
  // access point, which only a controller describes. A device drawn for the
  // cable or the hosts a neighbour reported on it is not: it was seen by a
  // neighbour, as one that was not visited is.
  const byController = (n: Neighbor) => n.discoveredBy === 'controller' || n.discoveredBy === 'fortiLink';
  const administered = new Set(r.devices.flatMap((d) => [
    ...(d.managed ?? []).map((m) => m.shortName),
    ...(d.neighbors ?? []).filter(byController).flatMap((n) => [n.shortName, d.reachedBy === 'reported' ? d.hostname : n.shortName]),
  ]).map((name) => name.toLowerCase()));
  const described = (d: CrawledDevice) => d.class === 'access-point' || administered.has(d.hostname.toLowerCase()) || Boolean(d.serial);
  r.devices.forEach((d: CrawledDevice) => {
    // What a neighbour alone says, as the result table names it.
    const heard = d.reachedBy === 'reported' && !described(d);
    add({
      key: keyOf(d),
      name: d.hostname,
      address: d.address,
      probeTarget: d.probeTarget,
      klass: d.class,
      platform: d.platform,
      reached: !d.refused,
      via: heard ? null : d.reachedBy,
      ...(readInPart(d) ? { incomplete: readInPart(d)! } : {}),
      ...(d.refused ? { refused: d.refused } : {}),
      // One that refused the login is a claim until it is read, and so is
      // one a neighbour named, whichever of the run's lists it is in.
      picked: !d.refused && !heard,
    });
  });
  r.notVisited.forEach((n: Neighbor) => {
    const refused = n.addresses.map((a) => refusedAt.get(a.ip)).find(Boolean);
    add({
      key: n.shortName,
      name: n.shortName,
      address: n.addresses[0]?.ip ?? '',
      probeTarget: n.addresses[0]?.ip ?? '',
      klass: n.class,
      platform: n.platform,
      reached: false,
      via: isWayOut(n) ? 'route' : null,
      ...(refused ? { refused } : {}),
      // Only what we logged into is ticked to begin with. Everything
      // else is a claim from a neighbour, not something confirmed.
      picked: false,
    });
  });
  return next;
}

let listening: Promise<void> | null = null;

/**
 * Start a classic crawl and follow it, wherever it is started from: the
 * listeners first, so nothing it says is missed; what the run before left
 * is let go of; and the run is noted as under way, so the panel shows it
 * and its Stop whenever it is on the screen.
 */
export async function startCrawlRun(
  input: Parameters<typeof ipc.startCrawl>[0], credentials: Parameters<typeof ipc.startCrawl>[1], fallbacks?: Parameters<typeof ipc.startCrawl>[2], keptLeftOut = 0,
): Promise<void> {
  // One at a time: a second would be refused, and must not clear the first one's table here.
  if (classicRunning.get()) throw new Error(t('discover.alreadyRunning'));
  await watchCrawlRuns();
  crawlRows.set([]);
  crawlSeenKeys.set(new Set());
  crawlFailures.set([]);
  crawlLiveFailed.set(0);
  crawlLeftOut.set(null);
  crawlPush.set(null);
  crawlResult.set(null);
  crawlKeptLeftOut.set(keptLeftOut);
  crawlTable.set(new Map());
  // The collector's list of an earlier run is not this run's either.
  if (useStore.getState().discoverDevices) useStore.getState().setDiscoverDevices(null);
  classicRunning.set(true);
  try {
    await ipc.startCrawl(input, credentials, fallbacks);
  } catch (err) {
    classicRunning.set(false);
    throw err;
  }
}

/** Start listening to the classic crawler, once. Safe to call from every
 *  mount. The promise is kept when both listeners are in place: registering
 *  them is a round trip, and a crawl started before it lands is not heard. */
export function watchCrawlRuns(): Promise<void> {
  if (listening) return listening;
  const events = ipc.onCrawlEvent((e: CrawlEvent) => {
    // Every event also moves a row of the live table.
    crawlTable.set((table) => reduceCrawlTable(table, e));
    switch (e.kind) {
      case 'started':
        // The collector's list of an earlier run is not this run's.
        if (useStore.getState().discoverDevices) useStore.getState().setDiscoverDevices(null);
        crawlStatus.set(`Walking the network from ${e.seed}…`);
        break;
      case 'ssh': {
        // The progress is nested; before, this read fields off a
        // flattened event that never arrived under this kind.
        const p = e.progress;
        if (p.kind === 'awaitingSecondFactor') {
          // A push is pending. The one status that has to shout: without
          // it, waiting for Duo looks exactly like a hang.
          crawlPush.set(p.message);
        } else if (p.kind === 'connecting') {
          crawlStatus.set(`Connecting to ${p.host}…`);
        }
        break;
      }
      case 'scanned':
        crawlStatus.set(sweptLine(e));
        break;
      case 'reached':
        crawlPush.set(null);
        crawlStatus.set(`Reached ${e.hostname} (${e.address})`);
        break;
      case 'failed':
        crawlLiveFailed.set((n) => n + 1);
        crawlStatus.set(`${e.failure.address} could not be reached — ${reasonWithoutAddress(e.failure.address, e.failure.reason)}`);
        break;
      case 'finished':
        classicRunning.set(false);
        crawlPush.set(null);
        crawlStatus.set(e.cancelled ? `Stopped — reached ${e.reached}, ${e.failed} failed` : `Reached ${t('plural.device', { count: e.reached })}, ${e.failed} failed`);
        break;
    }
  });
  const results = ipc.onCrawlResult((r: CrawlResult) => {
    // Every crawl is kept, so two can be compared later — written
    // by the crawl itself as it goes, so nothing is sent back.
    const next = resultRows(r, crawlSeenKeys.get());
    crawlRows.set((prev) => [...prev, ...next]);
    crawlFailures.set(r.failures);
    // Where it went, so it can be found and sent on.
    crawlDebugLogPath.set(r.debugLogPath ?? null);
    crawlSupportResult.set(r.supportCapture ?? null);
    // The adjacencies live here and nowhere else. Flattening to rows threw
    // away who is plugged into what, which is why the built diagram used
    // to be a grid of unconnected boxes.
    crawlResult.set({ devices: r.devices, notVisited: r.notVisited, firstSeenKeys: r.firstSeenKeys, cancelled: r.cancelled || undefined, readAt: Date.now() });
  });
  listening = Promise.all([events, results]).then(() => undefined, () => undefined);
  return listening;
}
