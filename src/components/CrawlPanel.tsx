import { scannedOf } from '../lib/subnetScan';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { dockOwnerWindow } from '../lib/dockWindow';
import { t } from '../i18n';
import { DeviceWait } from './DeviceWait';
import { EmptyState } from './EmptyState';
import { useRovingTabindex } from './useRovingTabindex';
import { pickedByRole, roleCounts } from '../lib/deviceRoles';
import { monitoredEdges, monitoredNodes } from '../state/chromeSelectors';
import { useStore } from '../state/store';
import { startDiscoverRun, stopDiscoverRun, watchDiscoverRuns } from '../lib/discoverRun';
import { watchCollectionRuns } from '../lib/collectionRun';
import {
  ipc,
  isDesktop,
  type CrawlDetails,
  type CrawledDevice,
  type CollectionInput,
  type CollectionRunSummary,
  type CollectionScope,
  type CrawlResult,
  type DeviceClassName,
  type Neighbor,
  type SnmpInput,
  type StoredSettings,
} from '../lib/ipc';
import { CredentialPicker, SavedCredentialSelect } from './CredentialPicker';
import { useVaultRefusal, useVaultState } from './VaultGate';
import { CollectionPanel } from './CollectionPanel';
import { PortInput } from './PortInput';
import { platformName, roleName } from '../lib/discoveryNames';
import { runName } from '../lib/runName';
import { isStopping } from '../lib/jobs';
import { INFRASTRUCTURE_KINDS, OFFERED_PLATFORMS, againInput, formOf, heldInput, leavesALimit, loginGiven, publicRangesOf, savedOf, waitsForThePerson, whereInput, withOfferedPlatform, withoutPublicRanges, type ScopeForm } from '../lib/collectAgain';
import { DiscoverDeviceList } from './DiscoverDeviceList';
import { bindingsFor, ruleProblem, type CredentialRule } from '../lib/credentialBindings';
import { leftOutGroups, leftOutLine, notVisited, limitAddresses, SEEDS_MOST, withSeedsCounted, type SeedsAdded } from '../lib/leftOut';
import { lastOpenableRun, offeredRunLine, openRunResult } from '../lib/lastRun';
import { UnreachedList } from './UnreachedList';
import { FailedDevices } from './FailedDevices';
import { ShowInFolder } from './ShowInFolder';
import { CrawlResultsTable } from './CrawlResultsTable';
import {
  classicRunning, crawlDebugLogPath, crawlFailures, crawlForm, crawlKeptLeftOut, crawlLeftOut, crawlLiveFailed, crawlPush, crawlResult, crawlReview, crawlRows, crawlSeenKeys, crawlStatus, crawlSupportResult, crawlTable,
  resultRows, startCrawlRun, watchCrawlRuns, type Found,
} from '../lib/crawlRun';
import { useKept } from '../lib/keptState';
import { uid } from '../lib/id';
import { seedsFromCsv } from '../lib/seeds';
import { discoverySuggestions, filledFrom, fillSummary } from '../lib/discoverySuggestions';
import { dryRun, inCidr, ipToInt, parseCidr, type DryRunPlan } from '../lib/dryRun';
import { reconcile, type Change } from '../lib/reconcile';
import { keptIdentities, listedIdentities, reviewable } from '../lib/reviewFilter';
import { REVIEW_FILTER_FROM, reviewGroups, withTicks, type ReviewKind } from '../lib/reviewGroups';
import { CLASS_LABEL, resultMatches } from '../lib/resultRows';
import { canDiscover, fromVault, runBar } from '../lib/discoverReady';
import { readProfile, type CrawlProfile } from '../lib/crawlProfiles';
import { crawlFindings, drawnCables, FINDING_LABEL } from '../lib/crawlFindings';
import { onKnownEndpointsSaved, readKnownEndpoints, type KnownEntry } from '../lib/knownEndpoints';
import { howJudged } from '../lib/incomplete';
import { INTENT_KINDS, intentFindings, intentUnjudged, newIntentRule, ruleComplete, ruleLabel, type IntentKind, type IntentRule } from '../lib/intentChecks';
import { stateCounts, STATE_LABEL, tableRows, type CrawlTable } from '../lib/crawlTable';
import { SubnetList } from './SubnetList';
import { publicRangeNote } from '../lib/subnetReach';
import { forbidOlderSshFromSetting, forbidOlderSshToSetting, olderSshForRun } from '../lib/olderSsh';
import { collectorPace, PACE_CHOICES, paceFromSetting, paceToSetting } from '../lib/runPace';
import { newProbe } from '../lib/probes';
import { foldedMessage } from '../lib/earlierDraws';
import { buildTopology } from '../lib/topology';
import { ChangeReport, type ComparedPage } from './ChangeReport';
import { inferredSwitches, selectAttached, vendorCounts, attachedRows, sortAttachedRows, type AttachedColumn } from '../lib/attached';
import { USUAL_PORT } from '../lib/devicePort';
import type { HandedTarget } from '../lib/backupTargets';
import type { DeviceNodeData } from '../types/domain';
import { activePage } from '../lib/pages';
import {
  DEVICE_LIMIT_DEFAULT,
  DEVICE_LIMITS,
  deviceLimitFromSetting,
  deviceLimitToSetting,
  jumpServerFromSetting,
  jumpServerToSetting,
  loginKindsFromSetting,
  loginKindsToSetting,
  oneOf,
} from '../lib/scanMemory';

import { ChromeIcon } from './chromeIcons';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { standsForDevice } from '../lib/deviceKind';
import { loginsInTurn } from '../lib/loginsInTurn';

/** The platforms a collector run can be told its devices are, and the
 *  roles; the hosts too: Linux and Proxmox (`hosts`), ESXi, Windows. */
const ROLES = ['switch', 'router', 'firewall', 'wlc', 'host'];

/** The glyphs the canvas already knows, keyed by discovered class. */
/** A list's choices with the one in force among them: an earlier run may
 *  have been sent a number the form does not offer. */
const offering = (choices: readonly number[], now: number): number[] => (choices.includes(now) ? [...choices] : [...choices, now].sort((a, b) => a - b));
/** How many addresses of one reason the not-visited list shows; the rest are counted. */
const LEFT_OUT_SHOWN = 200;

/** Everything that can be ticked as somewhere to log in to. Phones, printers
 *  and cameras are on the list because someone may genuinely want to, not
 *  because it is a good idea by default. */
const LOGIN_CHOICES: { value: DeviceClassName; label: string }[] = [
  { value: 'router', label: 'Routers' },
  { value: 'switch', label: 'Switches' },
  { value: 'firewall', label: 'Firewalls' },
  { value: 'wireless-controller', label: 'WLCs' },
  { value: 'access-point', label: 'Access points' },
  { value: 'server', label: 'Servers' },
  { value: 'printer', label: 'Printers' },
  { value: 'camera', label: 'Cameras' },
  { value: 'phone', label: 'Phones' },
  { value: 'endpoint', label: 'Endpoints' },
  { value: 'unknown', label: 'Unclassified' },
];

/** One row of the results list: something reached, or something merely seen. */
/**
 * Discover, then filter, then build — in that order and as three visible steps.
 *
 * A crawl of a real network finds far more than anyone wants to draw. Nothing
 * reaches the canvas until it has passed a filter the user set, and the filter
 * is applied here rather than during the crawl so changing your mind costs a
 * click instead of another walk of the estate.
 */
/** One SNMP credential the operator has entered or picked. */
type SnmpRow = {
  key: string;
  version: 'v2c' | 'v3';
  community: string;
  user: string;
  auth: string;
  authPass: string;
  priv: string;
  privPass: string;
  /** Set when this row is a saved credential rather than a typed one. */
  credentialId: string | null;
};

/** What of an SNMP row may be written to the plain-text settings table.
 *
 *  **Never a community string and never a passphrase.** Those are secrets,
 *  they live in the encrypted vault, and the only thing that crosses into
 *  settings is the id of the credential holding them. */
export function snmpRowsShape(rows: SnmpRow[]): string {
  return JSON.stringify(
    rows.map((r) => ({
      version: r.version,
      user: r.user,
      auth: r.auth,
      priv: r.priv,
      credentialId: r.credentialId,
    })),
  );
}

/** Rebuilds rows from what was saved, with every secret field left empty. */
export function restoreSnmpRows(stored: string): SnmpRow[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(stored);
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  return parsed.map((raw) => {
    const r = (raw ?? {}) as Record<string, unknown>;
    return {
      ...blankSnmpRow(),
      version: r.version === 'v3' ? ('v3' as const) : ('v2c' as const),
      user: typeof r.user === 'string' ? r.user : '',
      auth: typeof r.auth === 'string' ? r.auth : 'sha',
      priv: typeof r.priv === 'string' ? r.priv : 'aes 256',
      credentialId: typeof r.credentialId === 'string' ? r.credentialId : null,
    };
  });
}

let snmpRowSeq = 0;
function blankSnmpRow(): SnmpRow {
  snmpRowSeq += 1;
  return {
    key: `snmp-${snmpRowSeq}`,
    version: 'v2c',
    community: '',
    user: '',
    auth: 'sha',
    authPass: '',
    priv: 'aes 256',
    privPass: '',
    credentialId: null,
  };
}

/** The rows that are complete enough to be worth sending.
 *
 *  Half a v3 user fails on every device with an error that looks like the
 *  devices are at fault, so an incomplete row is dropped rather than tried.
 *  Pure, so the rule is tested without a form. */
export function snmpRowsForRun(rows: SnmpRow[]): {
  typed: SnmpInput[];
  savedIds: string[];
} {
  const typed: SnmpInput[] = [];
  const savedIds: string[] = [];
  for (const r of rows) {
    if (r.credentialId) {
      savedIds.push(r.credentialId);
      continue;
    }
    if (r.version === 'v2c') {
      if (r.community.trim()) typed.push({ version: 'v2c', community: r.community.trim() });
      continue;
    }
    if (!r.user.trim() || !r.authPass) continue;
    typed.push({
      version: 'v3',
      username: r.user.trim(),
      authProtocol: r.auth,
      authPassword: r.authPass,
      privacy: r.priv || undefined,
      privacyPassword: r.privPass,
    });
  }
  return { typed, savedIds };
}

export function CrawlPanel({
  onBackup,
}: {
  /** Hands devices to the Backups tab, which owns the credentials and the
   *  folder. Duplicating the backup form here would mean two places to keep
   *  right. */
  onBackup: (targets: HandedTarget[]) => void;
}) {
  // The document is read when a button is pressed, never followed: the form
  // shows nothing of the page, and following it drew the whole form again
  // for every click, drop and key on the canvas.
  const meta = useStore((s) => s.meta);
  const [seed, setSeed] = useState('');
  // Addresses a run left behind, added to the seeds up to what a run takes.
  const addSeeds = (addresses: string[]): SeedsAdded => {
    const got = withSeedsCounted(seed, addresses);
    setSeed(got.text.split(/\n/).join(', '));
    return got;
  };
  const [subnets, setSubnets] = useState<string[]>([]);
  // The subnets whose scan box is ticked.
  const [sweep, setSweep] = useState<string[]>([]);
  // Discover everything: follow neighbours beyond the listed subnets.
  const [followAnywhere, setFollowAnywhere] = useState(false);
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [enablePassword, setEnablePassword] = useState('');
  const [secondFactor, setSecondFactor] = useState(false);
  // The seed as it was when the run started, for the stored crawl.
  const seedRef = useRef('');
  // The tables beyond neighbours, each a command or two a device.
  const [details, setDetails] = useState<CrawlDetails>({
    routes: true, spanningTree: true, vlans: true,
    // Off until asked for. Read-only like everything else, but their
    // parsers are documentation-built and unproven.
    vrfs: false, overlay: false,
  });
  const [reverseDns, setReverseDns] = useState(true);
  // Off unless asked for. A log nobody asked for is a file nobody is
  // guarding.
  const [debugLog, setDebugLog] = useState(false);
  const [debugLogPath] = useKept(crawlDebugLogPath);
  // The support capture — every identity reply, redacted, in a folder.
  const [supportCapture, setSupportCapture] = useState(false);
  const [supportResult] = useKept(crawlSupportResult);
  // Where each device is, live.
  // What a run is doing and what it found are kept outside the panel
  // (lib/crawlRun): they are still here after another tab was shown.
  const [table, setTable] = useKept(crawlTable);
  // The plan a run would follow, worked out with nothing sent.
  const [plan, setPlan] = useState<DryRunPlan | null>(null);
  // A crawl's changes, waiting to be accepted.
  const [review, setReview] = useKept(crawlReview);
  const [concurrency, setConcurrency] = useState(4);
  const [perHost, setPerHost] = useState(300);
  const [retries, setRetries] = useState(1);
  // The collector's own retries and pacing, under Advanced.
  const [sessionRetries, setSessionRetries] = useState(0);
  const [loginGap, setLoginGap] = useState(0);
  const [jumpGap, setJumpGap] = useState(0);
  const [commandPause, setCommandPause] = useState(0);
  const runPace = useMemo(() => ({
    concurrency, perHostTimeoutSecs: perHost, retries,
    sessionRetries, loginGapSecs: loginGap, jumpGapSecs: jumpGap, commandPauseMs: commandPause,
  }), [concurrency, perHost, retries, sessionRetries, loginGap, jumpGap, commandPause]);
  const [port, setPort] = useState(22);
  // Whether the port fields hold a port: while one does not, nothing starts.
  const [portOk, setPortOk] = useState(true);
  const [jumpPortOk, setJumpPortOk] = useState(true);
  const [credentialId, setCredentialId] = useState<string | null>(null);
  const [maxHops, setMaxHops] = useState(4);
  // The most devices one run may visit; kept with the project.
  const [maxDevices, setMaxDevices] = useState(DEVICE_LIMIT_DEFAULT);
  const [preference, setPreference] = useState<'loopback' | 'management' | 'first'>('loopback');
  // SNMP is optional and only used where SSH is refused, so it lives behind a
  // disclosure rather than adding six more fields to the main row.
  const [snmpOpen, setSnmpOpen] = useState(false);
  // A list, not one. A real estate answers several ways — a Catalyst
  // on v3 with SHA and AES-256, older kit on v2c with a community — and one
  // credential means a crawl that identifies a fraction of what it could.
  const [snmpRows, setSnmpRows] = useState<SnmpRow[]>([blankSnmpRow()]);

  const [runningClassic, setRunning] = useKept(classicRunning);
  // The catalog-driven collector, following neighbours, by
  // default; the older crawler stays a choice until the new one covers it.
  const [engine, setEngine] = useState<'collector' | 'classic'>('collector');
  // Advanced, folded unless asked for — in the store, because the
  // Collect view lives under it and the dock's old Collect tab opens it.
  const advanced = useStore((s) => s.discoverAdvanced);
  const setAdvanced = useStore((s) => s.setDiscoverAdvanced);
  // A collector run lives in the store, so it is still here after a
  // tab change; The controls only the classic crawler reads.
  const discoverRun = useStore((s) => s.discoverRun);
  // The devices of the collection run being followed, one row each, live.
  const discoverDevices = useStore((s) => s.discoverDevices);
  const [status, setStatus] = useKept(crawlStatus);
  const running = runningClassic || discoverRun !== null;
  // Stop was pressed, here or on the job strip.
  const stopping = useStore((s) => Boolean(s.discoverRun?.stopping) || isStopping(s.jobs, s.discoverRun ? 'collect' : 'crawl'));
  // The collector chosen: the controls only the classic crawler reads say
  // so, and the ones only the collector reads are offered.
  const collectorChosen = engine === 'collector';
  useEffect(() => {
    void watchDiscoverRuns();
    // The live log and the end of a run started here, heard with the
    // runs view under Advanced folded.
    watchCollectionRuns();
  }, []);
  useEffect(() => {
    if (discoverRun) setStatus(discoverRun.status);
  }, [discoverRun, setStatus]);
  // The REST side for a FortiGate or AOS-CX, and for the FMC named under Advanced.
  const [apiCredentialId, setApiCredentialId] = useState<string | undefined>();
  // The collector's own options, under Advanced: the platform and role
  // given instead of recognised, light commands only, the FMC that manages
  // the FTDs, and asking again what a device refused on its last run,
  // which belongs to one press and is not kept.
  const [osHint, setOsHint] = useState('');
  const [role, setRole] = useState('');
  const [lightOnly, setLightOnly] = useState(false);
  const [fmcHost, setFmcHost] = useState('');
  const [askAgain, setAskAgain] = useState(false);
  // A folder of captured output, read through the collector with no device.
  const [importFolder, setImportFolder] = useState('');
  // Collect again: what an earlier run was pointed at, held for the next
  // Discover when its login has to be typed or its subnets hold a public
  // range; and what Collect again did, said on the run timeline. The form
  // shows the held run meanwhile: `formWas` is what it held before, which
  // is what the project keeps of its scan and what the form goes back to.
  const [againScope, setAgainScope] = useState<{ run: string; scope: CollectionScope; formWas: ScopeForm } | null>(null);
  const [againNote, setAgainNote] = useState<string | null>(null);
  const [pushMessage, setPushMessage] = useKept(crawlPush);
  const [problem, setProblem] = useState<string | null>(null);
  useVaultRefusal(problem, () => setProblem(null));
  const [rows, setRows] = useKept(crawlRows);
  // Written only by the final result, never by the event stream. The two
  // arrive on separate channels with no ordering between them, so letting both
  // write produced a list that disagreed with its own count.
  const [failures, setFailures] = useKept(crawlFailures);
  // Live count while the crawl runs, so failures are visible before it ends.
  const [liveFailed, setLiveFailed] = useKept(crawlLiveFailed);
  // What a collection run did not visit, and why.
  const [leftOut, setLeftOut] = useKept(crawlLeftOut);

  // Chosen before the run: the classes the crawl is allowed to log into.
  // Everything discovered is drawn either way — this only decides what gets a
  // connection attempt, which is what sets off intrusion alerts.
  const [loginClasses, setLoginClasses] = useState<DeviceClassName[]>([...INFRASTRUCTURE_KINDS]);
  const [transport, setTransport] = useState<'ssh' | 'telnet' | 'sshThenTelnet'>('ssh');
  const telnetOff = !!useAdminPolicy()?.telnetOff;
  // Reach each device by hopping through the one that found it.
  const [hopThrough, setHopThrough] = useState(false);
  // The older SSH algorithms: a device that agrees on none of the newer
  // ones is connected to once more with the older ones offered after
  // them. The addresses named here are offered them at the first
  // connection, and the tick forbids the second connection for every
  // device not named. Offered with the collector; the classic crawler
  // reads neither.
  const [legacySsh, setLegacySsh] = useState('');
  const [forbidOlderSsh, setForbidOlderSsh] = useState(false);
  const olderSsh = useMemo(() => ({ addresses: legacySsh, forbidOthers: forbidOlderSsh }), [legacySsh, forbidOlderSsh]);
  const legacyOffered = collectorChosen;
  // A jump server the devices are reached through, by an SSH tunnel the
  // collector's session opens, so it is offered with the collector. Its
  // login is a saved one of its own, never the devices' and never offered
  // to a device in turn.
  const jumpOffered = collectorChosen;
  const [jumpOn, setJumpOn] = useState(false);
  const [jumpHost, setJumpHost] = useState('');
  const [jumpPort, setJumpPort] = useState(22);
  // Counted up each time the form's ports are set from here (a kept scan,
  // a held run, a profile), so that a port field left empty shows the port
  // again even where it is the one the form already held.
  const [portsGiven, setPortsGiven] = useState(0);
  const [jumpCredentialId, setJumpCredentialId] = useState<string | undefined>(undefined);
  const [jumpReach, setJumpReach] = useState('');
  const jumpServer = jumpOffered && jumpOn
    ? { host: jumpHost.trim(), port: jumpPort, credentialId: jumpCredentialId ?? '', reach: jumpReach.trim() }
    : undefined;
  // A jump server ticked without its address or its own login cannot be
  // used, so the run does not start until both are given.
  const jumpIncomplete = !!jumpServer && (!jumpServer.host || !jumpServer.credentialId);
  const portsOk = portOk && (!jumpServer || jumpPortOk);
  // Silent devices — the ones that announce nothing — are drawn only when
  // asked for. A flat /24 can hold two hundred, and drawing them all buries
  // the topology the diagram exists to show.
  const [showAttached, setShowAttached] = useState(false);
  // Looking at the devices seen on switch ports is not choosing them.
  const [addAttached, setAddAttached] = useState(false);
  const [attachedVendor, setAttachedVendor] = useState('');
  const [attachedSubnet, setAttachedSubnet] = useState('');
  const [attachedPort, setAttachedPort] = useState('');
  const [singlePortOnly, setSinglePortOnly] = useState(true);
  // A second login, tried only where the first is rejected.
  const [backupOpen, setBackupOpen] = useState(false);
  const [backupUsername, setBackupUsername] = useState('');
  const [backupPassword, setBackupPassword] = useState('');
  const [backupEnable, setBackupEnable] = useState('');
  const [result, setResult] = useKept(crawlResult);
  // The result whose changes were last applied to the diagram, if it is still the one shown.
  const [appliedFrom, setAppliedFrom] = useState<Found | null>(null);

  // Filter, applied after the crawl.
  const [classes, setClasses] = useState<DeviceClassName[]>([]);
  const [search, setSearch] = useState('');

  // A scan is set up once and repeated. Everything here is what the
  // run was *shaped* like — never a password: those stay in the vault and are
  // referenced by id. Loaded once on mount; `restored` keeps the save effect
  // below from writing empty defaults over what was just read.
  const [restored, setRestored] = useState(false);
  // What the settings hold of each of the form's keys: read with the form,
  // then kept up with what is written, so only a value that changed is sent.
  const scanWritten = useRef<Map<string, string | null> | null>(null);
  // A seed handed over by the start screen's "Map a network" wins over the
  // one remembered from the last scan — once it has been read.
  const requestedSeed = useStore((s) => s.requestedSeed);
  useEffect(() => {
    if (!restored || !requestedSeed) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setSeed(requestedSeed);
    useStore.getState().requestSeed(null);
  }, [restored, requestedSeed]);
  useEffect(() => {
    let cancelled = false;
    void ipc
      .getSettings()
      .then((st) => {
        if (cancelled) return;
        scanWritten.current = new Map(Object.entries(st).map(([key, value]): [string, string | null] => [key, typeof value === 'string' ? value : null]));
        if (st.scanSeed) setSeed(st.scanSeed);
        if (st.scanSubnets) setSubnets(st.scanSubnets.split(',').filter(Boolean));
        if (st.scanSweep) setSweep(st.scanSweep.split(',').filter(Boolean));
        if (st.scanFollowAnywhere) setFollowAnywhere(st.scanFollowAnywhere === 'true');
        if (st.scanPort) setPort(Number(st.scanPort) || 22);
        setPortsGiven((n) => n + 1);
        if (st.scanMaxHops) setMaxHops(Number(st.scanMaxHops) || 4);
        if (st.scanMaxDevices) setMaxDevices(deviceLimitFromSetting(st.scanMaxDevices));
        // What *this project* keeps wins over the machine-wide
        // setting. The setting is one scan's shape for whoever opens the app;
        // the project's credentials belong to the estate it describes, and a
        // second project must not start with the first one's login.
        // The project's own login is now *offered* as a tick rather
        // than chosen for you — "global should be first but unchecked by
        // default in the discover devices section". A crawl logs into an
        // estate, and it must not start doing that because a credential was
        // saved for something else. What the *scan* was last set up with is
        // still restored, because that is this form's own memory rather than
        // somebody else's credential.
        if (st.scanCredentialId) setCredentialId(st.scanCredentialId);
        // What the run may log in to, and how. These were not kept, and
        // came back as their defaults each time the form was put on the
        // screen again: kinds of device unticked for this network were
        // ticked again after a look at another tab.
        const kinds = loginKindsFromSetting(st.scanLoginKinds, LOGIN_CHOICES.map((c) => c.value));
        if (kinds) setLoginClasses(kinds);
        const keptEngine = oneOf(st.scanEngine, ['collector', 'classic'] as const);
        if (keptEngine) setEngine(keptEngine);
        const keptTransport = oneOf(st.scanTransport, ['ssh', 'telnet', 'sshThenTelnet'] as const);
        if (keptTransport) setTransport(keptTransport);
        if (st.scanHopThrough) setHopThrough(st.scanHopThrough === 'true');
        if (st.scanSecondFactor) setSecondFactor(st.scanSecondFactor === 'true');
        if (forbidOlderSshFromSetting(st.scanForbidOlderSsh)) setForbidOlderSsh(true);
        // The addresses offered the older SSH algorithms, the jump server
        // (its saved login by id, never a typed one) and the API login by
        // id: a site reached through a jump server is reached through it
        // again after a look at another tab.
        if (st.scanLegacySsh) setLegacySsh(st.scanLegacySsh);
        const jump = jumpServerFromSetting(st.scanJumpServer);
        if (jump) {
          setJumpOn(jump.on);
          setJumpHost(jump.host);
          setJumpPort(jump.port);
          setJumpCredentialId(jump.credentialId);
          setJumpReach(jump.reach);
        }
        if (st.scanApiCredentialId) setApiCredentialId(st.scanApiCredentialId);
        if (st.scanOsHint && OFFERED_PLATFORMS.includes(st.scanOsHint)) setOsHint(st.scanOsHint);
        if (st.scanRole) setRole(st.scanRole);
        if (st.scanLightOnly) setLightOnly(st.scanLightOnly === 'true');
        if (st.scanFmcHost) setFmcHost(st.scanFmcHost);
        // How hard this estate's runs push: kept with the project.
        if (st.scanPace) {
          const kept = paceFromSetting(st.scanPace);
          setConcurrency(kept.concurrency);
          setPerHost(kept.perHostTimeoutSecs);
          setRetries(kept.retries);
          setSessionRetries(kept.sessionRetries);
          setLoginGap(kept.loginGapSecs);
          setJumpGap(kept.jumpGapSecs);
          setCommandPause(kept.commandPauseMs);
        }

        if (st.scanSnmpRows) {
          const restored = restoreSnmpRows(st.scanSnmpRows);
          if (restored.length) {
            setSnmpRows(restored);
            setSnmpOpen(true);
          }
        }
      })
      .catch(() => {})
      .finally(() => {
        if (!cancelled) setRestored(true);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  // The fields an earlier run is shown in when it is collected again.
  const scopeForm = useMemo<ScopeForm>(() => ({
    engine, seed, port, osHint, role, lightOnly, credentialId, apiCredentialId, fmcHost,
    maxHops, maxDevices, subnets, sweep, followAnywhere, loginClasses, transport, hopThrough,
    jump: { on: jumpOn, host: jumpHost, port: jumpPort, credentialId: jumpCredentialId, reach: jumpReach },
  }), [engine, seed, port, osHint, role, lightOnly, credentialId, apiCredentialId, fmcHost, maxHops, maxDevices, subnets, sweep, followAnywhere, loginClasses, transport, hopThrough, jumpOn, jumpHost, jumpPort, jumpCredentialId, jumpReach]);

  // Saved as it is changed rather than on scan, so a run that is set up and
  // then abandoned is still there tomorrow.
  useEffect(() => {
    if (!restored) return;
    // A run held from Collect again is in the form for one press: what
    // the project keeps of those fields is what the form held before it.
    const own = savedOf(scopeForm, againScope?.formWas);
    const save: [keyof StoredSettings, string | null][] = [
      ['scanSeed', own.seed.trim() || null],
      ['scanSubnets', own.subnets.length ? own.subnets.join(',') : null],
      ['scanSweep', scannedOf(own.subnets, own.sweep).join(',') || null],
      ['scanFollowAnywhere', own.followAnywhere ? 'true' : null],
      ['scanPort', String(own.port)],
      ['scanMaxHops', String(own.maxHops)],
      ['scanMaxDevices', deviceLimitToSetting(own.maxDevices)],
      ['scanCredentialId', own.credentialId],
      ['scanSnmpRows', snmpOpen ? snmpRowsShape(snmpRows) : null],
      ['scanLoginKinds', loginKindsToSetting(own.loginClasses)],
      ['scanEngine', own.engine === 'collector' ? null : own.engine],
      ['scanTransport', own.transport === 'ssh' ? null : own.transport],
      ['scanHopThrough', own.hopThrough ? 'true' : null],
      ['scanSecondFactor', secondFactor ? 'true' : null],
      ['scanForbidOlderSsh', forbidOlderSshToSetting(forbidOlderSsh)],
      ['scanPace', paceToSetting(runPace)],
      ['scanLegacySsh', legacySsh.trim() || null],
      ['scanJumpServer', jumpServerToSetting(own.jump)],
      ['scanApiCredentialId', own.apiCredentialId || null],
      ['scanOsHint', own.osHint || null],
      ['scanRole', own.role || null],
      ['scanLightOnly', own.lightOnly ? 'true' : null],
      ['scanFmcHost', own.fmcHost.trim() || null],
    ];
    // One write for the key that changed, not one for each key at every
    // keystroke, and none for a form that still says what was read.
    const written = scanWritten.current;
    for (const [key, value] of save) {
      if (written && (written.get(key) ?? null) === value) continue;
      void ipc.setSetting(key, value).catch(() => {});
    }
    scanWritten.current = new Map([...(written ?? []), ...save]);
  }, [restored, scopeForm, snmpOpen, snmpRows, secondFactor, forbidOlderSsh, runPace, legacySsh, againScope]);

  // Whether the form could start a run, for the first-crawl tour: the
  // same two conditions the Discover button is enabled on.
  const formSeed = Boolean(seed.trim());
  const formLogin = loginGiven({ credentialId, username, password }, againScope !== null);
  useEffect(() => {
    crawlForm.set((was) => (was.seed === formSeed && was.login === formLogin ? was : { seed: formSeed, login: formLogin }));
  }, [formSeed, formLogin]);
  // A run takes the saved logins it uses out of the vault before it begins.
  // Locked, the vault stops a run a saved login was chosen for: the run's
  // own, the jump server's, the API's or an SNMP row's. A run that starts
  // with a typed login goes without the others the project keeps, which the
  // form says beforehand and the bar goes on saying of the run.
  const { vault } = useVaultState();
  const vaultShut = vault.exists && !vault.unlocked;
  const [savedLogins, setSavedLogins] = useState<{ id: string; kind: string }[]>([]);
  useEffect(() => {
    if (!vaultShut) return;
    let live = true;
    void ipc.listCredentials().then((all) => { if (live) setSavedLogins(all.map(({ id, kind }) => ({ id, kind }))); }).catch(() => { if (live) setSavedLogins([]); });
    return () => { live = false; };
  }, [vaultShut, meta?.id]);
  // The saved SNMP logins a run is sent: the rows' own, then the project's.
  const projectSnmp = useStore((s) => s.doc.credentialDefaults?.snmp);
  const snmpRowIds = snmpOpen ? snmpRowsForRun(snmpRows).savedIds : [];
  const allSnmpIds = snmpOpen ? [...new Set([...snmpRowIds, ...(projectSnmp ?? [])])] : [];
  // As text, so the panel is drawn again when they change and not at every
  // edit of the diagram.
  const ruled = useStore((s) => (vaultShut ? [...new Set(bindingsFor(s.doc).map((b) => b.credentialId))].join('\n') : ''));
  const ruledIds = useMemo(() => new Set(ruled.split('\n')), [ruled]);
  const vaultUse = fromVault({
    shut: vaultShut,
    chosen: Boolean(credentialId || jumpServer?.credentialId || (collectorChosen && apiCredentialId)
      || snmpRowIds.length > 0 || againScope?.scope.snmpCredentialId),
    kept: savedLogins.filter((c) => c.kind === 'ssh' || ruledIds.has(c.id) || allSnmpIds.includes(c.id)).length,
  });
  // Without the project's own, where a typed login goes without the vault.
  const snmpSavedIds = vaultShut && !vaultUse.waits ? snmpRowIds : allSnmpIds;
  /** What the Discover button waits for, which the run bar names. */
  const ready = { seed: formSeed, login: formLogin, vaultLocked: vaultUse.waits, portsOk, jumpIncomplete };
  const [ofRunLeftOut] = useKept(crawlKeptLeftOut);
  const bar = runBar(ready, problem ?? status, running, { now: vaultUse.leftOut, ofRun: ofRunLeftOut });

  // A topology built from a collection run opens here, in the same
  // table and review a crawl fills — the way saved SNMP walks are read; and
  // A Discover run on the collector ends here the same way, with
  // the devices that failed and why.
  const pendingCrawlResult = useStore((s) => s.pendingCrawlResult);
  // A result somebody asked to see is far below the form it was asked for
  // from: the panel goes to where it begins, and the keyboard with it.
  const resultRef = useRef<HTMLDivElement>(null);
  const reveal = useRef(false);
  useEffect(() => {
    if (!reveal.current || !result) return;
    reveal.current = false;
    // Once the whole of it is laid out: until then what is under it is too
    // short for it to be brought to the top.
    const win = dockOwnerWindow();
    win.requestAnimationFrame(() => win.setTimeout(() => {
      resultRef.current?.scrollIntoView({ block: 'start' });
      resultRef.current?.focus({ preventScroll: true });
    }));
  }, [result]);
  useEffect(() => {
    if (!pendingCrawlResult) return;
    const built = { devices: pendingCrawlResult.devices, notVisited: pendingCrawlResult.notVisited, cancelled: pendingCrawlResult.cancelled || undefined, readAt: pendingCrawlResult.readAt ?? Date.now(), within: pendingCrawlResult.within };
    crawlSeenKeys.set(new Set());
    setRows(resultRows(built, crawlSeenKeys.get()));
    setFailures((pendingCrawlResult.failures ?? []).map((f) => ({ address: f.address, reason: f.reason })));
    setLiveFailed(0);
    setLeftOut(pendingCrawlResult.leftOut ?? null);
    setResult(built);
    setStatus(pendingCrawlResult.label);
    reveal.current = Boolean(pendingCrawlResult.reveal);
    useStore.getState().setPendingCrawlResult(null);
  }, [pendingCrawlResult, setRows, setFailures, setLiveFailed, setLeftOut, setResult, setStatus]);

  // A run's result is here until the project is closed. After that the tab
  // opens empty while the run itself is kept with the project: the newest
  // one that has a result is named above the form, one press from the
  // review. Looked for only while there is nothing of a run to show, and
  // again whenever a run ends, so that one collected from Advanced, which
  // fills no review rows, is the one named.
  // The offered run's name is written the way the Times setting says:
  // read here so that the line is written again when the setting changes.
  useStore((s) => s.settings.timeFormat);
  const nothingFound = !running && rows.length === 0;
  const [lastRun, setLastRun] = useState<CollectionRunSummary | null>(null);
  const [openingLast, setOpeningLast] = useState(false);
  const openProject = meta?.id ?? null;
  const runsEnded = useStore((s) => s.runsEnded);
  const collecting = useStore((s) => s.collectionRun.busy);
  useEffect(() => {
    if (!openProject || !nothingFound) return;
    let live = true;
    void ipc
      .listCollectionRuns(openProject)
      .then((runs) => { if (live) setLastRun(lastOpenableRun(runs)); })
      .catch(() => { if (live) setLastRun(null); });
    return () => { live = false; };
  }, [openProject, nothingFound, runsEnded, collecting]);
  const offeredRun = nothingFound && lastRun && lastRun.projectId === openProject ? lastRun : null;
  const openLastRun = () => {
    if (!offeredRun) return;
    setProblem(null);
    setOpeningLast(true);
    void openRunResult(offeredRun)
      .catch((err: unknown) => setProblem(err instanceof Error ? err.message : String(err)))
      .finally(() => setOpeningLast(false));
  };

  // The classic crawler's events and result are heard by one listener that
  // outlives the panel: a crawl goes on while another tab is shown, and
  // what it did meanwhile is here when this one is shown again.
  useEffect(() => {
    void watchCrawlRuns();
  }, []);

  /** Saved snmpwalk files, one device each, read into the table as if
   *  a crawl had reached them over SNMP. Nothing is contacted. */
  const readWalks = async (files: File[]) => {
    setProblem(null);
    const devices: CrawledDevice[] = [];
    const notes: string[] = [];
    for (const file of files) {
      try {
        const r = await ipc.readSnmpWalk(await file.text());
        if (r.device) devices.push(r.device);
        for (const p of r.problems) notes.push(`${file.name}: ${p}`);
        if (r.unknownRows > 0) notes.push(`${file.name}: ${t('plural.row', { count: r.unknownRows })} named by MIBs this does not read (${r.unknownNames.slice(0, 3).join(', ')}${r.unknownNames.length > 3 ? '…' : ''}) — walk with -On to keep everything.`);
      } catch (e) {
        notes.push(`${file.name}: ${String(e)}`);
      }
    }
    const names = new Set(devices.map((d) => d.hostname.toLowerCase()));
    const heard = new Map<string, Neighbor>();
    for (const d of devices) for (const n of d.neighbors) if (!names.has(n.shortName.toLowerCase())) heard.set(n.shortName.toLowerCase(), n);
    const walked = { devices, notVisited: [...heard.values()], readAt: Date.now() };
    crawlSeenKeys.set(new Set());
    setRows(resultRows(walked, crawlSeenKeys.get()));
    setFailures([]);
    setResult(walked);
    const read = `Read ${t('plural.device', { count: devices.length })} from ${files.length} walk file${files.length === 1 ? '' : 's'}${walked.notVisited.length ? `, and ${t('plural.neighbour', { count: walked.notVisited.length })} they report` : ''}.`;
    setStatus(read);
    if (notes.length) setProblem(`${read} ${notes.join(' ')}`);
  };

  /** Only sends SNMP credentials when they are complete enough to work. */
  const snmpForRun = () =>
    snmpOpen ? snmpRowsForRun(snmpRows) : { typed: [], savedIds: [] };

  /** What an earlier run left in the review and the status, cleared for a new one from `seedText`. */
  const clearForRun = (seedText: string) => {
    setProblem(null);
    setRows([]);
    setFailures([]);
    setLiveFailed(0);
    setLeftOut(null);
    setPushMessage(null);
    crawlSeenKeys.set(new Set());
    setResult(null);
    // A live table left by an earlier run is not this run's.
    setTable(new Map());
    seedRef.current = seedText.trim();
  };

  /** Sends one collector run, its live log under Advanced started afresh.
   *  `again`: it repeats an earlier run's scope, and is compared when it ends. */
  const launchCollection = async (input: CollectionInput, login: Parameters<typeof startDiscoverRun>[1], backup: Parameters<typeof startDiscoverRun>[2], again: boolean, keptLeftOut = 0) => {
    useStore.getState().setCollectionRun({ live: [], finished: null, again: again ? true : null });
    try {
      await startDiscoverRun(input, login, backup, keptLeftOut);
    } catch (err) {
      useStore.getState().setCollectionRun({ again: null });
      setProblem(err instanceof Error ? err.message : String(err));
    }
  };

  /** Puts `form` in the fields a held run is shown in. */
  const showInForm = (form: ScopeForm) => {
    setEngine(form.engine);
    setSeed(form.seed);
    setPort(form.port);
    setPortsGiven((n) => n + 1);
    setOsHint(form.osHint);
    setRole(form.role);
    setLightOnly(form.lightOnly);
    setCredentialId(form.credentialId);
    setApiCredentialId(form.apiCredentialId);
    setFmcHost(form.fmcHost);
    setMaxHops(form.maxHops);
    setMaxDevices(form.maxDevices);
    setSubnets(form.subnets);
    setSweep(form.sweep);
    setFollowAnywhere(form.followAnywhere);
    setLoginClasses(form.loginClasses);
    setTransport(form.transport);
    setHopThrough(form.hopThrough);
    setJumpOn(form.jump.on);
    setJumpHost(form.jump.host);
    setJumpPort(form.jump.port);
    setJumpCredentialId(form.jump.credentialId);
    setJumpReach(form.jump.reach);
  };

  /** Lets go of a held run: the form shows the project's own scan again. */
  const letGoOfHeld = () => {
    if (againScope) showInForm(againScope.formWas);
    setAgainScope(null);
  };

  /** Collect again, from the run timeline: the chosen run's scope sent in
   *  one press with its saved login, the form untouched; where the login
   *  was typed or the subnets hold a public range, shown in this form and
   *  held for Discover. Either way the scan the project keeps is its own. */
  const collectAgain = (run: CollectionRunSummary) => {
    const projectId = meta?.id;
    if (!projectId || !run.scope) return;
    // A platform an earlier version offered and this one has no catalog for
    // is left out of the form, of the scope held for Discover and of what
    // one press sends: each device is then recognised by its own answer.
    const s = withOfferedPlatform(run.scope);
    const waits = waitsForThePerson(s);
    if (waits) {
      // What the form held before the first run was put in it, not the
      // run it may be showing now.
      const formWas = againScope?.formWas ?? scopeForm;
      showInForm(formOf(s));
      setAgainScope({ run: runName(run.startedMs), scope: s, formWas });
      setProblem(null);
      setAgainNote(
        waits.typeLogin
          ? t('collect.again.typeLogin', { run: runName(run.startedMs) }) + (waits.publicRanges.length ? ` ${t('collect.again.alsoPublic')}` : '')
          : t('collect.again.heldForPublic', { run: runName(run.startedMs) }),
      );
      return;
    }
    letGoOfHeld();
    setAgainNote(null);
    clearForRun(s.targets);
    void launchCollection({ ...againInput(s, projectId, { keepDiagnostic: supportCapture, askAgain }), ...olderSshForRun(olderSsh, s), ...collectorPace(runPace) }, undefined, undefined, true);
  };

  /** The held scope with the subnets the form now shows for it. */
  const heldScope = useMemo(() => (againScope ? { ...againScope.scope, ...whereInput(scopeForm) } : null), [againScope, scopeForm]);
  /** The public ranges it would let the run into. */
  const againPublic = useMemo(() => (heldScope ? publicRangesOf(heldScope) : []), [heldScope]);
  /** The form without them: the run then stays inside its other subnets. */
  const leavePublicOut = () => {
    if (!againScope || !heldScope) return;
    const left = formOf(withoutPublicRanges(heldScope));
    setSubnets(left.subnets);
    setSweep(left.sweep);
    setAgainNote(t('collect.again.publicLeft', { ranges: againPublic.join(', '), run: againScope.run }));
  };

  /** Captured output read into a run, as a collection reads a device's answers; nothing is contacted. */
  const importCaptures = () => {
    const projectId = meta?.id;
    if (!projectId) { setProblem(t('discover.needProject')); return; }
    setProblem(null);
    const folder = importFolder.trim();
    // The status is the import's from here: an earlier run's line is not.
    setStatus(t('collect.importing', { folder }));
    useStore.getState().setCollectionRun({ busy: true });
    void ipc.importCaptures(projectId, folder)
      .then((id) => { setStatus(t('collect.imported', { folder })); useStore.getState().setCollectionRun({ busy: false, finished: id }); })
      .catch((e: unknown) => { setStatus(null); useStore.getState().setCollectionRun({ busy: false }); setProblem(e instanceof Error ? e.message : String(e)); });
  };

  /** A run, or under the collector with `planOnly` the preview of its plan:
   *  each seed logged in to and recognised, and nothing more sent. */
  const start = async (planOnly = false) => {
    clearForRun(seed);
    // A held run is the collector's, whatever the engine now says.
    if (engine === 'collector' || againScope) {
      const projectId = useStore.getState().meta?.id;
      if (!projectId) {
        setProblem(t('discover.needProject'));
        return;
      }
      // The one saved SNMP login the collector's fallback takes.
      const snmpSaved = snmpSavedIds[0];
      const form: CollectionInput = {
        projectId,
        targets: seed.trim(),
        port,
        osHint: osHint || undefined,
        roleOverride: role || undefined,
        planOnly,
        lightOnly,
        credentialId: credentialId ?? undefined,
        keepDiagnostic: supportCapture,
        askAgain,
        fmcHost: fmcHost.trim() || undefined,
        // How far to follow and inside which subnets, the ticked ones
        // swept and logged into after the neighbours, the chips, the
        // transport and the jump server.
        ...whereInput(scopeForm),
        // The addresses offered the older SSH algorithms at once, and
        // whether any other device may be connected to again with them.
        ...olderSshForRun(olderSsh),
        apiCredentialId: apiCredentialId || undefined,
        snmpCredentialId: snmpSaved || undefined,
        // No sweep for a preview, which logs in to the seeds alone.
        ...(planOnly ? { scanSubnets: undefined } : {}),
        // The project's other saved SSH logins, tried in turn when
        // a device refuses the first — the same set the classic crawler
        // uses. The one chosen above is not repeated.
        // The jump server's own login is never one of them.
        fallbackCredentialIds: [
          useStore.getState().doc.credentialDefaults?.ssh,
          ...(useStore.getState().doc.credentialDefaults?.sshMore ?? []),
        ].filter((id): id is string => !!id && id !== credentialId && id !== jumpServer?.credentialId),
        // The saved-login rules and each device's own login, as the
        // classic crawler is sent them: offered first where they apply.
        bindings: bindingsFor(useStore.getState().doc),
        // The pace, as the classic crawler is sent it: one login at a
        // time behind a push factor, devices at once, each device's
        // time, and the retries of a port that did not answer.
        secondFactor,
        atOnce: concurrency,
        perHostTimeoutSecs: perHost,
        retries,
        // A login or command that timed out tried again, the gaps
        // between logins and the pause between commands.
        ...collectorPace(runPace),
      };
      // Collecting a held scope again: what the form cannot show of it (the
      // saved-login rules, the logins tried after the first) is the earlier
      // run's, and the run is compared with it when it ends.
      const held = againScope;
      const again = !!held && !planOnly;
      const input = held ? { ...heldInput(held.scope, form), ...olderSshForRun(olderSsh, held.scope) } : form;
      // Sent, it is held no longer, and the form is the project's again.
      if (again) { letGoOfHeld(); setAgainNote(null); }
      await launchCollection(
        input,
        credentialId ? undefined : { username, password, enablePassword: enablePassword || undefined },
        // The second login, where one was typed.
        backupUsername.trim() ? { username: backupUsername.trim(), password: backupPassword, enablePassword: backupEnable || undefined } : undefined,
        again,
        vaultUse.leftOut,
      );
      return;
    }
    try {
      // Its listeners first, then the run noted as under way.
      await startCrawlRun(
        {
          seed: seed.trim(),
          subnets,
          crawlClasses: loginClasses,
          followAnywhere,
          maxHops,
          maxDevices,
          secondFactor,
          addressPreference: preference,
          port,
          transport,
          snmp: snmpForRun().typed,
          credentialId: credentialId ?? undefined,
          // The project's other SSH logins, tried in order after the
          // first on a device with no login of its own.
          fallbackCredentialIds: [
            useStore.getState().doc.credentialDefaults?.ssh,
            ...(useStore.getState().doc.credentialDefaults?.sshMore ?? []),
          ].filter((id): id is string => !!id && id !== credentialId),
          // The backend has taken saved SNMP credentials by id all along;
          // nothing ever sent one, so the vault's SNMP half was unreachable
          // from a crawl. The passphrases are fetched inside Rust
          // and never travel through the interface.
          // And, when SNMP is asked for, the project's SNMP ones too.
          snmpCredentialIds: snmpSavedIds,
          details,
          reverseDns,
          debugLog,
          supportCapture,
          // Hop through the device that found each one, falling back
          // to a direct session only when a hop cannot be made.
          reach: hopThrough ? 'throughParentThenDirect' : undefined,
          // The ticked subnets, swept and logged into after the neighbours.
          scanSubnets: scannedOf(subnets, sweep),
          concurrency,
          perHostTimeoutSecs: perHost,
          retries,
          // Vault ids only; Rust opens them.
          bindings: bindingsFor(useStore.getState().doc),
          // Which project the run is kept under.
          projectId: useStore.getState().meta?.id,
        },
        { username, password, enablePassword: enablePassword || undefined },
        backupUsername.trim()
          ? [
              {
                username: backupUsername.trim(),
                password: backupPassword,
                enablePassword: backupEnable || undefined,
              },
            ]
          : undefined,
        vaultUse.leftOut,
      );
    } catch (err) {
      setRunning(false);
      setProblem(err instanceof Error ? err.message : String(err));
    }
  };

  const counts = useMemo(() => {
    const by = new Map<DeviceClassName, number>();
    rows.forEach((r) => by.set(r.klass, (by.get(r.klass) ?? 0) + 1));
    return [...by.entries()].sort((a, b) => b[1] - a[1]);
  }, [rows]);

  const visible = useMemo(
    () => rows.filter((r) => (!classes.length || classes.includes(r.klass)) && resultMatches(r, search)),
    [rows, classes, search],
  );

  const picked = visible.filter((r) => r.picked);

  /** Only what was logged into can be backed up: a device seen by a neighbour
   *  has not proved it will accept a session, and one found over SNMP has
   *  proved it will not. */
  const backupable = picked.filter((r) => r.via === 'ssh');

  const backUp = () => {
    if (!backupable.length) return;
    useStore.getState().setStatusMessage(
      `Sending ${t('plural.device', { count: backupable.length })} to the Backups tab`,
    );
    // With the port the run logged in to each on, where that is not 22, and
    // then on the address it was dialled at: the port was proven there.
    const portOf = new Map((result?.devices ?? []).map((d) => [d.address, d.sshPort]));
    onBackup(backupable.map((r) => {
      const port = portOf.get(r.address);
      return port && port !== USUAL_PORT.ssh ? { address: r.address, name: r.name, sshPort: port } : { address: r.probeTarget || r.address, name: r.name };
    }));
  };

  const toggleClass = (c: DeviceClassName) =>
    setClasses((prev) => (prev.includes(c) ? prev.filter((x) => x !== c) : [...prev, c]));
  // The same function at every draw, and every row but the one ticked the
  // same object: the table below draws only the row that changed.
  const toggleRow = useCallback((key: string) =>
    setRows((prev) => prev.map((r) => (r.key === key ? { ...r, picked: !r.picked } : r))), [setRows]);
  const setAllVisible = (picked: boolean) => {
    const keys = new Set(visible.map((v) => v.key));
    setRows((prev) => prev.map((r) => (keys.has(r.key) ? { ...r, picked } : r)));
  };
  /**
   * The choice an engineer actually makes is "the network" against
   * "everything the crawl found". Ticking thirty endpoints one at a time is a
   * chore, not a choice. The individual ticks stay underneath, so this is a
   * starting point rather than a mode.
   */
  const setVisibleByRole = () => {
    const keys = new Set(visible.map((v) => v.key));
    setRows((prev) =>
      prev.map((r) => (keys.has(r.key) ? { ...r, picked: pickedByRole(r) } : r)),
    );
  };
  const roleTotals = useMemo(() => roleCounts(visible), [visible]);

  /**
   * Builds the diagram from the crawl.
   *
   * Not from the rows: those are a flattened list and know nothing about who
   * is plugged into what. The result carries every device's neighbours with
   * the port at each end, which is what makes this a diagram rather than a
   * grid of boxes.
   */
  const attachedFilter = useMemo(
    () => ({
      vendor: attachedVendor,
      subnet: attachedSubnet,
      port: attachedPort,
      // A port carrying several addresses leads to another switch, and what
      // is behind it belongs to that switch rather than this one.
      maxPerPort: singlePortOnly ? 1 : undefined,
    }),
    [attachedVendor, attachedSubnet, attachedPort, singlePortOnly],
  );
  const chosenAttached = useMemo(
    () => (result ? selectAttached(result.devices, attachedFilter, result.notVisited) : []),
    [result, attachedFilter],
  );
  // Crowded ports with nothing announcing itself on them. Computed
  // from what was actually chosen, so a crowd that was filtered away does not
  // leave a switch behind claiming it is there.
  const inferred = useMemo(() => inferredSwitches(chosenAttached), [chosenAttached]);
  // The same rows as a table, sortable by any column.
  const [attachedSort, setAttachedSort] = useState<{ key: AttachedColumn; dir: 1 | -1 }>({ key: 'address', dir: 1 });
  const sortedAttached = useMemo(() => sortAttachedRows(attachedRows(chosenAttached), attachedSort.key, attachedSort.dir), [chosenAttached, attachedSort]);
  const makers = useMemo(() => (result ? vendorCounts(result.devices, result.notVisited) : []), [result]);
  const attachedTotal = useMemo(
    () => (result ? selectAttached(result.devices, {}, result.notVisited).length : 0),
    [result],
  );

  /**
   * The crawl compared with a page: the topology it would draw there and
   * what that changes, one item at a time. The review lists these changes
   * and the report above it tells them before anything is pressed, so both
   * read this one comparison. Nothing is written.
   */
  // By the project's id alone: saving gives the project a new description
  // of itself, and that is nothing to compare again for.
  const projectId = meta?.id ?? null;
  const compare = useCallback(
    (page: ComparedPage) => {
      if (!result || !projectId) return null;
      const bottom = page.nodes.reduce((m, n) => Math.max(m, n.position.y + 120), 0);

      const topo = buildTopology(result, projectId, {
        origin: { x: 80, y: bottom + 80 },
        nodeStyle: page.canvas.nodeStyle,
        linkPath: page.canvas.linkStyle?.pathType,
        attached: addAttached ? chosenAttached : [],
        inferred: addAttached ? inferred : [],
        // A second crawl updates the diagram rather than drawing another copy
        // of the network beside it, so re-running discovery is something you can
        // do weekly instead of once. Scoped to the active page.
        existingNodes: page.nodes,
        existingEdges: page.edges,
        // One result was read once: its tables carry that time however
        // often it is compared, so a device that took them is not offered
        // the same reading again as a newer one.
        collectedAt: result.readAt,
        // An address a check is aimed at stays on its device.
        checks: useStore.getState().doc.probes,
        // Cables on the Physical view, layer-3 hops on the Logical one,
        // where the page has them.
        views: {
          physical: (page.canvas.layers ?? []).find((l) => l.name.toLowerCase() === 'physical')?.id,
          logical: (page.canvas.layers ?? []).find((l) => l.name.toLowerCase() === 'logical')?.id,
        },
      });

      // The run's own subnets, where it kept them: the form may hold others by now.
      const limits = (result.within ?? subnets).map(parseCidr).filter((c): c is NonNullable<typeof c> => c !== null);
      const inScope = limits.length
        ? (address: string) => {
            const ip = ipToInt(address);
            return ip !== null && limits.some((c) => inCidr(ip, c));
          }
        : null;
      // With no limit nothing is offered for removal, and what was not
      // found is still told, to the report.
      // Nor is anything concluded of a device the run failed on, or from
      // a run that was stopped.
      return { topo, changes: reconcile({ page, topo, devices: result.devices, cancelled: result.cancelled, failed: failures.map((f) => f.address), inScope, tellNotFound: true }) };
    },
    [result, projectId, addAttached, chosenAttached, inferred, subnets, failures],
  );
  const changesFor = useCallback((page: ComparedPage) => compare(page)?.changes ?? null, [compare]);

  // The devices a run failed on, made the seeds of the next: in place of
  // what is there, so the run that follows is of those devices. Nothing is
  // started.
  const seedFromFailed = useCallback((addresses: string[]) => setSeed(addresses.join(', ')), []);

  const build = () => {
    if (!result || !meta) return;
    // The ticked rows, by every identity each one has.
    //
    // This used to be a set of row keys — hostnames — matched against the
    // node's drawn **label**. Those agree only while a device has a name. A
    // device the crawl reached but could not name is labelled with its
    // address, its row key is the empty string it was given, and it is
    // dropped here after the topology had correctly placed it. When that
    // device is the seed, and the seed is the core, every distribution switch
    // below it becomes an island, with nothing joining it to the core.
    //
    // Identity is the thing both sides already agree on: `identity()` is what
    // the topology keys devices by, and `identitiesOfNode` is its inverse.
    // A name two rows share is two devices' name: `keptIdentities`.
    const keep = keptIdentities(picked, rows);
    const page = activePage(useStore.getState().doc);
    const compared = compare(page);
    if (!compared) return;

    // Nothing is written yet. The crawl's changes are listed for
    // review — additions and updates ticked, removals and moves not — and
    // only what is accepted is applied, as one undo step. What reaches the
    // review is `reviewable`'s decision.
    const changes = reviewable(compared.changes, page, compared.topo, keep, listedIdentities(rows));
    setReview({ changes, ticked: new Set(changes.filter((c) => c.accept).map((c) => c.id)), dangling: compared.topo.danglingLinks });
  };

  const applyReview = () => {
    if (!review || !meta) return;
    const accepted = review.changes.filter((c) => review.ticked.has(c.id));
    const { added, tidied } = useStore.getState().applyCrawlChanges(accepted);
    for (const node of added) {
      const address = (node.data as DeviceNodeData).addresses?.[0]?.address;
      // Ticking the row was the decision: everything placed with an
      // address arrives monitored, not just what was logged into.
      if (address) useStore.getState().upsertProbe(newProbe('node', node.id, meta.id, address, 'Discovered'));
    }
    const count = (kind: string) => accepted.filter((c) => c.kind === kind).length;
    const parts = [`Applied ${accepted.length} of ${t('plural.change', { count: review.changes.length })}:`,
      `${count('added')} added, ${count('changed')} updated, ${count('moved')} moved, ${count('removed')} removed.`];
    if (review.dangling) parts.push(`${review.dangling} link ends were not on the diagram.`);
    // What earlier draws left on the page went in the same undo step.
    const folded = foldedMessage(tidied);
    if (folded) parts.push(folded);
    useStore.getState().setStatusMessage(parts.join(' '));
    // What was added is selected and brought into view: it is placed below
    // everything already on the page, which on a page that has a diagram is
    // off the screen.
    useStore.getState().showAdded(added.map((n) => n.id));
    setReview(null);
    setAllVisible(false);
    // The report above the review now tells of a result that was applied.
    if (accepted.length > 0) setAppliedFrom(result);
  };

  if (!isDesktop) {
    return (
      <EmptyState icon="find" title={t('empty.discover.desktopTitle')} line={t('empty.discover.desktopLine')} desktopOnly />
    );
  }

  // The form as a profile, and a profile back into the form.
  const currentProfile = (name: string): CrawlProfile => ({
    id: uid(), name, seed, subnets, maxHops, preference, port, transport,
    credentialId: credentialId ?? null, snmp: snmpOpen ? snmpRowsShape(snmpRows) : null, details, reverseDns,
    concurrency, perHostTimeoutSecs: perHost, retries, secondFactor, hopThrough, followAnywhere,
    // What the remembered scan keeps and a profile did not: the Scan
    // boxes, the kinds to log in to, the engine, the older SSH tick and the
    // collector's pacing.
    sweep: scannedOf(subnets, sweep), loginKinds: [...loginClasses], engine, forbidOlderSsh,
    sessionRetries, loginGapSecs: loginGap, jumpGapSecs: jumpGap, commandPauseMs: commandPause,
  });
  const applyProfile = (raw: CrawlProfile) => {
    const p = readProfile(raw);
    if (!p) return;
    // A profile is another scan chosen for the form. A run held from
    // Collect again is let go of first, so that the profile lands on the
    // project's own form, and what it leaves alone is the project's.
    if (againScope) { letGoOfHeld(); setAgainNote(null); }
    setSeed(p.seed);
    setSubnets(p.subnets);
    setMaxHops(p.maxHops);
    setPreference(p.preference);
    setPort(p.port);
    setPortsGiven((n) => n + 1);
    setTransport(p.transport);
    setCredentialId(p.credentialId);
    const rows = p.snmp ? restoreSnmpRows(p.snmp) : [];
    setSnmpRows(rows.length ? rows : [blankSnmpRow()]);
    setSnmpOpen(rows.length > 0);
    setDetails(p.details);
    setReverseDns(p.reverseDns);
    setConcurrency(p.concurrency);
    setPerHost(p.perHostTimeoutSecs);
    setRetries(p.retries);
    setSecondFactor(p.secondFactor);
    setHopThrough(p.hopThrough);
    setFollowAnywhere(p.followAnywhere);
    // A profile saved before it held these has none of them: each control
    // is then left as it is.
    if (p.sweep) setSweep(p.sweep);
    const kinds = p.loginKinds;
    if (kinds) setLoginClasses(LOGIN_CHOICES.map((c) => c.value).filter((k) => kinds.includes(k)));
    if (p.engine) setEngine(p.engine);
    if (p.forbidOlderSsh !== undefined) setForbidOlderSsh(p.forbidOlderSsh);
    if (p.sessionRetries !== undefined) setSessionRetries(p.sessionRetries);
    if (p.loginGapSecs !== undefined) setLoginGap(p.loginGapSecs);
    if (p.jumpGapSecs !== undefined) setJumpGap(p.jumpGapSecs);
    if (p.commandPauseMs !== undefined) setCommandPause(p.commandPauseMs);
    setPlan(null);
    useStore.getState().setStatusMessage(`Loaded the ${p.name} profile. Passwords are not part of a profile.`);
  };

  return (
    <div className="cv-discover is-barred">
      <div className="cv-discover-scroll">
      {offeredRun && (
        <p className="cv-discover-last-run" data-region="discover-last-run" data-run={offeredRun.id}>
          {offeredRunLine(offeredRun)}{' '}
          <button type="button" className="cv-btn cv-btn-small" data-action="open-last-run" disabled={openingLast}
            title={t('discover.lastRunOpenTitle')} onClick={openLastRun}>
            {t(openingLast ? 'discover.lastRunOpening' : 'discover.lastRunOpen')}
          </button>
        </p>
      )}
      <CrawlProfiles disabled={running} current={currentProfile} apply={applyProfile} />

      {/* Four decisions, in order. Everything else has a default and
          is one disclosure away under Advanced. */}
      {/* 1 — where to start: the seeds, how far to go, and what to log in to. */}
      <section className="cv-step" data-step="seeds" aria-labelledby="cv-step-seeds">
        <h4 className="cv-step-head" id="cv-step-seeds"><b>1</b> {t('discover.step.seeds')}</h4>
      <div className="cv-discover-form">
        {/* One seed or several — addresses, hostnames, ranges — or a CSV. */}
        <label className="cv-field">
          <span>Seed devices</span>
          <input className="cv-input" value={seed} spellCheck={false} disabled={running}
            placeholder="10.1.1.1, core-sw1, 10.1.2.0/24"
            title={t('discover.seedTitle')}
            onChange={(e) => setSeed(e.target.value)} />
        </label>
        <label className="cv-btn cv-btn-small cv-seed-csv" aria-disabled={running}>
          From CSV…
          <input type="file" accept=".csv,text/csv" hidden disabled={running}
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = '';
              if (!file) return;
              void file.text().then((text) => {
                const found = seedsFromCsv(text);
                setSeed((s) => [...new Set([...s.split(/[\s,;]+/).filter(Boolean), ...found])].join(', '));
                useStore.getState().setStatusMessage(
                  found.length ? `Read ${t('plural.seed', { count: found.length })} from ${file.name}.` : `Nothing in ${file.name} looked like an address or a hostname.`,
                );
              });
            }} />
        </label>
        {/* The project already knows its subnets and which of its
            devices a crawl can walk from. Offered, never applied on its own —
            a scan reaches out to real equipment and stays something the
            user starts. */}
        <button type="button" className="cv-btn cv-btn-small cv-fill-from-project" disabled={running}
          title={t('discover.fillTitle')}
          onClick={() => {
            // Only the project's private ranges go into the limits: a
            // public one there is leave to log in to whatever answers in
            // it. Those are named in the status line instead, and one
            // typed by hand stays.
            // What it says afterwards counts what went in, not what the
            // project holds: pressed again it adds nothing and says so.
            const found = discoverySuggestions(useStore.getState().doc);
            const filled = filledFrom(seed, subnets, found);
            if (filled.seed !== seed) setSeed(filled.seed);
            if (filled.added.subnets) setSubnets(filled.subnets);
            useStore.getState().setStatusMessage(fillSummary(found, subnets, filled.added));
          }}>
          {t('discover.fill')}
        </button>
      </div>
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow">
          <span>Hops</span>
          <select className="cv-input" value={maxHops} disabled={running}
            onChange={(e) => setMaxHops(Number(e.target.value))}>
            {/* Eight was short for a real estate — a campus core to a
                branch access switch is readily a dozen, and the crawler has
                always accepted up to the 32 the backend clamps to. The
                dropdown was the only thing stopping it. */}
            {offering([1, 2, 3, 4, 6, 8, 12, 16, 24, 32], maxHops).map((h) => <option key={h} value={h}>{h}</option>)}
          </select>
        </label>
        {/* Where the run stops: the addresses still waiting are listed
            after it, ready to be the next run's seeds. */}
        <label className="cv-field cv-field-narrow" title={t('discover.maxDevicesHelp')}>
          <span>{t('discover.maxDevices')}</span>
          <select className="cv-input" value={maxDevices} disabled={running} data-field="discover-max-devices"
            onChange={(e) => setMaxDevices(Number(e.target.value))}>
            {offering(DEVICE_LIMITS, maxDevices).map((n) => <option key={n} value={n}>{n.toLocaleString()}</option>)}
          </select>
        </label>
        {/* The classic crawler's alone: the collector is not sent it, so
            with the collector chosen it is off and says whose it is. */}
        <label className="cv-field cv-field-narrow" title={collectorChosen ? t('discover.probeAddressClassicOnly') : undefined}>
          <span>
            {t('discover.probeAddress')}
            {collectorChosen && <span className="cv-engine-tag" data-engine-tag="classic">{t('discover.tag.classic')}</span>}
          </span>
          <select className="cv-input" value={preference} disabled={running || collectorChosen} data-field="discover-probe-address"
            onChange={(e) => setPreference(e.target.value as typeof preference)}>
            <option value="loopback">Loopback</option>
            <option value="management">Management</option>
            <option value="first">First found</option>
          </select>
        </label>
      </div>
      <SubnetList label="Stay inside these subnets" subnets={subnets} onChange={setSubnets}
        disabled={running} placeholder="10.1.0.0/16" scanned={sweep} onScannedChange={setSweep}
        noteFor={(subnet) => publicRangeNote(subnet, engine)} />
      {/* Off, the subnets are a boundary: a neighbour outside them is drawn
          and never dialled, so a survey of one site stays on that site. On,
          the chips below are the only gate and the crawl maps the estate. */}
      <label className="cv-check cv-follow-anywhere" data-region="follow-anywhere" title={t('discover.followAnywhereHelp')}>
        <input type="checkbox" checked={followAnywhere} disabled={running} onChange={(e) => setFollowAnywhere(e.target.checked)} />
        {t('discover.followAnywhere')}
      </label>
      <span className="cv-help" data-region="follow-anywhere-note">
        {followAnywhere
          ? 'Neighbours of the kinds ticked below are followed wherever they are; the subnets above only add public ranges.'
          : subnets.length
            ? 'Nothing outside the subnets above is logged in to. A neighbour outside is drawn from what its neighbour said and left alone.'
            : 'No subnets listed, so only the addresses you start from are logged in to; their neighbours are drawn. List a subnet to follow them inside it, or tick this to follow them everywhere.'}
      </span>

      {/* Chosen before the run, because a connection attempt to a phone or a
          camera is what sets off an intrusion alert, and by then it has
          happened. Everything discovered is drawn either way — this decides
          only what gets logged into. */}
      <div className="cv-login-classes">
        <span className="cv-subnets-label">Log in to</span>
        <div className="cv-class-chips">
          {LOGIN_CHOICES.map(({ value, label }) => {
            const on = loginClasses.includes(value);
            return (
              <button
                key={value}
                type="button"
                className={`cv-chip${on ? ' is-on' : ''}`}
                disabled={running}
                aria-pressed={on}
                onClick={() =>
                  setLoginClasses((prev) =>
                    prev.includes(value) ? prev.filter((c) => c !== value) : [...prev, value],
                  )
                }
              >
                {label}
              </button>
            );
          })}
        </div>
        <span className="cv-help">
          {t('crawl.loginKindsHint')}
        </span>
      </div>

      </section>

      {/* 2 — how to log in: the login, the port and the transport, a second
          login, the rules, SNMP, and the API side the collector reads. */}
      <section className="cv-step" data-step="logins" aria-labelledby="cv-step-logins">
        <h4 className="cv-step-head" id="cv-step-logins"><b>2</b> {t('discover.step.logins')}</h4>
      <div className="cv-discover-form">
        <CredentialPicker kind="ssh" triesAll disabled={running} chosen={credentialId} onChoose={setCredentialId}
          remember typed={{ username, secret: password, secondSecret: enablePassword }}>
          <label className="cv-field cv-field-narrow">
            <span>Username</span>
            <input className="cv-input" value={username} autoComplete="off" disabled={running}
              onChange={(e) => setUsername(e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>Password</span>
            <input className="cv-input" type="password" value={password} autoComplete="off"
              disabled={running} onChange={(e) => setPassword(e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>Enable</span>
            <input className="cv-input" type="password" value={enablePassword} autoComplete="off"
              disabled={running} onChange={(e) => setEnablePassword(e.target.value)} />
          </label>
        </CredentialPicker>
        <label className="cv-field cv-field-narrow">
          <span>Port</span>
          <PortInput value={port} revision={portsGiven} disabled={running} onChange={setPort} onValid={setPortOk} />
        </label>
      </div>
      {!portOk && <p className="cv-help" data-hint="port-problem">{t('discover.portProblem')}</p>}
      {/* Telnet is never chosen for anyone. It puts every credential and every
          byte of output on the wire in clear text, which is not a flaw in the
          implementation — it is what the protocol is — so the run has to ask
          for it and the form says what it costs. */}
      <label className="cv-field cv-field-narrow cv-transport">
        <span>Reach devices over</span>
        <select
          className="cv-input"
          value={transport}
          disabled={running}
          onChange={(e) => setTransport(e.target.value as typeof transport)}
        >
          <option value="ssh">SSH only</option>
          <option value="sshThenTelnet" disabled={telnetOff}>SSH, then telnet if nothing answers</option>
          <option value="telnet" disabled={telnetOff}>Telnet only</option>
        </select>
        <ManagedNote policyKey="telnet" />
      </label>
      {transport !== 'ssh' && (
        <p className="cv-help cv-transport-warning">{t('discover.telnetWarning')}</p>
      )}

      {/* Hop from one device to the next instead of connecting to
          every one straight from this machine. */}
      <label className="cv-check" title="Log in to the seed, then ssh from its own prompt to the next device, and on down the chain — the way an engineer reaches a switch only the core can see">
        <input type="checkbox" checked={hopThrough} disabled={running} onChange={(e) => setHopThrough(e.target.checked)} />
        Reach each device by hopping through the one that found it
      </label>
      {hopThrough && (
        <p className="cv-help" data-region="hop-note">
          Corelens logs in to the seed, then runs that device's own <code>ssh</code> to the next
          device it found, and on down the chain — every CDP or LLDP neighbour of a kind you
          chose above. It never connects straight from this machine except to a seed, and never
          writes to a device it passes through. If a hop cannot be made, that one device is
          reached directly instead. Both engines hop.
        </p>
      )}

      {legacyOffered && (
        <label className="cv-field" data-region="legacy-ssh">
          <span>{t('discover.legacySsh')}</span>
          <input
            className="cv-input"
            value={legacySsh}
            disabled={running}
            placeholder={t('discover.legacySshPlaceholder')}
            onChange={(e) => setLegacySsh(e.target.value)}
          />
          <span className="cv-help">{t('discover.legacySshHelp')}</span>
        </label>
      )}
      {legacyOffered && (
        <label className="cv-check" data-region="forbid-older-ssh" title={t('discover.forbidOlderSshTitle')}>
          <input type="checkbox" checked={forbidOlderSsh} disabled={running} onChange={(e) => setForbidOlderSsh(e.target.checked)} />
          {t('discover.forbidOlderSsh')}
        </label>
      )}

      {jumpOffered && (
        <div data-region="jump-server">
          <label className="cv-check">
            <input type="checkbox" checked={jumpOn} disabled={running} onChange={(e) => setJumpOn(e.target.checked)} />
            {t('discover.jumpServerUse')}
          </label>
          {jumpOn && (
            <>
              <div className="cv-discover-form">
                <label className="cv-field">
                  <span>{t('discover.jumpServerHost')}</span>
                  <input
                    className="cv-input"
                    value={jumpHost}
                    disabled={running}
                    placeholder={t('discover.jumpServerHostPlaceholder')}
                    onChange={(e) => setJumpHost(e.target.value)}
                  />
                </label>
                <label className="cv-field cv-field-narrow">
                  <span>{t('discover.jumpServerPort')}</span>
                  <PortInput value={jumpPort} revision={portsGiven} disabled={running} onChange={setJumpPort} onValid={setJumpPortOk} />
                </label>
                <label className="cv-field">
                  <span>{t('discover.jumpServerLogin')}</span>
                  <SavedCredentialSelect
                    kind="ssh"
                    label={t('discover.jumpServerLogin')}
                    value={jumpCredentialId}
                    disabled={running}
                    onChange={setJumpCredentialId}
                  />
                </label>
              </div>
              <label className="cv-field">
                <span>{t('discover.jumpServerReach')}</span>
                <input
                  className="cv-input"
                  value={jumpReach}
                  disabled={running}
                  placeholder={t('discover.jumpServerReachPlaceholder')}
                  onChange={(e) => setJumpReach(e.target.value)}
                />
              </label>
              <p className="cv-help">{t('discover.jumpServerHelp')}</p>
              {!jumpPortOk && <p className="cv-help" data-hint="jump-port-problem">{t('discover.portProblem')}</p>}
              {jumpIncomplete && (
                <p className="cv-help" data-hint="jump-incomplete">{t('discover.jumpServerIncomplete')}</p>
              )}
              {jumpCredentialId && jumpCredentialId === credentialId && (
                <p className="cv-help" data-hint="jump-same-login">{t('discover.jumpServerSameLogin')}</p>
              )}
            </>
          )}
        </div>
      )}

      {/* Two logins, because one estate rarely has one. Sites migrate between
          TACACS realms and appliances keep a local account of their own. */}
      <details
        className="cv-backup-creds"
        open={backupOpen}
        onToggle={(e) => setBackupOpen((e.currentTarget as HTMLDetailsElement).open)}
      >
        <summary>Second login, if the first is refused</summary>
        <div className="cv-discover-form">
          <label className="cv-field cv-field-narrow">
            <span>Username</span>
            <input className="cv-input" value={backupUsername} autoComplete="off" disabled={running}
              onChange={(e) => setBackupUsername(e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>Password</span>
            <input className="cv-input" type="password" value={backupPassword} autoComplete="off"
              disabled={running} onChange={(e) => setBackupPassword(e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>Enable</span>
            <input className="cv-input" type="password" value={backupEnable} autoComplete="off"
              disabled={running} onChange={(e) => setBackupEnable(e.target.value)} />
          </label>
        </div>
        <span className="cv-help">
          Used only where the first login is rejected. A timeout or a refused connection is not
          retried — a second password will not help, and on a locking account policy it would do
          harm.
        </span>
      </details>

      <div className="cv-discover-form">
        <label className="cv-check cv-check-inline" title={collectorChosen ? t('discover.pushCollector') : undefined}>
          {/* Both engines log in one device at a time when ticked; the note
              says how many approvals one device can ask the collector for. */}
          <input type="checkbox" checked={secondFactor} disabled={running}
            onChange={(e) => setSecondFactor(e.target.checked)} />
          These devices use Duo or another push factor — log in one at a time
          {collectorChosen && secondFactor && <span className="cv-help" data-region="push-note"> {t('discover.pushCollector')}</span>}
        </label>
      </div>
      <CredentialRules disabled={running} />

      <details className="cv-snmp" open={snmpOpen}
        onToggle={(e) => setSnmpOpen((e.target as HTMLDetailsElement).open)}>
        <summary>Also try SNMP for devices that refuse SSH</summary>
        {snmpRows.map((row, i) => {
          const set = (patch: Partial<SnmpRow>) =>
            setSnmpRows((prev) => prev.map((r, j) => (j === i ? { ...r, ...patch } : r)));
          return (
            <div className="cv-discover-form cv-snmp-row" key={row.key}>
              {/* The vault already holds SNMP credentials; nothing offered
                  them here, so a community string or a v3 passphrase had to
                  be retyped for every run. */}
              <CredentialPicker kind="snmp" disabled={running} chosen={row.credentialId}
                onChoose={(id) => set({ credentialId: id })} remember
                typed={{
                  username: row.version === 'v3' ? row.user : 'v2c',
                  secret: row.version === 'v3' ? row.authPass : row.community,
                  secondSecret: row.version === 'v3' ? row.privPass : undefined,
                }}>
                <span className="cv-help cv-snmp-typed">Typed below. Save it and the next scan starts with it.</span>
              </CredentialPicker>
              {row.credentialId === null && (
                <>
                  <label className="cv-field cv-field-narrow">
                    <span>Version</span>
                    <select className="cv-input" value={row.version} disabled={running}
                      onChange={(e) => set({ version: e.target.value as 'v2c' | 'v3' })}>
                      <option value="v2c">v2c</option>
                      <option value="v3">v3</option>
                    </select>
                  </label>
                  {row.version === 'v2c' ? (
                    <label className="cv-field">
                      <span>Community (read-only)</span>
                      <input className="cv-input" type="password" value={row.community}
                        autoComplete="off" disabled={running}
                        onChange={(e) => set({ community: e.target.value })} />
                    </label>
                  ) : (
                    <>
                      <label className="cv-field cv-field-narrow">
                        <span>User</span>
                        <input className="cv-input" value={row.user} autoComplete="off"
                          disabled={running} onChange={(e) => set({ user: e.target.value })} />
                      </label>
                      <label className="cv-field cv-field-narrow">
                        <span>Auth</span>
                        <select className="cv-input" value={row.auth} disabled={running}
                          onChange={(e) => set({ auth: e.target.value })}>
                          <option value="sha">sha</option>
                          <option value="md5">md5</option>
                          <option value="sha256">sha256</option>
                          <option value="sha512">sha512</option>
                        </select>
                      </label>
                      <label className="cv-field cv-field-narrow">
                        <span>Auth password</span>
                        <input className="cv-input" type="password" value={row.authPass}
                          autoComplete="off" disabled={running}
                          onChange={(e) => set({ authPass: e.target.value })} />
                      </label>
                      <label className="cv-field cv-field-narrow">
                        <span>Privacy</span>
                        <select className="cv-input" value={row.priv} disabled={running}
                          onChange={(e) => set({ priv: e.target.value })}>
                          <option value="">none</option>
                          <option value="aes">aes</option>
                          <option value="aes 192">aes 192</option>
                          <option value="aes 256">aes 256</option>
                          <option value="des">des</option>
                        </select>
                      </label>
                      <label className="cv-field cv-field-narrow">
                        <span>Privacy password</span>
                        <input className="cv-input" type="password" value={row.privPass}
                          autoComplete="off" disabled={running}
                          onChange={(e) => set({ privPass: e.target.value })} />
                      </label>
                    </>
                  )}
                </>
              )}
              {snmpRows.length > 1 && (
                <button type="button" className="cv-btn cv-btn-small" disabled={running}
                  aria-label={`Remove SNMP credential ${i + 1}`}
                  onClick={() => setSnmpRows((prev) => prev.filter((_, j) => j !== i))}>
                  Remove
                </button>
              )}
            </div>
          );
        })}
        <div className="cv-discover-form">
          <button type="button" className="cv-btn cv-btn-small" disabled={running}
            onClick={() => setSnmpRows((prev) => [...prev, blankSnmpRow()])}>
            Add another SNMP credential
          </button>
          <span className="cv-help">
            Each is tried in turn until one answers. v2c and v3 can be mixed.
          </span>
        </div>
        <p className="cv-help">
          Used only where SSH is refused. A device that answers is named and classified, but
          cannot report its neighbours, so it appears without links.
        </p>
      </details>

      <div className="cv-discover-form">
        {engine === 'collector' && (
          <label className="cv-field">
            <span>{t('collect.apiCredential')}</span>
            <SavedCredentialSelect kind="api" label={t('collect.apiCredential')} value={apiCredentialId} onChange={setApiCredentialId} />
          </label>
        )}
      </div>
      </section>

      {/* 3 — what to read and keep: how hard to push, what else to ask each
          device, and the diagnostic. */}
      <section className="cv-step" data-step="options" aria-labelledby="cv-step-options">
        <h4 className="cv-step-head" id="cv-step-options"><b>3</b> {t('discover.step.options')}</h4>
      {/* What cannot apply to the collector says so, beside the controls, rather than going dim and silent. */}
      {collectorChosen && <p className="cv-help" data-region="options-classic-note">{t('discover.optionsClassicOnly')}</p>}
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow" title="How many devices to work on at the same time. A push factor still logs in one at a time.">
          <span>At once</span>
          <select className="cv-input" value={concurrency} disabled={running} data-field="discover-at-once"
            onChange={(e) => setConcurrency(Number(e.target.value))}>
            {[1, 2, 4, 8, 16, 32].map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>
        <label className="cv-field cv-field-narrow" title={t('discover.giveUpTitle')}>
          <span>Give up after</span>
          <select className="cv-input" value={perHost} disabled={running}
            onChange={(e) => setPerHost(Number(e.target.value))}>
            {[[60, '1 min'], [120, '2 min'], [300, '5 min'], [600, '10 min']].map(([v, l]) => <option key={v} value={v}>{l}</option>)}
          </select>
        </label>
        <label className="cv-field cv-field-narrow" title={t('discover.retriesTitle')}>
          <span>Retries</span>
          <select className="cv-input" value={retries} disabled={running}
            onChange={(e) => setRetries(Number(e.target.value))}>
            {[0, 1, 2, 3].map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>
      </div>
      <fieldset className="cv-crawl-details" disabled={running || collectorChosen}>
        <legend>Also read from each device</legend>
        {collectorChosen && <span className="cv-engine-tag" data-engine-tag="classic">{t('discover.tag.classic')}</span>}
        {([
          ['vlans', 'Ports and VLANs', 'show interfaces status, show vlan brief, show interfaces trunk'],
          ['spanningTree', 'Spanning tree', 'show spanning-tree'],
          ['routes', 'Routing table', 'show ip route, show ipv6 route'],
          // Two more read-only commands, off until asked for. Their
          // parsers were built from vendor documentation and have met no
          // hardware, so the tooltip says so rather than leaving
          // somebody to find out from an empty result.
          ['vrfs', 'Per-VRF routing tables', 'show vrf, then show ip route vrf <name>. Not yet tested against a device with VRFs.'],
          ['overlay', 'VXLAN and EVPN', 'show nve vni, show nve peers, show bgp l2vpn evpn. Not yet tested against a fabric.'],
        ] as const).map(([key, label, commands]) => (
          <label key={key} className="cv-check cv-check-inline" title={commands}>
            <input type="checkbox" checked={details[key]}
              onChange={(e) => setDetails((d) => ({ ...d, [key]: e.target.checked }))} />
            {label}
          </label>
        ))}
        <label className="cv-check cv-check-inline" title="A PTR lookup for each address found, where nothing else named it">
          <input type="checkbox" checked={reverseDns} onChange={(e) => setReverseDns(e.target.checked)} />
          Names from reverse DNS
        </label>
      </fieldset>

      {/* One tick, one folder. The debug log — every command, login
          and decision, with timings, and which reply file each command went
          to; never a password, a community or any device output —
          beside the replies themselves, redacted. It is the
          diagnostic to send with a report. */}
      <label className="cv-check cv-check-inline cv-support-capture" title={t('crawl.diagnostic.title')}>
        <input
          type="checkbox"
          checked={debugLog && supportCapture}
          disabled={running}
          onChange={(e) => {
            setDebugLog(e.target.checked);
            setSupportCapture(e.target.checked);
          }}
        />
        {t('crawl.diagnostic.tick')}
      </label>
      {(supportResult || debugLogPath) && (() => {
        // The folder holding both, where both were kept; the log's own
        // folder otherwise.
        const folder = supportResult ? supportResult.folder.replace(/[\\/]replies[\\/]?$/, '') : (debugLogPath ?? '').replace(/[\\/][^\\/]*$/, '');
        return (
          <div className="cv-failure-log cv-support-result">
            <span className="cv-help">
              {supportResult?.repliesOnly
                ? t('crawl.diagnostic.repliesKept', { count: supportResult.files })
                : supportResult
                  ? t('crawl.diagnostic.written', { count: supportResult.files })
                  : t('crawl.diagnostic.logOnly')}
              {supportResult?.problem ? ` — ${supportResult.problem}` : ''}
            </span>
            <code className="cv-failure-log-path">{folder}</code>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => void dockOwnerWindow().navigator.clipboard.writeText(folder)}>
              {t('crawl.support.copyPath')}
            </button>
            <ShowInFolder path={folder} className="cv-btn cv-btn-small" />
          </div>
        );
      })()}

      </section>

      {/* 4 — Advanced, folded: which engine, a dry run, walks saved
          elsewhere, the collector's own options and captured output read
          in, and the runs it made: the timeline, the plan preview, the
          command log and the topology it built, which was the Collect
          tab. */}
      <details className="cv-step cv-discover-advanced" data-step="advanced" open={advanced}
        onToggle={(e) => setAdvanced((e.currentTarget as HTMLDetailsElement).open)}>
        <summary className="cv-step-head"><b>4</b> {t('discover.step.advanced')}</summary>
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow" title={t('discover.engineHelp')}>
          <span>{t('discover.engine')}</span>
          <select className="cv-input" data-field="discover-engine" value={engine} disabled={running}
            onChange={(e) => setEngine(e.target.value as 'collector' | 'classic')}>
            <option value="collector">{t('discover.engineCollector')}</option>
            <option value="classic">{t('discover.engineClassic')}</option>
          </select>
        </label>
        {!running && (
          <button type="button" className="cv-btn" data-region="dry-run" disabled={!seed.trim()}
            title="Show what this run would do, without sending anything to the network"
            onClick={() => {
              void ipc.listCredentials().catch(() => []).then((saved) => {
                const label = (id: string) => saved.find((c) => c.id === id)?.label ?? 'a credential no longer saved';
                const runLogin = credentialId ? `${label(credentialId)} (chosen above)` : username ? `${username} (typed above)` : 'no login given';
                const snmp = snmpForRun();
                // The collector's logins after the run's own, as it is sent
                // them: the project's default and other logins, then every
                // other SSH login the project keeps, then the second login typed.
                const defaults = useStore.getState().doc.credentialDefaults;
                const ssh = loginsInTurn(saved, credentialId).inTurn;
                // Left out with the vault locked, as the run leaves them.
                const others = vaultUse.leftOut > 0 ? [] : [...new Set([defaults?.ssh, ...(defaults?.sshMore ?? []), ...ssh.map((c) => c.id)])]
                  .filter((id): id is string => !!id && id !== credentialId && ssh.some((c) => c.id === id));
                const moreLogins = [
                  ...others.map(label),
                  ...(backupUsername.trim() ? [`${backupUsername.trim()} (second login typed above)`] : []),
                ];
                setPlan(dryRun({
                  seed, subnets, followAnywhere, maxHops, maxDevices, port, details, reverseDns, concurrency,
                  perHostTimeoutSecs: perHost, retries, secondFactor, transport,
                  bindings: vaultUse.leftOut > 0 ? [] : bindingsFor(useStore.getState().doc),
                  keptLeftOut: vaultUse.leftOut,
                  vaultWaits: vaultUse.waits,
                  snmpCount: snmp.typed.length + snmp.savedIds.length,
                  engine,
                  moreLogins,
                  hopThrough,
                  snmpSaved: snmpSavedIds.length > 0,
                }, label, runLogin));
              });
            }}>
            Dry run
          </button>
        )}
        {!running && (
          <label className="cv-btn" title="Files saved from snmpwalk on another machine, one device each — with MIB names, -On, or no MIBs">
            Open SNMP walks…
            <input type="file" multiple accept=".txt,.walk,.snmpwalk,text/plain" hidden aria-label="Open SNMP walk files"
              onChange={(e) => {
                const files = [...(e.target.files ?? [])];
                e.target.value = '';
                if (files.length) void readWalks(files);
              }} />
          </label>
        )}
      </div>
      {/* What only the collector reads of a run: the platform and role
          given rather than recognised, light commands only, the FMC that
          manages the FTDs, and asking again what was refused last time. */}
      <fieldset className="cv-collector-options" data-region="collector-options" disabled={running}>
        <legend>
          {t('discover.collectorOptions')}
          {!collectorChosen && <span className="cv-engine-tag" data-engine-tag="collector">{t('discover.tag.collector')}</span>}
        </legend>
        <div className="cv-discover-form">
          <label className="cv-field cv-field-narrow">
            <span>{t('collect.osHint')}</span>
            <select className="cv-input" data-field="discover-os-hint" value={osHint} onChange={(e) => setOsHint(e.target.value)}>
              <option value="">{t('collect.osHintAny')}</option>
              {OFFERED_PLATFORMS.map((p) => <option key={p} value={p}>{platformName(p)}</option>)}
            </select>
          </label>
          <label className="cv-field cv-field-narrow">
            <span>{t('collect.role')}</span>
            <select className="cv-input" data-field="discover-role" value={role} onChange={(e) => setRole(e.target.value)}>
              <option value="">{t('collect.roleAuto')}</option>
              {ROLES.map((r) => <option key={r} value={r}>{roleName(r)}</option>)}
            </select>
          </label>
          <label className="cv-field cv-field-narrow">
            <span>{t('collect.fmcHost')}</span>
            <input className="cv-input cv-mono" data-field="discover-fmc-host" value={fmcHost} spellCheck={false} placeholder="192.0.2.5" onChange={(e) => setFmcHost(e.target.value)} />
          </label>
          <label className="cv-check"><input type="checkbox" data-field="discover-light-only" checked={lightOnly} onChange={(e) => setLightOnly(e.target.checked)} /> {t('collect.lightOnly')}</label>
          <label className="cv-check" title={t('collect.askAgainHint')}><input type="checkbox" data-field="discover-ask-again" checked={askAgain} onChange={(e) => setAskAgain(e.target.checked)} /> {t('collect.askAgain')}</label>
        </div>
      </fieldset>
      {/* Output captured elsewhere, one folder a device, read through the
          collector's parsers into a run of its own. Nothing is contacted. */}
      <div className="cv-discover-form" data-region="import-captures">
        <label className="cv-field">
          <span>{t('collect.importFolder')}</span>
          <span className="cv-picked-folder">
            <input className="cv-input cv-mono" data-field="import-captures-folder" value={importFolder} spellCheck={false} onChange={(e) => setImportFolder(e.target.value)} />
            <button type="button" className="cv-btn cv-btn-small" data-action="import-captures-browse" disabled={running || collecting}
              onClick={() => {
                void ipc.pickFolder(t('collect.importChoose'), importFolder.trim() || undefined)
                  .then((picked) => { if (picked) setImportFolder(picked); })
                  .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
              }}>
              {t('collect.importBrowse')}
            </button>
          </span>
          <span className="cv-field-hint">{t('collect.importHint')}</span>
        </label>
        <button type="button" className="cv-btn" data-action="import-captures" disabled={running || collecting || !importFolder.trim()} onClick={importCaptures}>{t('collect.import')}</button>
      </div>
      <DeviceWait disabled={running} />
      {/* The collector's retries and pacing: for large networks whose
          devices time out or throttle logins. They govern every run of the
          collector started here, and are kept with the project; the
          classic crawler keeps its own pace. */}
      <fieldset className="cv-crawl-details" data-region="collector-pace" disabled={running}>
        <legend>
          {t('discover.pace.legend')}
          {!collectorChosen && <span className="cv-engine-tag" data-engine-tag="collector">{t('discover.tag.collector')}</span>}
        </legend>
        <div className="cv-discover-form">
          <label className="cv-field cv-field-narrow" title={t('discover.pace.sessionRetriesTitle')}>
            <span>{t('discover.pace.sessionRetries')}</span>
            <select className="cv-input" value={sessionRetries} data-field="pace-session-retries"
              onChange={(e) => setSessionRetries(Number(e.target.value))}>
              {PACE_CHOICES.sessionRetries.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
          </label>
          <label className="cv-field cv-field-narrow" title={t('discover.pace.loginGapTitle')}>
            <span>{t('discover.pace.loginGap')}</span>
            <select className="cv-input" value={loginGap} data-field="pace-login-gap"
              onChange={(e) => setLoginGap(Number(e.target.value))}>
              {PACE_CHOICES.loginGapSecs.map((n) => <option key={n} value={n}>{n ? t('discover.pace.seconds', { count: n }) : t('discover.pace.none')}</option>)}
            </select>
          </label>
          <label className="cv-field cv-field-narrow" title={t('discover.pace.jumpGapTitle')}>
            <span>{t('discover.pace.jumpGap')}</span>
            <select className="cv-input" value={jumpGap} data-field="pace-jump-gap"
              onChange={(e) => setJumpGap(Number(e.target.value))}>
              {PACE_CHOICES.jumpGapSecs.map((n) => <option key={n} value={n}>{n ? t('discover.pace.seconds', { count: n }) : t('discover.pace.none')}</option>)}
            </select>
          </label>
          <label className="cv-field cv-field-narrow" title={t('discover.pace.commandPauseTitle')}>
            <span>{t('discover.pace.commandPause')}</span>
            <select className="cv-input" value={commandPause} data-field="pace-command-pause"
              onChange={(e) => setCommandPause(Number(e.target.value))}>
              {PACE_CHOICES.commandPauseMs.map((n) => <option key={n} value={n}>{n ? t('discover.pace.milliseconds', { count: n }) : t('discover.pace.none')}</option>)}
            </select>
          </label>
        </div>
        <p className="cv-help" data-hint="collector-pace">{t('discover.pace.help')}</p>
      </fieldset>
      {/* What each engine reads of this form: kept true when a control
          changes engine, beside the controls above and the tags on them. */}
      <div className="cv-engine-note" data-region="discover-engine-note">
        <div className="cv-engine-uses">
          <div data-engine-list="both">
            <h5>{t('discover.uses.both')}</h5>
            <ul>
              <li>{t('discover.uses.login')}</li>
              <li>{t('discover.uses.rules')}</li>
              <li>{t('discover.uses.telnet')}</li>
              <li>{t('discover.uses.classes')}</li>
              <li>{t('discover.uses.limits')}</li>
              <li>{t('discover.uses.scan')}</li>
              <li>{t('discover.uses.hop')}</li>
              <li>{t('discover.uses.diagnostic')}</li>
              <li>{t('discover.uses.push')}</li>
              <li>{t('discover.uses.pace')}</li>
              <li>{t('discover.uses.deviceWait')}</li>
              <li>{t('discover.uses.seedRanges')}</li>
              <li>{t('discover.uses.dryRun')}</li>
            </ul>
          </div>
          <div data-engine-list="collector" aria-current={collectorChosen ? 'true' : undefined}>
            <h5>{t('discover.uses.collector')}</h5>
            <ul>
              <li>{t('discover.uses.api')}</li>
              <li>{t('discover.uses.snmpSaved')}</li>
              <li>{t('discover.uses.legacySsh')}</li>
              <li>{t('discover.uses.planPreview')}</li>
              <li>{t('discover.uses.collectorPace')}</li>
              <li>{t('discover.uses.collectorOptions')}</li>
              <li>{t('discover.uses.importCaptures')}</li>
            </ul>
          </div>
          <div data-engine-list="classic" aria-current={collectorChosen ? undefined : 'true'}>
            <h5>{t('discover.uses.classic')}</h5>
            <ul>
              <li>{t('discover.uses.snmpTyped')}</li>
              <li>{t('discover.uses.probeAddress')}</li>
              <li>{t('discover.uses.alsoRead')}</li>
            </ul>
          </div>
        </div>
        <p className="cv-engine-uses-foot">{t('discover.uses.why')}</p>
      </div>
        {advanced && <CollectionPanel busy={running || collecting} onCollectAgain={collectAgain} againNote={againNote} setAgainNote={setAgainNote} onAddSeeds={addSeeds} />}
      </details>

      {/* A run collected again, held for the next Discover: what it repeats,
          and the public ranges it would be let into, kept or left out. */}
      {againScope && (
        <p className="cv-help" data-hint="collect-again-pending">
          {t('collect.again.pending', { run: againScope.run })}
        </p>
      )}
      {againScope && againPublic.length > 0 && (
        <p className="cv-help" data-hint="collect-again-public">
          {t('collect.again.public', { count: againPublic.length, ranges: againPublic.join(', '), run: againScope.run })}{' '}
          {heldScope && leavesALimit(heldScope) && (
            <button type="button" className="cv-btn cv-btn-small" data-action="again-leave-public" onClick={leavePublicOut}>{t('collect.again.leavePublic', { count: againPublic.length })}</button>
          )}
        </p>
      )}

      {pushMessage && (
        <p className="cv-discover-push" role="status">
          {pushMessage}
        </p>
      )}

      {plan && <DryRunPanel plan={plan} onClose={() => setPlan(null)}
        onPreview={plan.collector && !running ? () => { setPlan(null); void start(true); } : undefined}
        previewDisabled={!formLogin || !portsOk || ready.vaultLocked} />}
      {discoverDevices ? <DiscoverDeviceList list={discoverDevices} reveal={discoverRun?.runId === discoverDevices.runId} /> : table.size > 0 && <LiveCrawlTable table={table} />}
      {/* Where what a run found begins: a press that opens a result comes here. */}
      <div ref={resultRef} tabIndex={-1} className="cv-discover-result" data-region="discover-result" />
      {/* Nothing read, nothing to judge: a preview of a plan, a run nothing answered. */}
      {result && result.devices.length > 0 && <CrawlFindingsList result={result} />}

      <p className="cv-discover-status">
        {problem ? <span className="cv-discover-problem">{problem}</span>
          : status ?? 'Typed credentials are used for this run and then forgotten. Save puts them in the encrypted vault and remembers which one this project uses, so the next scan does not ask again; Replace types a new password over one, and Wipe takes it out of the vault altogether.'}
      </p>

      {rows.length > 0 && (
        <>
          <div className="cv-discover-filter">
            <span className="cv-filter-label">Show</span>
            {counts.map(([c, n]) => (
              <button key={c} type="button"
                className={`cv-chip ${classes.includes(c) ? 'is-on' : ''}`}
                onClick={() => toggleClass(c)}>
                {CLASS_LABEL[c]} <b>{n}</b>
              </button>
            ))}
            <input className="cv-input cv-filter-search" placeholder="Name, address or platform"
              value={search} onChange={(e) => setSearch(e.target.value)} />
          </div>

          {result && <ChangeReport result={result} changesFor={changesFor} applied={appliedFrom === result} />}

          {review && (
            <ReconcileReview
              review={review}
              onToggle={(id) => setReview((r) => (r ? { ...r, ticked: withTicks(r.ticked, [id], !r.ticked.has(id)) } : r))}
              onSet={(ids, on) => setReview((r) => (r ? { ...r, ticked: withTicks(r.ticked, ids, on) } : r))}
              onApply={applyReview}
              onCancel={() => setReview(null)}
            />
          )}

          <div className="cv-discover-actions">
            <button type="button" className="cv-btn cv-btn-small" onClick={() => setAllVisible(true)}>
              {t('crawl.selectEverything', { count: roleTotals.everything })}
            </button>
            <button
              type="button"
              className="cv-btn cv-btn-small"
              onClick={setVisibleByRole}
              disabled={roleTotals.infrastructure === 0}
              title={t('crawl.infraTitle')}
            >
              {t('crawl.selectInfra', { count: roleTotals.infrastructure })}
            </button>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => setAllVisible(false)}>
              Select none
            </button>
            <button type="button" className="cv-btn cv-btn-small cv-btn-start"
              onClick={build} disabled={!picked.length}>
              Add {picked.length}
              {addAttached && chosenAttached.length > 0 ? ` + ${chosenAttached.length}` : ''} to diagram
            </button>
            <button type="button" className="cv-btn cv-btn-small" onClick={backUp}
              disabled={!backupable.length}
              title={
                backupable.length < picked.length
                  ? 'Only devices Corelens logged into can be backed up'
                  : undefined
              }>
              Back up {backupable.length}
            </button>
            <span className="cv-help">
              {[t('crawl.results.shown', { shown: visible.length, count: rows.length }), ...(failures.length > 0 ? [t('crawl.results.notRead', { count: failures.length })] : [])].join(' · ')}
            </span>
          </div>

          <CrawlResultsTable rows={visible} onToggle={toggleRow} />
        </>
      )}

      {running && liveFailed > 0 && (
        <p className="cv-help cv-discover-live-failed">
          {t('plural.device', { count: liveFailed })} could not be reached so far
        </p>
      )}

      {result && attachedTotal > 0 && (
        <details className="cv-attached" open={showAttached}
          onToggle={(e) => setShowAttached((e.currentTarget as HTMLDetailsElement).open)}>
          <summary>
            {t('plural.moreDeviceWas', { count: attachedTotal })} seen on
            switch ports without announcing anything
          </summary>

          <p className="cv-help">
            These speak no discovery protocol — printers, cameras, workstations. A switch knows
            they are there because it learned their address on a port. Nothing here is drawn
            unless you ask: a flat network can hold hundreds, and all of them at once would bury
            the topology.
          </p>

          <div className="cv-discover-form">
            <label className="cv-field cv-field-narrow">
              <span>Made by</span>
              <input className="cv-input" list="cv-makers" value={attachedVendor}
                placeholder="any" onChange={(e) => setAttachedVendor(e.target.value)} />
              <datalist id="cv-makers">
                {makers.map((m) => (
                  <option key={m.vendor} value={m.vendor}>{`${m.vendor} (${m.count})`}</option>
                ))}
              </datalist>
            </label>
            <label className="cv-field cv-field-narrow">
              <span>In subnet</span>
              <input className="cv-input" value={attachedSubnet} placeholder="any"
                onChange={(e) => setAttachedSubnet(e.target.value)} />
            </label>
            <label className="cv-field cv-field-narrow">
              <span>On port</span>
              <input className="cv-input" value={attachedPort} placeholder="any"
                onChange={(e) => setAttachedPort(e.target.value)} />
            </label>
          </div>

          <label className="cv-check cv-check-inline">
            <input type="checkbox" checked={singlePortOnly}
              onChange={(e) => setSinglePortOnly(e.target.checked)} />
            {t('crawl.attached.singlePortOnly')}
          </label>
          <p className="cv-help">
            A port carrying several addresses leads to another switch. Ticked, only what is on a
            port of its own is drawn. Unticked, a crowded port is drawn as the switch it must be
            — see below. {t('crawl.attached.singlePortOnlyNotPorts')}
          </p>

          <label className="cv-check" data-field="add-attached">
            <input type="checkbox" checked={addAttached} onChange={(e) => setAddAttached(e.target.checked)} />
            {t('discover.addAttached')}
          </label>

          <p className="cv-help">
            <strong>{chosenAttached.length}</strong> of {attachedTotal} match.{' '}
            {addAttached ? t('discover.attachedAdded') : t('discover.attachedNotAdded')}
            {/* And one place each. A device learned by three switches
                is drawn under the one that sees it on the quietest port. */}
          </p>

          {/* The rows the counts above are counting. Nothing is drawn
              from here; it is what the crawl learned about each silent device,
              so it can be read before it is on the diagram. */}
          {chosenAttached.length > 0 && (
            <div className="cv-table-scroll cv-attached-list">
              <table className="cv-table cv-compare-table">
                <thead>
                  <tr>
                    {([
                      ['address', t('crawl.attached.address')],
                      ['mac', t('crawl.attached.mac')],
                      ['vendor', t('crawl.attached.maker')],
                      ['hostname', t('crawl.attached.name')],
                      ['subnet', t('crawl.attached.subnet')],
                      ['host', t('crawl.attached.switch')],
                      ['port', t('crawl.attached.port')],
                      ['vlan', t('crawl.attached.vlan')],
                    ] as const).map(([key, label]) => (
                      <th key={key}>
                        <button type="button" className="cv-th-sort" aria-sort={attachedSort.key === key ? (attachedSort.dir === 1 ? 'ascending' : 'descending') : undefined}
                          onClick={() => setAttachedSort((s) => ({ key, dir: s.key === key ? (s.dir === 1 ? -1 : 1) : 1 }))}>
                          {label}{attachedSort.key === key ? <ChromeIcon name={attachedSort.dir === 1 ? 'chevron-up' : 'chevron-down'} size={11} /> : null}
                        </button>
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {sortedAttached.map((r) => (
                    <tr key={`${r.host}|${r.port}|${r.mac}`}>
                      <td className="cv-mono">{r.address}</td>
                      <td className="cv-mono">{r.mac}</td>
                      <td>{r.vendor}</td>
                      <td>{r.hostname}</td>
                      <td className="cv-mono">{r.subnet}</td>
                      <td>{r.host}</td>
                      <td className="cv-mono">{r.port}</td>
                      <td className="cv-mono">{r.vlan}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          {inferred.length > 0 && (
            <p className="cv-help cv-inferred-note">
              <strong>{inferred.length}</strong>{' '}
              {t('plural.portHas', { count: inferred.length })} several devices behind them and
              nothing on them answered LLDP or CDP, so each will be drawn as an unmanaged switch
              with its devices hanging off it:{' '}
              {inferred
                .slice(0, 4)
                .map((i) => `${i.host} ${i.port} (${i.macs.length})`)
                .join(', ')}
              {inferred.length > 4 ? ', …' : ''}. What they are was not discovered; that they are
              there was.
            </p>
          )}
        </details>
      )}

      {!running && leftOut && leftOut.notFollowed.length > 0 && (
        // Open by itself when the device limit is what ended the run: that
        // is news, where a neighbour beyond the hops is the form at work.
        <details className={`cv-discover-failures${notVisited(leftOut).onlyHosts ? ' is-note' : ''}`} data-region="discover-left-out" open={leftOut.deviceLimit !== null ? true : undefined}>
          <summary>{notVisited(leftOut).title}</summary>
          {leftOutLine(leftOut) && <LimitLine line={leftOutLine(leftOut) ?? ''} addresses={limitAddresses(leftOut)}
            onAdd={addSeeds} />}
          <p className="cv-help">{t('discover.notVisitedHelp')}</p>
          {leftOutGroups(leftOut).map((group) => (
            <div className="cv-failure-group" key={group.reason}>
              <h5>
                {group.reason} <span className="cv-muted">({group.addresses.length})</span>
              </h5>
              <ul>
                {group.addresses.slice(0, LEFT_OUT_SHOWN).map((address) => (
                  <li key={address}><code>{address}</code></li>
                ))}
                {group.addresses.length > LEFT_OUT_SHOWN && <li className="cv-muted">{t('discover.notVisitedMore', { count: group.addresses.length - LEFT_OUT_SHOWN })}</li>}
              </ul>
            </div>
          ))}
        </details>
      )}

      {/* What the run's tables named and nothing followed; ticked ones join the seeds. */}
      {!running && <UnreachedList place="review" left={leftOut} onAdd={addSeeds} />}

      {/* The devices that failed, by why; their addresses can be made the
          seeds of the next run, or copied. */}
      {!running && <FailedDevices failures={failures} onUseAsSeeds={seedFromFailed} />}
      </div>

      {/* The run bar, at the foot of the panel wherever the panel is: how the
          run goes or went, what Discover waits for, and Discover or Stop. It
          is beside what scrolls, not within it. */}
      <div className="cv-discover-run">
        <div className="cv-discover-run-said">
          {/* A run's progress is one line, so the bar keeps its height while
              a run goes; how it ended, what went wrong and what is wanted
              are read whole. */}
          <span className={`cv-discover-run-summary${running ? '' : ' is-whole'}`} title={bar.line}>{bar.line}</span>
          {!running && againScope && (
            <span className="cv-discover-run-needs" data-hint="again-held">
              {t('collect.again.held', { run: againScope.run })}{' '}
              <button type="button" className="cv-btn cv-btn-small" data-action="again-forget" onClick={() => { letGoOfHeld(); setAgainNote(null); }}>{t('collect.again.forget')}</button>
            </span>
          )}
          {bar.needs && <span className="cv-discover-run-needs" data-hint="run-needs" title={bar.needs}>{bar.needs}</span>}
          {bar.note && <span className="cv-discover-run-needs" data-hint="run-kept-left-out" title={bar.note}>{bar.note}</span>}
        </div>
        {running ? (
          <button type="button" className="cv-btn cv-btn-stop" disabled={stopping} onClick={() => (discoverRun ? stopDiscoverRun() : void ipc.cancelCrawl())}>
            {t(stopping ? 'discover.stopping' : 'discover.stop')}
          </button>
        ) : (
          <button type="button" className="cv-btn cv-btn-start" data-region="crawl-start" onClick={() => void start()}
            disabled={!canDiscover(ready)}>
            {t('discover.run')}
          </button>
        )}
      </div>
    </div>
  );
}

/**
 * Saved credentials to try first on a subnet or a vendor's devices.
 * Kept with the project — they are ids into this machine's vault, not secrets —
 * and sent with every crawl alongside each device's own.
 */
function CredentialRules({ disabled }: { disabled: boolean }) {
  const rules = useStore((s) => s.doc.credentialRules) ?? [];
  const setRules = useStore((s) => s.setCredentialRules);
  const patch = (id: string, change: Partial<CredentialRule>) =>
    setRules(rules.map((r) => (r.id === id ? { ...r, ...change } : r)));
  return (
    <details className="cv-cred-rules" open={rules.length > 0 || undefined}>
      <summary>Saved credentials by subnet or vendor{rules.length ? ` (${rules.length})` : ''}</summary>
      <p className="cv-help">
        Tried before the login above on the devices they match — a device's own (in its inspector) first, then the
        narrowest subnet, then the vendor.
      </p>
      {rules.map((r) => {
        const problem = ruleProblem(r);
        return (
          <div key={r.id} className="cv-discover-form cv-cred-rule">
            <select className="cv-input" aria-label="Match by" value={r.scope} disabled={disabled}
              onChange={(e) => patch(r.id, { scope: e.target.value as CredentialRule['scope'] })}>
              <option value="subnet">Subnet</option>
              <option value="vendor">Vendor or platform</option>
            </select>
            <input className="cv-input" aria-label="Subnet or vendor" value={r.value} disabled={disabled} spellCheck={false}
              placeholder={r.scope === 'subnet' ? '192.0.2.0/24' : 'FortiSwitch'}
              aria-invalid={Boolean(problem && r.value)}
              onChange={(e) => patch(r.id, { value: e.target.value })} />
            <SavedCredentialSelect label="Saved credential for this rule" value={r.credentialId || undefined} disabled={disabled}
              onChange={(id) => patch(r.id, { credentialId: id ?? '' })} />
            <button type="button" className="cv-layer-remove" aria-label="Remove this rule" disabled={disabled}
              onClick={() => setRules(rules.filter((x) => x.id !== r.id))}>×</button>
            {problem && r.value && <span className="cv-help cv-cred-rule-problem">{problem}</span>}
          </div>
        );
      })}
      <button type="button" className="cv-btn cv-btn-small" disabled={disabled}
        onClick={() => setRules([...rules, { id: uid(), scope: 'subnet', value: '', credentialId: '' }])}>
        Add a rule
      </button>
    </details>
  );
}

/**
 * The line that says the device limit ended the run, with the addresses it
 * left waiting made the next run's seeds, or copied, in one press. Nothing
 * is sent from here; the person still presses Discover.
 */
function LimitLine({ line, addresses, onAdd }: { line: string; addresses: string[]; onAdd: (addresses: string[]) => SeedsAdded }) {
  // What the last press came to, for as long as the list is the one it was said of.
  const of = addresses.join('\n');
  const [said, setSaid] = useState<{ of: string; text: string } | null>(null);
  const note = said?.of === of ? said.text : null;
  const copy = () => {
    void dockOwnerWindow()
      .navigator.clipboard.writeText(of)
      .then(() => setSaid({ of, text: t('discover.failed.copied', { count: addresses.length }) }))
      .catch(() => setSaid({ of, text: t('discover.failed.notCopied') }));
  };
  return (
    <p className="cv-help" data-hint="discover-limit-line">
      <strong>{line}</strong>
      {addresses.length > 0 && (
        <span className="cv-failed-actions">
          <button type="button" className="cv-btn cv-btn-small" data-action="limit-as-seeds"
            onClick={() => {
              const got = onAdd(addresses);
              const text = t('unreached.added', { count: got.added, button: t('discover.run') });
              setSaid({ of, text: got.leftOut > 0 ? `${text} ${t('discover.seedsLeftOut', { count: got.leftOut, most: SEEDS_MOST })}` : text });
            }}>
            {t('discover.limitAddSeeds', { count: addresses.length })}
          </button>
          <button type="button" className="cv-btn cv-btn-small" data-action="limit-copy" onClick={copy}>
            {t('discover.failed.copy')}
          </button>
        </span>
      )}
      {note && <span className="cv-help" role="status" data-hint="limit-note">{note}</span>}
    </p>
  );
}

/** One row per device, where it is in the crawl right now. Open while
 *  a run is going; a finished run's table stays until the next one starts. */
function LiveCrawlTable({ table }: { table: CrawlTable }) {
  const all = tableRows(table);
  const counts = stateCounts(table);
  // Filter as you type, literally, over what the row shows.
  const [filter, setFilter] = useState('');
  const q = filter.trim().toLowerCase();
  const rows = q
    ? all.filter((r) => [r.address, r.name ?? '', STATE_LABEL[r.state], r.detail ?? ''].some((v) => v.toLowerCase().includes(q)))
    : all;
  // One tab stop, arrows between rows.
  const tableRef = useRef<HTMLDivElement>(null);
  useRovingTabindex(tableRef, [rows.length]);
  return (
    <details className="cv-crawl-table" open>
      <summary>
        Devices this run{' '}
        <span className="cv-palette-count">
          {Object.entries(counts).map(([state, n]) => `${n} ${STATE_LABEL[state as keyof typeof STATE_LABEL].toLowerCase()}`).join(' · ')}
        </span>
      </summary>
      {all.length > 8 && (
        <input className="cv-input cv-list-filter" value={filter} aria-label={t('filter.rows')} placeholder={t('filter.rows')}
          onChange={(e) => setFilter(e.target.value)} />
      )}
      <div className="cv-table-scroll" ref={tableRef}>
        <table className="cv-table">
          <thead>
            <tr><th>Address</th><th>Name</th><th>Hops</th><th>State</th><th>Detail</th></tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.address} data-state={r.state}>
                <td className="cv-mono">{r.address}</td>
                <td>{r.name ?? ''}</td>
                <td>{r.hops ?? ''}</td>
                <td><span className={`cv-crawl-state is-${r.state}`}>{STATE_LABEL[r.state]}</span></td>
                <td className="cv-crawl-detail">{r.detail ?? ''}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </details>
  );
}

/** A crawl's plan, from its settings alone. Under the collector it offers
 *  the preview that logs in, apart from the dry run that sends nothing. */
function DryRunPanel({ plan, onClose, onPreview, previewDisabled }: {
  plan: DryRunPlan;
  onClose: () => void;
  onPreview?: () => void;
  previewDisabled?: boolean;
}) {
  // Pressed under Advanced, the result is drawn far below the button: it is
  // brought into sight, or the press seems to do nothing.
  const at = useRef<HTMLElement | null>(null);
  useEffect(() => {
    at.current?.scrollIntoView?.({ block: 'nearest' });
  }, [plan]);
  return (
    <section ref={at} className="cv-dry-run" aria-label="Dry run" data-engine={plan.collector ? 'collector' : 'classic'}>
      <header>
        <strong>Dry run</strong>
        <span className="cv-help">Nothing was sent: no ping, no DNS, no login.{plan.collector ? ` ${t('dryRun.collectorEngine')}` : ''}</span>
        <button type="button" className="cv-layer-remove" aria-label="Close the dry run" onClick={onClose}>×</button>
      </header>
      <h4>Seeds</h4>
      <ul>
        {plan.seeds.map((s) => (
          <li key={s.seed} data-kind={s.kind}>
            <span className="cv-mono">{s.seed}</span>{' — '}
            {s.kind === 'address' && (s.allowed ? <>would be dialled with {s.credentials.join(', then ')}</> : s.note ? <>{t('dryRun.collectorOutsideSeedWith', { note: s.note, logins: s.credentials.join(', then ') })}</> : <>outside the subnet limit — dialled anyway, because you named it; its neighbours are not followed</>)}
            {s.kind === 'range' && (s.swept
              ? <>{t('dryRun.collectorRangeSwept', { addresses: s.addresses, logins: s.credentials.join(', then ') })}{s.note ? `. ${s.note}` : ''}</>
              : <>{s.allowed} of {s.addresses} addresses inside the limit would be checked on the login port first, then dialled with {s.credentials.join(', then ')}</>)}
            {s.kind === 'hostname' && <>would be looked up in DNS when the run starts; which address it is is not known yet</>}
            {s.kind === 'invalid' && <span className="cv-dry-run-bad">{s.reason}</span>}
          </li>
        ))}
      </ul>
      <p className="cv-help" data-region="dry-run-logins-note">{plan.loginsNote}</p>
      <h4>Limits</h4>
      <ul>{plan.limits.map((l) => <li key={l}>{l}</li>)}</ul>
      <h4>Asked of each device</h4>
      {plan.commandsNote
        ? <p className="cv-help" data-region="dry-run-commands-note">{plan.commandsNote}</p>
        : <p className="cv-mono cv-dry-run-commands">{plan.commands.join(' · ')}</p>}
      {plan.unifiCommands && (
        <>
          <p className="cv-help">{t('dryRun.unifiCommands')}</p>
          <p className="cv-mono cv-dry-run-commands" data-region="dry-run-unifi-commands">{plan.unifiCommands.join(' · ')}</p>
        </>
      )}
      <p className="cv-help">{plan.snmp}. Neighbours found along the way are dialled within the same limits; who they are is only known once the run starts.</p>
      {onPreview && (
        <p className="cv-dry-run-preview">
          <button type="button" className="cv-btn cv-btn-small" data-region="preview-plan" disabled={previewDisabled}
            title={t('dryRun.previewPlanHint')} onClick={onPreview}>
            {t('dryRun.previewPlan')}
          </button>
          <span className="cv-help">{t('dryRun.previewPlanHint')}</span>
        </p>
      )}
    </section>
  );
}

/** Pick, save and remove named crawl settings. */
function CrawlProfiles({
  disabled,
  current,
  apply,
}: {
  disabled: boolean;
  current: (name: string) => CrawlProfile;
  apply: (p: CrawlProfile) => void;
}) {
  const profiles = useStore((s) => s.doc.crawlProfiles) ?? [];
  const save = useStore((s) => s.saveCrawlProfile);
  const remove = useStore((s) => s.deleteCrawlProfile);
  const [chosen, setChosen] = useState('');
  const [name, setName] = useState('');
  const [deleting, setDeleting] = useState(false);
  return (
    <div className="cv-crawl-profiles">
      <label className="cv-field cv-field-narrow">
        <span>Profile</span>
        <select className="cv-input" value={chosen} disabled={disabled || profiles.length === 0}
          onChange={(e) => {
            setChosen(e.target.value);
            setDeleting(false);
            const p = profiles.find((x) => x.id === e.target.value);
            if (p) {
              apply(p);
              setName(p.name);
            }
          }}>
          <option value="">{profiles.length ? 'Choose a saved profile' : 'No profiles yet'}</option>
          {profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
      </label>
      <input className="cv-input" aria-label="Profile name" placeholder="Name these settings" value={name} disabled={disabled}
        onChange={(e) => setName(e.target.value)} />
      <button type="button" className="cv-btn cv-btn-small" disabled={disabled || !name.trim()}
        title={t('crawl.profile.saveTitle')}
        onClick={() => {
          save(current(name.trim()));
          const saved = (useStore.getState().doc.crawlProfiles ?? []).find((p) => p.name.toLowerCase() === name.trim().toLowerCase());
          if (saved) setChosen(saved.id);
          useStore.getState().setStatusMessage(`Saved the ${name.trim()} profile.`);
        }}>
        Save profile
      </button>
      {chosen && !deleting && (
        <button type="button" className="cv-btn cv-btn-small" disabled={disabled} data-action="delete-profile"
          onClick={() => setDeleting(true)}>
          {t('crawl.profile.delete')}
        </button>
      )}
      {/* A profile goes only once its name has been pressed a second time. */}
      {chosen && deleting && (
        <>
          <button type="button" className="cv-btn cv-btn-small cv-btn-danger" disabled={disabled} data-action="confirm-delete-profile"
            onClick={() => {
              remove(chosen);
              setChosen('');
              setDeleting(false);
            }}>
            {t('crawl.profile.confirmDelete', { name: profiles.find((p) => p.id === chosen)?.name ?? name.trim() })}
          </button>
          <button type="button" className="cv-btn cv-btn-small" onClick={() => setDeleting(false)}>{t('crawl.profile.keep')}</button>
        </>
      )}
    </div>
  );
}

// A stable empty list: a selector that made a fresh `[]` on every render
// would never compare equal, and the panel would re-render until React
// stopped it — which is exactly what the crawling harness caught.
const NO_RULES: IntentRule[] = [];

/** What the crawl says is wrong, worst first. */
function CrawlFindingsList({ result }: { result: Pick<CrawlResult, 'devices' | 'firstSeenKeys'> & { cancelled?: boolean } }) {
  // What the devices and links are and say, and the rules: not the pages,
  // which are new with every click and drop on the canvas.
  const drawnNodes = useStore(monitoredNodes);
  const drawnEdges = useStore(monitoredEdges);
  const intentRules = useStore((s) => s.doc.intentRules) ?? NO_RULES;
  const projectId = useStore((s) => s.meta?.id);
  // The project's list of known devices; none kept, nothing is unknown.
  const [known, setKnown] = useState<KnownEntry[]>([]);
  // Read again when it is saved, so a finding never judges by a list since changed.
  useEffect(() => {
    let live = true;
    const read = () => {
      void ipc
        .getSettings()
        .then((s) => { if (live) setKnown(readKnownEndpoints(s.knownEndpoints)); })
        .catch(() => { if (live) setKnown([]); });
    };
    read();
    const stop = onKnownEndpointsSaved(read);
    return () => { live = false; stop(); };
  }, [projectId]);
  const findings = useMemo(() => {
    // Cables already drawn between devices, by the names a crawl knows them by.
    const drawn = drawnCables(drawnNodes.filter(standsForDevice), drawnEdges);
    // The user's own rules, judged against the same crawl.
    return [...crawlFindings(result, drawn, known), ...intentFindings(result.devices, intentRules)];
  }, [drawnNodes, drawnEdges, intentRules, result, known]);
  const unjudged = useMemo(() => intentUnjudged(result.devices, intentRules), [intentRules, result]);
  // Nothing flagged is a clean result only where everything was read.
  const judged = useMemo(() => howJudged(result), [result]);
  return (
    <>
      {findings.length > 0 ? null : judged.kind === 'whole' ? (
        <EmptyState icon="check" title={t('empty.findings.what')} line={t('empty.findings.why')} />
      ) : (
        <EmptyState icon="alert" title={t('empty.findings.partWhat')}
          line={judged.kind === 'part' ? t('empty.findings.partWhy', { count: judged.devices }) : t('empty.findings.stoppedWhy')} />
      )}
      {findings.length === 0 ? null : (
        <details className="cv-findings" open>
          <summary>
            Findings <span className="cv-palette-count">{findings.length}</span>
          </summary>
          <ul>
            {findings.map((f, i) => (
              <li key={i} className={`is-${f.severity}`} data-kind={f.kind}>
                <span className="cv-finding-kind">{FINDING_LABEL[f.kind]}</span> {f.message}{' '}
                <button type="button" className="cv-btn cv-btn-small cv-finding-open"
                  onClick={() => useStore.getState().openDrawer({ kind: 'finding', finding: f })}>
                  {t('drawer.openFinding')}
                </button>
              </li>
            ))}
          </ul>
        </details>
      )}
      {unjudged.length > 0 && (
        <p className="cv-help cv-intent-unjudged">
          {t('intent.unjudged', { count: unjudged.length })} {unjudged.map(ruleLabel).join('; ')}.
        </p>
      )}
      <IntentRulesEditor />
    </>
  );
}

/** The rules about how the estate is meant to be. Kept in the
 *  project; nothing ships pre-filled. */
function IntentRulesEditor() {
  const rules = useStore((s) => s.doc.intentRules) ?? NO_RULES;
  const setRules = useStore((s) => s.setIntentRules);
  const [kind, setKind] = useState<IntentKind>('trunkCarriesVlan');
  const [value, setValue] = useState('');
  const takes = INTENT_KINDS.find((k) => k.kind === kind)?.takes ?? null;
  const add = () => {
    const rule = newIntentRule(kind, value);
    if (!ruleComplete(rule)) return;
    setRules([...rules, rule]);
    setValue('');
  };
  return (
    <details className="cv-intent-rules">
      <summary>
        {t('intent.title')} <span className="cv-palette-count">{rules.length}</span>
      </summary>
      <p className="cv-help">{t('intent.help')}</p>
      {rules.length > 0 && (
        <ul className="cv-intent-list">
          {rules.map((r) => (
            <li key={r.id} data-kind={r.kind}>
              <span>{ruleLabel(r)}</span>
              <button type="button" className="cv-btn cv-btn-small" onClick={() => setRules(rules.filter((x) => x.id !== r.id))}>
                {t('intent.remove')}
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="cv-before-after-pick">
        <label className="cv-field cv-field-wide">
          <span>{t('intent.rule')}</span>
          <select className="cv-input" value={kind} onChange={(e) => setKind(e.target.value as IntentKind)}>
            {INTENT_KINDS.map((k) => <option key={k.kind} value={k.kind}>{k.label}</option>)}
          </select>
        </label>
        {takes && (
          <label className="cv-field cv-field-narrow">
            <span>{takes === 'vlan' ? t('intent.vlan') : takes === 'vlans' ? t('intent.vlans') : t('intent.days')}</span>
            <input className="cv-input cv-mono" value={value} onChange={(e) => setValue(e.target.value)} />
          </label>
        )}
        <button type="button" className="cv-btn cv-btn-small" onClick={add} disabled={!ruleComplete(newIntentRule(kind, value))}>
          {t('intent.add')}
        </button>
      </div>
    </details>
  );
}

const KIND_HEADING: Record<Exclude<ReviewKind, 'part'>, string> = {
  added: 'New',
  changed: 'Changed',
  moved: 'Moved — not applied unless ticked',
  removed: 'Not found this time — not removed unless ticked',
};

/**
 * Each change a crawl would make, to accept or reject.
 *
 * By kind, each kind counted with how many of it are ticked, and ticked or
 * unticked at once: a second crawl of a large page lists every moved device
 * unticked, and accepting them was one click a device. A long review has a
 * filter box; All and None then act on what the filter shows, and a change
 * it hides stays as it was ticked.
 */
function ReconcileReview({
  review,
  onToggle,
  onSet,
  onApply,
  onCancel,
}: {
  review: { changes: Change[]; ticked: Set<string> };
  onToggle: (id: string) => void;
  /** Ticks or unticks several changes at once. */
  onSet: (ids: string[], ticked: boolean) => void;
  onApply: () => void;
  onCancel: () => void;
}) {
  const [typed, setTyped] = useState('');
  // A box that is not shown filters nothing: what was typed into a long
  // review does not narrow the short one that follows it.
  const filterable = review.changes.length > REVIEW_FILTER_FROM;
  const query = filterable ? typed : '';
  const groups = useMemo(() => reviewGroups(review.changes, review.ticked, query), [review.changes, review.ticked, query]);
  const shown = groups.reduce((n, g) => n + g.shown.length, 0);
  const partCommon = review.changes.find((c) => c.partCommon)?.partCommon;
  return (
    <section className="cv-reconcile" aria-label="Review the crawl's changes">
      <header>
        <strong>Review the changes</strong>
        <span className="cv-help">Nothing has been changed yet. Untick anything you do not want.</span>
      </header>
      {review.changes.length === 0 && <p className="cv-help">The diagram already matches what the crawl found.</p>}
      {filterable && (
        <p className="cv-reconcile-filter">
          <input className="cv-input cv-list-filter" data-region="review-filter"
            placeholder={t('crawl.review.filter')} aria-label={t('crawl.review.filter')}
            value={typed} onChange={(e) => setTyped(e.target.value)} />
          {query.trim() !== '' && (
            <span className="cv-help" role="status" data-hint="review-filtered">
              {t('crawl.review.filtered', { shown, count: review.changes.length })}
            </span>
          )}
        </p>
      )}
      {partCommon && <p className="cv-help" data-hint="part-common">{partCommon}</p>}
      {groups.map((group) => {
        const ids = group.shown.map((c) => c.id);
        return (
          <div key={group.kind} className={`cv-reconcile-group is-${group.kind}`}>
            <div className="cv-reconcile-head">
              <h4>{group.kind === 'part' ? t('crawl.review.part') : KIND_HEADING[group.kind]}</h4>
              <span className="cv-muted" data-field="review-count">{t('crawl.review.count', { ticked: group.ticked, count: group.total })}</span>
              <button type="button" className="cv-btn cv-btn-small" data-action="review-all"
                title={t('crawl.review.allTitle')} disabled={ids.every((id) => review.ticked.has(id))}
                onClick={() => onSet(ids, true)}>
                {t('crawl.review.all')}
              </button>
              <button type="button" className="cv-btn cv-btn-small" data-action="review-none"
                title={t('crawl.review.noneTitle')} disabled={!ids.some((id) => review.ticked.has(id))}
                onClick={() => onSet(ids, false)}>
                {t('crawl.review.none')}
              </button>
            </div>
            <ul>
              {group.shown.map((c) => (
                <li key={c.id}>
                  <label className="cv-check">
                    <input type="checkbox" checked={review.ticked.has(c.id)} onChange={() => onToggle(c.id)} />
                    <span className="cv-reconcile-title">{c.title}</span>
                  </label>
                  {c.details.length > 0 && <span className="cv-reconcile-detail">{c.details.join(' · ')}</span>}
                </li>
              ))}
            </ul>
          </div>
        );
      })}
      <div className="cv-discover-actions">
        <button type="button" className="cv-btn cv-btn-small cv-btn-start" onClick={onApply} disabled={review.ticked.size === 0}>
          Apply {t('plural.change', { count: review.ticked.size })}
        </button>
        <button type="button" className="cv-btn cv-btn-small" onClick={onCancel}>Cancel</button>
      </div>
    </section>
  );
}
