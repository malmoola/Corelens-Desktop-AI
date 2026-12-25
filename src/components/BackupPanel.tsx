import { FolderSettings } from './FolderSettings';
import { Fragment, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  backupAwaiting, backupFailed, backupForm, backupGroupsEnded, backupLoginsRefused, backupMissing, backupNotes, backupProblem, backupProgress, backupPush, backupResults,
  backupRunning, backupSaved, backupStatus, backupStopped, launchGroup, loginsRefused, refusedCommands, retryTargets, savedFile, setBackupChoice,
  setBackupTransport, startCollection, stopBackup, stopCollection, telnetPortOf, watchBackupRuns, type BackupForm, type GroupProgress, type SavedLine,
} from '../lib/backupRun';
import { useKept } from '../lib/keptState';
import {
  REST_NAME,
  groupOf,
  moveGroup,
  newGroup,
  parseGroups,
  planGroups,
  serializeGroups,
  type CollectionGroup,
} from '../lib/collectionGroups';
import { diagramTargets, matchesTarget, targetKey, withHanded, type DrawnDevice, type HandedTarget } from '../lib/backupTargets';
import { placeText } from '../lib/devicePort';
import { PAGING_CHOICES, isPagingMode, parseCommandList, type PagingMode } from '../lib/showCommands';
import {
  newCommandSet,
  parseCommandSets,
  serializeCommandSets,
  type CommandSet,
} from '../lib/commandSets';

import { monitoredNodes } from '../state/chromeSelectors';
import { useStore } from '../state/store';
import {
  ipc,
  isDesktop,
  type BackupDevice,
  type CaptureHistoryRow,
  type BackupRunSummary,
  type ComparedDevice,
  type ComparedPart,
  type ConfigDiff,
} from '../lib/ipc';
import { limitHunks } from '../lib/configDiff';
import { beforeAfterHtml, beforeAfterMarkdown, beforeAfterModel, beforeAfterSummary, nothingShared } from '../lib/beforeAfterDoc';
import { saveExport, slug } from '../lib/exports';
import { ConfigDiffView } from './ConfigDiffView';
import { CaptureView } from './CaptureView';

const KIND_LABEL: Record<ComparedDevice['kind'], string> = {
  running: 'running config',
  startup: 'startup config',
  'show-commands': 'show commands',
};

const STEP_LABEL: Record<GroupProgress['state'], string> = {
  waiting: 'Waiting',
  running: 'Running',
  done: 'Done',
  notRun: 'Not run',
};

function partStatus(p: ComparedPart): string {
  switch (p.status) {
    case 'same':
      return 'no change';
    case 'changed':
      return `+${p.added} −${p.removed}`;
    case 'onlyBefore':
      return 'only in the before run';
    case 'onlyAfter':
      return 'only in the after run';
  }
}
import { BackupChecks } from './BackupChecks';
import { BackupSearch } from './BackupSearch';
import { BackupBaselines, type BaselineStart } from './BackupBaselines';
import { CredentialPicker, SavedCredentialSelect } from './CredentialPicker';
import { useVaultRefusal } from './VaultGate';

import { FILE_TOKENS, describeCapture, describeStamp, patternProblem, previewFileName } from '../lib/fileNames';
import {
  NEVER, closeLiveCompare, compareWithDevice, deviceFor, keepAnswer, liveCompare, runBefore, whyNot, whyNotText,
  type ListedDevice,
} from '../lib/liveCompare';
import { t, type MessageKey } from '../i18n';
import { EmptyState } from './EmptyState';
import { useRovingTabindex } from './useRovingTabindex';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';
import { ShowInFolder } from './ShowInFolder';
import { PortInput } from './PortInput';
import { isDevice } from '../lib/deviceKind';

/** What to take, as the project's settings keep it: `running,startup`, or
 *  `none` for show commands alone. */
function parseKinds(stored: string | undefined): BackupForm['kinds'] | null {
  if (!stored) return null;
  if (stored === 'none') return [];
  const out = stored.split(',').filter((k): k is 'running' | 'startup' => k === 'running' || k === 'startup');
  return out.length ? out : null;
}

/** How many changed lines of a diff are drawn before it asks to be shown whole. */
const DIFF_SHOWN = 200;

/** One file a run saved: its device, what it is and its file, its size,
 *  and what there is to say of it. A device's three files of one run read
 *  as three different lines. */
function SavedLineRow({ line }: { line: SavedLine }) {
  const file = savedFile(line);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  return (
    <p className="cv-help" data-region="backup-saved-line">
      {/* Defensive: a payload that arrives without a
          byte count must read as unknown, never throw. */}
      <span className="cv-reached">Saved</span> {line.name ?? 'device'} —{' '}
      {file && <><span className="cv-mono" data-field="saved-file">{describeCapture(file, timeFormat)}</span> — </>}
      {typeof line.bytes === 'number' ? `${line.bytes.toLocaleString()} bytes` : 'size unknown'}
      {line.unchanged && ' (unchanged since the last capture)'}
      {line.endsEarly && <span className="cv-backup-early" data-hint="ends-early"> {t('backup.savedEndsEarly')}</span>}
    </p>
  );
}

/** One setter a choice, as `useState` gave: each the same function at
 *  every draw, writing to the form kept while another tab is shown. */
const choice = <K extends keyof BackupForm>(key: K) =>
  (next: BackupForm[K] | ((prev: BackupForm[K]) => BackupForm[K])) => setBackupChoice(key, next);
const setSecondFactor = choice('secondFactor');
const setPort = choice('port');
const setCredentialId = choice('credentialId');
const setSnmpCredentialId = choice('snmpCredentialId');
const setKinds = choice('kinds');
const setShowOn = choice('showOn');
const setPauseBetween = choice('pauseBetween');
const setStopOnFailure = choice('stopOnFailure');
const setPicked = choice('picked');
const setHanded = choice('handed');

/**
 * Take configuration backups, and look at the ones already taken.
 *
 * Two halves that belong together: capturing is worth little without being able
 * to see what changed, and a pair of timestamped captures makes that nearly
 * free. Devices come from whatever is on the diagram, so the list is the
 * network you have actually drawn rather than a separate inventory to maintain.
 */
export function BackupPanel({
  fromCrawl = [],
  onConsumed,
}: {
  /** Devices handed over from a discovery run. Shown alongside the diagram's
   *  own, because a crawl finds things that are not drawn yet and backing them
   *  up should not require drawing them first. */
  fromCrawl?: HandedTarget[];
  onConsumed?: () => void;
} = {}) {
  // What every page's devices are and say: the same list while a click, a
  // drop or a move on the canvas changes none of that.
  const drawn = useStore(monitoredNodes);
  const meta = useStore((s) => s.meta);
  // The one detail of the project the lists below are made from. The
  // details as a whole are a new object after every save.
  const site = meta?.site ?? '';
  const settings = useStore((s) => s.settings);
  const { timeFormat } = settings;
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [enablePassword, setEnablePassword] = useState('');
  // Whether the port field holds a port; while it does not, no backup starts.
  const [portOk, setPortOk] = useState(true);
  // The ticks and the choices are kept while another tab is shown, and let
  // go of when the project is closed: the devices ticked, the saved login
  // (its id), the port, what to take. What is typed as a login above is the
  // panel's alone and goes with it.
  const [form] = useKept(backupForm);
  const { secondFactor, port, transport, credentialId, kinds, picked, handed, pauseBetween, stopOnFailure } = form;
  const telnetOff = !!useAdminPolicy()?.telnetOff;
  // Ask Cisco devices to send their configuration over SNMP to the
  // project's SFTP server. Off unless ticked, every time the panel is shown,
  // and never kept past it or written to disk: it is a write to the device,
  // small as it is, and the tick says so. The SNMP login chosen for it is
  // kept with the form's other choices.
  const [snmpCopy, setSnmpCopy] = useState(false);
  const { snmpCredentialId } = form;
  // Show commands filed beside the configurations. Off unless ticked. The
  // list, the paging choice and the tick itself are kept with the project,
  // as the configurations ticked are: what to take is how the person set
  // the form up for this estate, and only commands that read are ever sent.
  const { showOn } = form;
  const [showText, setShowText] = useState('');
  // The device's own tables go with a backup unless someone says not.
  const [tablesOn, setTablesOn] = useState(true);
  const [paging, setPaging] = useState<PagingMode>('auto');
  const [showRestored, setShowRestored] = useState(false);
  // Command sets written once and applied by role or tag.
  const [sets, setSets] = useState<CommandSet[]>([]);
  // How capture files are named. Blank is the default.
  const [filePattern, setFilePattern] = useState('');
  // Collect in ordered groups, stopping to look between them.
  const [groups, setGroups] = useState<CollectionGroup[]>([]);
  // What the run is doing and what it has done are kept apart from this
  // panel, which leaves the screen when another tab is shown while the run
  // goes on: the groups' progress, the wait between two of them, the
  // results, and the collection in flight itself.
  const [progress] = useKept(backupProgress);
  const [awaitingNext] = useKept(backupAwaiting);

  const [running] = useKept(backupRunning);
  /** Running, or paused between groups: either way the form is locked. */
  const busy = running || awaitingNext !== null;
  const [status] = useKept(backupStatus);
  const [pushMessage] = useKept(backupPush);
  const [problem, setProblem] = useKept(backupProblem);
  useVaultRefusal(problem, () => setProblem(null));
  const [saved] = useKept(backupSaved);
  const [failed] = useKept(backupFailed);
  const [notes] = useKept(backupNotes);
  const [refusedLogins] = useKept(backupLoginsRefused);
  const [groupsEnded] = useKept(backupGroupsEnded);
  const [stopped] = useKept(backupStopped);

  // Browsing what is already there.
  const [devices, setDevices] = useState<BackupDevice[]>([]);
  const [openDevice, setOpenDevice] = useState<string | null>(null);
  const [captures, setCaptures] = useState<CaptureHistoryRow[]>([]);
  // The device list, filtered as you type and walked with the arrows.
  const [deviceFilter, setDeviceFilter] = useState('');
  const backupListRef = useRef<HTMLUListElement>(null);
  useRovingTabindex(backupListRef, [devices.length, deviceFilter]);
  const [compare, setCompare] = useState<[string, string] | null>(null);
  // The capture whose button asked for the comparison of the two.
  const [compareOf, setCompareOf] = useState('');
  const [diff, setDiff] = useState<ConfigDiff | null>(null);
  // Whether every changed line of the diff is drawn, or the first of them.
  const [diffAll, setDiffAll] = useState(false);
  // One capture opened to be read.
  const [reading, setReading] = useState<{ device: string; file: string; text: string | null } | null>(null);
  // Two whole runs, before and after a change.
  const [runs, setRuns] = useState<BackupRunSummary[]>([]);
  const [beforeRun, setBeforeRun] = useState('');
  const [afterRun, setAfterRun] = useState('');
  const [comparison, setComparison] = useState<ComparedDevice[] | null>(null);
  const [comparing, setComparing] = useState(false);
  // The pair the comparison shown is of: the pickers may have moved since.
  const [comparedPair, setComparedPair] = useState<{ before: string; after: string } | null>(null);
  const [savingDoc, setSavingDoc] = useState(false);
  const [onlyChanged, setOnlyChanged] = useState(true);
  // One capture against its device now. The asking and its result are
  // kept apart from this panel: the device answers whichever tab is shown.
  const [live] = useKept(liveCompare);
  const [liveAll, setLiveAll] = useState(false);
  // An answer just asked for is brought into view whole, once when its
  // place is made and again when it has come; one that is there when the
  // panel is opened moves nothing.
  const answerRef = useRef<HTMLDivElement>(null);
  const bring = useRef(false);
  const answered = live.phase === 'done' || live.phase === 'failed' ? live.phase : reading ? reading.text !== null : diff !== null;
  useEffect(() => {
    const el = answerRef.current;
    if (!bring.current || !el) return;
    const room = el.closest('.cv-panel-body')?.clientHeight ?? window.innerHeight;
    el.scrollIntoView?.({ block: el.offsetHeight > room ? 'start' : 'nearest' });
    if (answered) bring.current = false;
  }, [answered, live.phase, reading, diff]);
  const liveJob = useStore((s) => s.jobs.find((j) => j.kind === 'compare-live'));
  const viewOnly = useStore((s) => s.viewOnly);
  // A backup handed to the golden configurations to start one from.
  const [baselineStart, setBaselineStart] = useState<BaselineStart | null>(null);
  const clearBaselineStart = useCallback(() => setBaselineStart(null), []);

  // Every page: a device's config doesn't care which page it is drawn on,
  // the same reasoning as the Monitored Objects table.
  const fromDiagram = useMemo(() => {
    // The page of each, read as the devices change: which two are drawn side
    // by side tells two boxes from one drawn twice.
    const pageOf = new Map(useStore.getState().doc.pages.flatMap((p) => p.nodes.map((n) => [n.id, p.id] as const)));
    return diagramTargets(
      drawn.filter(isDevice).map((n) => ({ ...(n.data as DrawnDevice), page: pageOf.get(n.id) })),
      sets,
      site,
    );
  }, [drawn, site, sets]);
  /** What can be backed up: the diagram's devices, plus anything a crawl just
   *  handed over, a device that is both once. */
  const targets = useMemo(() => withHanded(fromDiagram, handed, site).targets, [fromDiagram, handed, site]);

  // The ticked devices that are in the list: what a press will back up,
  // which is what the button counts.
  const chosenCount = useMemo(() => targets.filter((t) => picked.has(t.key)).length, [targets, picked]);
  // The list narrowed as a filter is typed over it. A device ticked and
  // then filtered out stays ticked; "Select what is shown" makes the ticks
  // exactly what the filter shows.
  const [targetFilter, setTargetFilter] = useState('');
  const shownTargets = useMemo(() => targets.filter((t) => matchesTarget(t, targetFilter)), [targets, targetFilter]);

  // The devices the last run failed on, as the list has them now: what
  // "Back up the N that failed" backs up. One the list no longer has goes
  // as it failed.
  const retry = useMemo(
    () =>
      retryTargets(failed, targets, (f) => ({
        key: targetKey(f),
        address: f.address,
        name: f.name,
        role: undefined as string | undefined,
        tags: [] as string[],
        commands: [] as string[],
        own: 0,
        setNames: [] as string[],
        site,
      })),
    [failed, targets, site],
  );
  // Devices read side by side finish in any order; shown by name, what
  // failed first and what was saved whole last.
  const results = useMemo(() => backupResults(saved, failed), [saved, failed]);
  // A show command the devices did not accept, counted with the results:
  // filed and marked in each capture, and said nowhere else.
  const refused = useMemo(() => refusedCommands(saved), [saved]);
  // Devices that refused the run's login and took another one.
  const otherLogin = useMemo(() => loginsRefused(refusedLogins), [refusedLogins]);
  const showResults = saved.length > 0 || failed.length > 0 || notes.length > 0;
  // Whether the lines saved whole are listed: by themselves while they are
  // few, and as the person last left them once the heading was pressed.
  const [savedOpen, setSavedOpen] = useState<boolean | null>(null);
  const savedListed = savedOpen ?? !results.folded;

  // The device whose captures are listed, for what answers after a press.
  const openRef = useRef<string | null>(null);
  // The newest run the pickers were last set for.
  const newestRun = useRef<string | null>(null);
  const refreshDevices = () => {
    void ipc
      .listBackupDevices()
      .then(setDevices)
      .catch(() => setDevices([]));
    // The open device's list is read again with the device list: a run
    // that ended added to it, and it went on showing the captures there
    // were before.
    const open = openRef.current;
    if (open) {
      void ipc
        .deviceCaptureHistory(open)
        .then((rows) => { if (openRef.current === open) setCaptures(rows); })
        .catch(() => {});
    }
    // The newest run is the natural "after" and the one before it the
    // "before". A choice already made is kept while it still exists and no
    // newer run has been taken; a new run moves both, as it moves the
    // newest of everything else on this tab.
    void ipc
      .listBackupRuns()
      .then((r) => {
        setRuns(r);
        const newest = r[0]?.stamp ?? '';
        const moved = newest !== newestRun.current;
        newestRun.current = newest;
        const has = (s: string) => r.some((x) => x.stamp === s);
        setAfterRun((prev) => (!moved && prev && has(prev) ? prev : newest));
        // The one it can be compared with, where the run just before it is
        // of other devices.
        setBeforeRun((prev) => (!moved && prev && has(prev) ? prev : r[0]?.previous ?? r[1]?.stamp ?? ''));
      })
      .catch(() => setRuns([]));
  };

  // As the panel is shown, and as each group of a run ends: what is on disk
  // has changed, whether or not the panel was on the screen for it.
  useEffect(refreshDevices, [groupsEnded]);

  // The global list comes back between sessions; it is the operator's own and
  // never a secret. Saved as it changes, once what was stored has been read.
  useEffect(() => {
    void ipc
      .getSettings()
      .then((st) => {
        if (st.backupShowCommands) setShowText(st.backupShowCommands);
        if (isPagingMode(st.backupPaging)) setPaging(st.backupPaging);
        if (st.backupTables === 'off') setTablesOn(false);
        const took = parseKinds(st.backupKinds);
        if (took) setKinds(took);
        if (st.backupShowOn === 'on') setShowOn(true);
        setSets(parseCommandSets(st.backupCommandSets));
        if (st.backupFilePattern) setFilePattern(st.backupFilePattern);
        setGroups(parseGroups(st.backupGroups));
      })
      .catch(() => {})
      .finally(() => setShowRestored(true));
  }, []);
  useEffect(() => {
    if (!showRestored) return;
    void ipc.setSetting('backupShowCommands', showText.trim() ? showText : null).catch(() => {});
    void ipc.setSetting('backupPaging', paging).catch(() => {});
    void ipc.setSetting('backupTables', tablesOn ? null : 'off').catch(() => {});
  }, [showRestored, showText, paging, tablesOn]);
  useEffect(() => {
    if (!showRestored) return;
    void ipc.setSetting('backupKinds', kinds.length ? kinds.join(',') : 'none').catch(() => {});
    void ipc.setSetting('backupShowOn', showOn ? 'on' : null).catch(() => {});
  }, [showRestored, kinds, showOn]);
  useEffect(() => {
    if (!showRestored) return;
    void ipc.setSetting('backupCommandSets', serializeCommandSets(sets)).catch(() => {});
  }, [showRestored, sets]);
  useEffect(() => {
    if (!showRestored) return;
    void ipc.setSetting('backupFilePattern', filePattern.trim() || null).catch(() => {});
  }, [showRestored, filePattern]);
  useEffect(() => {
    if (!showRestored) return;
    void ipc.setSetting('backupGroups', serializeGroups(groups)).catch(() => {});
  }, [showRestored, groups]);

  const editGroup = (id: string, patch: Partial<CollectionGroup>) =>
    setGroups((prev) => prev.map((g) => (g.id === id ? { ...g, ...patch } : g)));

  const patternIssue = patternProblem(filePattern);
  const sample = targets.find((t) => picked.has(t.key)) ?? targets[0];
  const preview = previewFileName(
    filePattern,
    sample ?? { name: 'device', address: '192.0.2.1', site: '' },
    '20260828-101530',
    showOn && !kinds.length ? 'show-commands' : kinds.includes('running') ? 'running-config' : 'startup-config',
  );

  const editSet = (id: string, patch: Partial<CommandSet>) =>
    setSets((prev) => prev.map((s) => (s.id === id ? { ...s, ...patch } : s)));

  const globalCommands = parseCommandList(showText);
  const anyShowCommand =
    showOn &&
    (globalCommands.length > 0 ||
      targets.some((t) => picked.has(t.key) && (t.commands?.length ?? 0) > 0));

  // Handed-over devices arrive already chosen — they were picked a moment ago
  // in the other tab, and asking again would be asking twice.
  useEffect(() => {
    if (!fromCrawl.length) return;
    // Kept here before the hand-over is acknowledged. The list of targets
    // was built from the prop, which acknowledging it empties: a device a
    // crawl found that is not drawn yet left the list at once, the button
    // went on reading "Back up 3" over nothing, and pressing it backed up
    // nothing and said nothing.
    setHanded(fromCrawl);
    setPicked(new Set(withHanded(fromDiagram, fromCrawl, site).keys));
    onConsumed?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fromCrawl]);

  useEffect(() => {
    watchBackupRuns();
  }, []);

  const start = (from: typeof targets = targets.filter((t) => picked.has(t.key))) => {
    // The timestamp is chosen once for the run, so every device in one backup
    // shares a filename and a set can be compared as a set — and every group
    // of an ordered collection shares it too, so the whole collection is one
    // run to before-and-after and to checks.
    const now = new Date();
    const p = (n: number) => String(n).padStart(2, '0');
    const stamp =
      `${now.getFullYear()}${p(now.getMonth() + 1)}${p(now.getDate())}` +
      `-${p(now.getHours())}${p(now.getMinutes())}${p(now.getSeconds())}`;
    // A device's own commands only travel when show commands are ticked, so
    // an ordinary backup never runs them by accident.
    const chosen = from.map((t) => ({ ...t, commands: showOn ? (t.commands ?? []) : [] }));
    const input = {
      kinds,
      secondFactor,
      port,
      transport,
      credentialId: credentialId ?? undefined,
      showCommands: showOn ? globalCommands : [],
      tables: tablesOn,
      paging,
      filePattern: filePattern.trim() || undefined,
      snmpCopy: snmpCopy && snmpCredentialId ? { credentialId: snmpCredentialId } : undefined,
    };
    const credentials = { username, password, enablePassword: enablePassword || undefined };
    const plan = planGroups(groups, chosen);
    startCollection({
      plan,
      pause: pauseBetween,
      stopOnFailure,
      send: (ts) => ipc.startBackup({ ...input, targets: ts }, credentials, stamp),
    });
  };

  /** The devices that failed, backed up again in one press: ticked in the
   *  list, so what ran is what the list shows, and started at once. */
  const retryFailed = () => {
    const unlisted = retry.filter((r) => !targets.some((t) => t.key === r.key));
    if (unlisted.length) setHanded((prev) => [...prev, ...unlisted.map((r) => ({ address: r.address, name: r.name }))]);
    setPicked(new Set(retry.map((r) => r.key)));
    start(retry);
  };

  const openCaptures = (device: string) => {
    openRef.current = device;
    setOpenDevice(device);
    setDiff(null);
    setCompare(null);
    setReading(null);
    void ipc
      .deviceCaptureHistory(device)
      .then((rows) => { if (openRef.current === device) setCaptures(rows); })
      .catch(() => { if (openRef.current === device) setCaptures([]); });
  };

  /** One capture read in the app, as the search's Open reads one. */
  const readOne = (device: string, file: string) => {
    bring.current = true;
    setDiff(null);
    setCompare(null);
    setReading({ device, file, text: null });
    void ipc
      .readCapture(device, file)
      .then((text) => setReading((r) => (r && r.device === device && r.file === file ? { ...r, text } : r)))
      .catch((e: unknown) => {
        setReading(null);
        setProblem(e instanceof Error ? e.message : String(e));
      });
  };

  const runDiff = (device: string, before: string, after: string, of: string) => {
    bring.current = true;
    setReading(null);
    setDiff(null);
    setCompareOf(of);
    setCompare([before, after]);
    setDiffAll(false);
    void ipc
      .diffCaptures(device, before, after)
      .then(setDiff)
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  /** Asks `device` for what capture `c` holds, the way a backup would log
   *  in to it now: the login, the port and the transport the form holds. */
  const compareLive = (c: CaptureHistoryRow, device: ListedDevice) => {
    if (!openDevice) return;
    bring.current = true;
    setDiff(null);
    setCompare(null);
    setReading(null);
    setLiveAll(false);
    void compareWithDevice(
      {
        device: openDevice,
        filename: c.file,
        address: device.address,
        site: device.site || undefined,
        credentialId: credentialId ?? undefined,
        // The device's own port, else the form's.
        port: (transport === 'telnet' ? undefined : device.sshPort) ?? port,
        ...(device.telnetPort ? { telnetPort: device.telnetPort } : {}),
        transport,
        paging,
        filePattern: filePattern.trim() || undefined,
      },
      { username, password, enablePassword: enablePassword || undefined },
    );
  };

  /** Keeps what the device answered as one more capture, and lists it. */
  const keepLive = () => {
    void keepAnswer().then((written) => {
      if (written) refreshDevices();
    });
  };

  const compareRuns = (before: string = beforeRun, after: string = afterRun) => {
    setProblem(null);
    setComparison(null);
    setComparing(true);
    const pair = { before, after };
    void ipc
      .compareBackupRuns(pair.before, pair.after)
      .then((c) => {
        setComparison(c);
        setComparedPair(pair);
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)))
      .finally(() => setComparing(false));
  };

  /** The comparison shown, saved as a document. It is asked for again,
   *  masked: a backup is filed with its secrets, and a document is made to
   *  be passed on. */
  const saveComparison = async (format: 'md' | 'html') => {
    if (!comparedPair) return;
    setProblem(null);
    setSavingDoc(true);
    try {
      const masked = await ipc.compareBackupRuns(comparedPair.before, comparedPair.after, true);
      const model = beforeAfterModel(masked, comparedPair, {
        subtitle: meta ? [meta.customer, meta.name, meta.site].filter(Boolean).join(' · ') : '',
        // Fixed on purpose, whatever the Times setting: a record read
        // elsewhere says UTC and means it.
        made: new Date().toISOString().slice(0, 19).replace('T', ' ') + ' UTC',
      });
      const name = `${slug(meta?.name ?? 'project')}-before-after-${comparedPair.before}-${comparedPair.after}.${format}`;
      const path = await saveExport(
        name,
        format === 'md' ? beforeAfterMarkdown(model) : beforeAfterHtml(model),
        format === 'md' ? 'text/markdown' : 'text/html',
        settings.exportFolder,
      );
      if (path) useStore.getState().setStatusMessage(t('backup.saved', { path }), path);
    } catch (e: unknown) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setSavingDoc(false);
    }
  };

  const toggleKind = (k: 'running' | 'startup') =>
    setKinds((prev) => (prev.includes(k) ? prev.filter((x) => x !== k) : [...prev, k]));

  if (!isDesktop) {
    return (
      <EmptyState icon="backup" title={t('empty.backups.desktopTitle')} line={t('empty.backups.desktopLine')} desktopOnly />
    );
  }

  // Asked for here, where the project is open and the choice can be
  // kept — the start screen has no project to keep it in.
  if (!settings.backupFolder) {
    return (
      <div className="cv-discover-empty">
        <p className="cv-help">{t('backup.needFolder')}</p>
        <FolderSettings />
      </div>
    );
  }

  const changed = diff ? diff.added + diff.removed : 0;
  const liveChanged = live.phase === 'done' ? live.result.diff.added + live.result.diff.removed : 0;
  // What a comparison with a device logs in with: the form's login, as a backup's.
  const liveForm = { login: Boolean(credentialId) || Boolean(username && password), viewOnly, running: live.phase === 'running' };
  // What was asked of a capture is shown under that capture: at the foot of
  // a list of twenty it was a screen away from the button that asked.
  const liveShown = <>
      {live.phase === 'running' && (
        <p className="cv-help" role="status" data-region="live-asking">
          {t('backup.live.asking', { address: live.address, capture: describeCapture(live.file, timeFormat) })}
        </p>
      )}
      {live.phase === 'failed' && (
        <p className="cv-discover-problem" role="alert" data-region="live-problem">
          {live.message}{' '}
          <button type="button" className="cv-btn cv-btn-small" data-action="live-close" onClick={closeLiveCompare}>
            {t('backup.live.close')}
          </button>
        </p>
      )}
      {live.phase === 'done' && (
        <div className="cv-diff" data-region="live-compare">
          <p className="cv-compared-name">
            {t('backup.live.title', {
              capture: describeCapture(live.result.filename, timeFormat),
              name: live.result.name,
              address: live.result.address,
            })}
          </p>
          <p className="cv-help" data-region="live-asked">
            {t('backup.live.asked', { count: live.result.commands.length, commands: live.result.commands.join(', ') })}{' '}
            {liveChanged === 0 ? t('backup.live.same') : t('backup.live.differ', { count: liveChanged })}
          </p>
          {live.result.kind === 'show-commands' && <p className="cv-help">{t('backup.live.showNote')}</p>}
          {live.result.endsEarly && <p className="cv-backup-early" data-hint="ends-early">{t('backup.live.endsEarly')}</p>}
          {/* What a backup says in its notes: that nothing answered
              on SSH and telnet was tried; and how it was reached. */}
          {live.result.notes.map((note) => (
            <p key={note} className="cv-help" data-region="live-note">{live.result.address}: {note}</p>
          ))}
          {live.result.loginRefused && (
            <p className="cv-backup-early" data-region="live-login-refused">{loginsRefused([live.result.loginRefused]).said[0]}</p>
          )}
          {live.result.over === 'telnet' && <p className="cv-help cv-transport-warning" data-region="live-telnet">{t('backup.live.overTelnet')}</p>}
          {liveChanged > 0 && (
            <>
              <p className="cv-help">{t('backup.live.legend')}</p>
              {live.result.diff.approximate && <p className="cv-help">{t('backup.compareApproximate')}</p>}
              <ConfigDiffView hunks={limitHunks(live.result.diff.hunks, liveAll ? Infinity : DIFF_SHOWN).hunks} />
              {!liveAll && liveChanged > DIFF_SHOWN && (
                <p className="cv-help" data-region="diff-more">
                  {t('backup.diffMore', { shown: DIFF_SHOWN, count: liveChanged - DIFF_SHOWN })}{' '}
                  <button type="button" className="cv-btn cv-btn-small" onClick={() => setLiveAll(true)}>{t('backup.diffShowAll')}</button>
                </p>
              )}
            </>
          )}
          {live.kept ? (
            <p className="cv-help" role="status" data-region="live-kept">
              {t(live.kept.unchanged ? 'backup.live.keptUnchanged' : 'backup.live.kept', { file: live.kept.file, device: live.kept.device })}
            </p>
          ) : (
            <p className="cv-help" data-region="live-memory">{t('backup.live.memory')}</p>
          )}
          {live.keepProblem && <p className="cv-discover-problem" role="alert" data-region="live-keep-problem">{live.keepProblem}</p>}
          <div className="cv-discover-actions">
            {!live.kept && (
              <button type="button" className="cv-btn cv-btn-small" data-action="live-keep" title={t('backup.live.keepHint')}
                disabled={live.keeping || viewOnly} onClick={keepLive}>
                {live.keeping ? t('backup.live.keeping') : t('backup.live.keep')}
              </button>
            )}
            <button type="button" className="cv-btn cv-btn-small" data-action="live-close" onClick={closeLiveCompare}>
              {t('backup.live.close')}
            </button>
          </div>
        </div>
      )}
    </>;
  const readShown = <>
      {reading && (
        <CaptureView device={reading.device} file={reading.file} text={reading.text} line={null} onClose={() => setReading(null)} />
      )}
    </>;
  const diffShown = <>
      {diff && compare && (
        <div className="cv-diff" data-region="capture-diff">
          {/* Which two captures, before the count of what differs. */}
          <p className="cv-compared-name" data-region="diff-title">
            {t('backup.diffTitle', { device: openDevice ?? '', before: describeCapture(compare[0], timeFormat), after: describeCapture(compare[1], timeFormat) })}
          </p>
          <p className="cv-help">
            {changed === 0
              ? 'Identical — nothing changed between these two captures.'
              : `${t('plural.line', { count: changed })} differ.`}
          </p>
          {changed > 0 && (
            <>
              {diff.approximate && <p className="cv-help">{t('backup.compareApproximate')}</p>}
              <ConfigDiffView hunks={limitHunks(diff.hunks, diffAll ? Infinity : DIFF_SHOWN).hunks} />
              {/* What is left out is said. The first two hundred were
                  drawn under "N lines differ" and nothing said that
                  the rest were not there. */}
              {!diffAll && changed > DIFF_SHOWN && (
                <p className="cv-help" data-region="diff-more">
                  {t('backup.diffMore', { shown: DIFF_SHOWN, count: changed - DIFF_SHOWN })}{' '}
                  <button type="button" className="cv-btn cv-btn-small" onClick={() => setDiffAll(true)}>{t('backup.diffShowAll')}</button>
                </p>
              )}
            </>
          )}
        </div>
      )}
    </>;
  const listedFile = (device: string, file: string) => openDevice === device && captures.some((c) => c.file === file);
  const liveOf = live.phase === 'idle' ? null : live.phase === 'done' ? { device: live.result.device, file: live.result.filename } : live;
  const answers = [
    ...(liveOf ? [{ key: 'live', file: liveOf.file, listed: listedFile(liveOf.device, liveOf.file), shown: liveShown }] : []),
    ...(reading ? [{ key: 'read', file: reading.file, listed: listedFile(reading.device, reading.file), shown: readShown }] : []),
    ...(diff && compare ? [{ key: 'diff', file: compareOf, listed: openDevice !== null && listedFile(openDevice, compareOf), shown: diffShown }] : []),
  ];
  // The run the one chosen as After can be compared with, for one press:
  // the last before it that took the same of its devices, or of the most.
  const priorRun = runBefore(runs, afterRun);
  const afterCount = runs.find((r) => r.stamp === afterRun) ?? null;
  const oldest = runs.length > 0 && runs[runs.length - 1]!.stamp === afterRun;
  // The comparison shown is of the two runs chosen; others chosen since put
  // it away, as the checks put away the results of another run.
  const shownPair = comparison && comparedPair && comparedPair.before === beforeRun && comparedPair.after === afterRun ? comparedPair : null;
  const shownModel = comparison && shownPair ? beforeAfterModel(comparison, shownPair, { subtitle: '', made: '' }) : null;
  // What the form still lacks before a backup can start, named beside the
  // button: a button that cannot be pressed and does not say why sends the
  // person looking through the whole form.
  const missing = backupMissing({
    devices: chosenCount,
    login: Boolean(credentialId) || Boolean(username && password),
    snmp: snmpCopy,
    snmpLogin: Boolean(snmpCredentialId),
    snmpServer: Boolean(settings.sftpHost),
    takes: kinds.length > 0 || anyShowCommand || tablesOn,
    fileNames: !patternIssue,
    port: portOk,
  });
  /** What stops any backup from starting, whichever devices it is of. */
  const cannotStart = missing.some((m) => m !== 'devices');

  return (
    <div className="cv-discover is-barred">
      <div className="cv-discover-scroll">
      <div className="cv-discover-form">
        <CredentialPicker kind="ssh" triesAll disabled={busy} chosen={credentialId} onChoose={setCredentialId}
          remember typed={{ username, secret: password, secondSecret: enablePassword }}>
          <label className="cv-field cv-field-narrow">
            <span>Username</span>
            <input className="cv-input" value={username} autoComplete="off" disabled={busy}
              onChange={(e) => setUsername(e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>Password</span>
            <input className="cv-input" type="password" value={password} autoComplete="off"
              disabled={busy} onChange={(e) => setPassword(e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>Enable</span>
            <input className="cv-input" type="password" value={enablePassword} autoComplete="off"
              disabled={busy} onChange={(e) => setEnablePassword(e.target.value)} />
          </label>
        </CredentialPicker>
        <label className="cv-field cv-field-narrow">
          <span title={t('backup.portHint')}>Port</span>
          <PortInput value={port} disabled={busy} restore onChange={setPort} onValid={setPortOk} />
        </label>
        <label className="cv-field">
          <span>{t('backup.transport')}</span>
          <select className="cv-input" data-field="backup-transport" value={transport} disabled={busy}
            onChange={(e) => setBackupTransport(e.target.value === 'telnet' || e.target.value === 'sshThenTelnet' ? e.target.value : 'ssh')}>
            <option value="ssh">{t('backup.transportSsh')}</option>
            <option value="sshThenTelnet" disabled={telnetOff}>{t('backup.transportFallback')}</option>
            <option value="telnet" disabled={telnetOff}>{t('backup.transportTelnet')}</option>
          </select>
          <ManagedNote policyKey="telnet" />
        </label>
      </div>
      {transport !== 'ssh' && <p className="cv-help cv-transport-warning" data-hint="backup-telnet">{t('backup.telnetPort', { port: telnetPortOf(form) })} {t('backup.telnetWarning')}</p>}

      <div className="cv-discover-form cv-backup-snmp" data-region="snmp-backup">
        <label className="cv-check" title={t('backup.snmpHint')}>
          <input type="checkbox" checked={snmpCopy} disabled={busy} data-field="snmp-copy"
            onChange={(e) => setSnmpCopy(e.target.checked)} />
          {t('backup.snmp')}
        </label>
        {snmpCopy && (
          <>
            <label className="cv-field cv-field-narrow">
              <span>{t('backup.snmpWith')}</span>
              <SavedCredentialSelect kind="snmp" value={snmpCredentialId} onChange={setSnmpCredentialId}
                label={t('backup.snmpWith')} disabled={busy} />
            </label>
            <p className={settings.sftpHost ? 'cv-help' : 'cv-help cv-update-problem'} data-hint="snmp-backup">
              {settings.sftpHost ? t('backup.snmpCost', { server: settings.sftpHost }) : t('backup.snmpNoServer')}
            </p>
          </>
        )}
      </div>

      <div className="cv-backup-take" data-region="backup-take">
        <label className="cv-check cv-check-inline">
          <input type="checkbox" checked={kinds.includes('running')} disabled={busy}
            onChange={() => toggleKind('running')} />
          Running config
        </label>
        <label className="cv-check cv-check-inline">
          <input type="checkbox" checked={kinds.includes('startup')} disabled={busy}
            onChange={() => toggleKind('startup')} />
          Startup config
        </label>
        <label className="cv-check cv-check-inline">
          <input type="checkbox" checked={showOn} disabled={busy}
            onChange={(e) => setShowOn(e.target.checked)} />
          Show commands
        </label>
        <label className="cv-check cv-check-inline" title={t('backup.tablesHint')}>
          <input type="checkbox" checked={tablesOn} disabled={busy}
            onChange={(e) => setTablesOn(e.target.checked)} />
          {t('backup.tables')}
        </label>
        <label className="cv-check cv-check-inline">
          <input type="checkbox" checked={secondFactor} disabled={busy}
            onChange={(e) => setSecondFactor(e.target.checked)} />
          Duo — one device at a time
        </label>
      </div>

      <div className="cv-file-pattern">
        <label className="cv-field">
          <span>File names</span>
          <input className="cv-input cv-mono" value={filePattern} spellCheck={false} disabled={busy}
            aria-invalid={!!patternIssue} onChange={(e) => setFilePattern(e.target.value)} />
        </label>
        <p className="cv-help">
          {patternIssue ? (
            <span className="cv-discover-problem">File names {patternIssue}.</span>
          ) : (
            <>Saved as <span className="cv-mono">{preview}</span> in the device&apos;s folder. </>
          )}{' '}
          Leave blank for the default. Tokens: {FILE_TOKENS.map((t) => (
            <span key={t.token} className="cv-mono" title={t.means}>{t.token} </span>
          ))}
        </p>
      </div>

      <div className="cv-collection-groups">
        <h4 className="cv-backup-head">Collect in groups</h4>
        <p className="cv-help">
          Back up in an order, one group at a time. A device joins the first group whose roles or
          tags match it; anything left over goes last, in {REST_NAME}. With no groups, every
          selected device runs together, as before. All groups share one run time, so
          before-and-after and checks see a single run.
        </p>
        {groups.map((g, i) => (
          <fieldset key={g.id} className="cv-command-set" aria-label={`Group ${g.name}`}>
            {/* Empty fields, no placeholders: the groups are the operator's
                own and nothing from any real project ships. */}
            <span className="cv-group-order" aria-hidden="true">{i + 1}</span>
            <label className="cv-field cv-field-narrow">
              <span>Name</span>
              <input className="cv-input" value={g.name} disabled={busy}
                onChange={(e) => editGroup(g.id, { name: e.target.value })} />
            </label>
            <label className="cv-field cv-field-narrow">
              <span>Roles</span>
              <input className="cv-input" value={g.roles} disabled={busy}
                onChange={(e) => editGroup(g.id, { roles: e.target.value })} />
            </label>
            <label className="cv-field cv-field-narrow">
              <span>Tags</span>
              <input className="cv-input" value={g.tags} disabled={busy}
                onChange={(e) => editGroup(g.id, { tags: e.target.value })} />
            </label>
            <button type="button" className="cv-btn cv-btn-small" disabled={busy || i === 0}
              aria-label={`Move ${g.name} earlier`} onClick={() => setGroups((prev) => moveGroup(prev, g.id, -1))}>
              ↑
            </button>
            <button type="button" className="cv-btn cv-btn-small" disabled={busy || i === groups.length - 1}
              aria-label={`Move ${g.name} later`} onClick={() => setGroups((prev) => moveGroup(prev, g.id, 1))}>
              ↓
            </button>
            <button type="button" className="cv-btn cv-btn-small" disabled={busy}
              onClick={() => setGroups((prev) => prev.filter((x) => x.id !== g.id))}>
              Remove group
            </button>
          </fieldset>
        ))}
        <div className="cv-before-after-pick">
          <button type="button" className="cv-btn cv-btn-small" disabled={busy}
            onClick={() => setGroups((prev) => [...prev, newGroup(prev)])}>
            Add group
          </button>
          {groups.length > 0 && (
            <>
              <label className="cv-check cv-check-inline">
                <input type="checkbox" checked={pauseBetween} disabled={busy}
                  onChange={(e) => setPauseBetween(e.target.checked)} />
                Pause between groups
              </label>
              <label className="cv-check cv-check-inline">
                <input type="checkbox" checked={stopOnFailure} disabled={busy}
                  onChange={(e) => setStopOnFailure(e.target.checked)} />
                Stop when a group has a failure
              </label>
            </>
          )}
        </div>
      </div>

      {progress.length > 1 && (
        <div className="cv-group-progress" role="status">
          <ol>
            {progress.map((p) => (
              <li key={p.id}>
                <span className={`cv-verdict is-${p.state === 'done' && p.failed > 0 ? 'fail' : p.state}`}>
                  {STEP_LABEL[p.state]}
                </span>{' '}
                {p.name} · {t('plural.device', { count: p.devices })}
                {p.state === 'done' && ` — ${p.saved} saved, ${p.failed} failed`}
              </li>
            ))}
          </ol>
          {awaitingNext && (
            <div className="cv-before-after-pick">
              <span className="cv-help">{awaitingNext.why}. Look at the results below before going on.</span>
              <button type="button" className="cv-btn cv-btn-small" onClick={() => launchGroup(awaitingNext.index)}>
                Continue with {awaitingNext.name}
              </button>
              <button type="button" className="cv-btn cv-btn-small" onClick={stopCollection}>
                Stop here
              </button>
            </div>
          )}
        </div>
      )}

      {pushMessage && <p className="cv-discover-push" role="status">{pushMessage}</p>}

      {showOn && (
        <div className="cv-show-commands">
          <label className="cv-field">
            <span>Show commands for every selected device — one per line</span>
            {/* No placeholder and no preset: the list is the operator's own, and
                nothing from any real project ships in this app. */}
            <textarea className="cv-input cv-mono" rows={6} value={showText} spellCheck={false}
              disabled={busy} onChange={(e) => setShowText(e.target.value)} />
          </label>
          <label className="cv-field cv-field-narrow">
            <span>Paging</span>
            <select className="cv-input" value={paging} disabled={busy}
              onChange={(e) => setPaging(e.target.value as PagingMode)}>
              {PAGING_CHOICES.map((c) => (
                <option key={c.value} value={c.value}>{c.label}</option>
              ))}
            </select>
          </label>
          <p className="cv-help">
            Sends first: {PAGING_CHOICES.find((c) => c.value === paging)?.sends}. A device's own
            commands, set in its inspector, run after this list. Only commands that read — show,
            display, get — are ever sent; anything that could change a device is refused before a
            connection opens. Each device gets one file in its backup folder.
          </p>

          <div className="cv-command-sets">
            <h4 className="cv-backup-head">Command sets by role or tag</h4>
            <p className="cv-help">
              Write a list once and every device whose Role or tags match gets it, after the list
              above and before its own commands. Separate several roles or tags with commas.
            </p>
            {sets.map((s) => (
              <fieldset key={s.id} className="cv-command-set" aria-label={`Command set ${s.name}`}>
                {/* Empty fields, no placeholders: the sets are the operator's
                    own and nothing from any real project ships. */}
                <label className="cv-field cv-field-narrow">
                  <span>Name</span>
                  <input className="cv-input" value={s.name} disabled={busy}
                    onChange={(e) => editSet(s.id, { name: e.target.value })} />
                </label>
                <label className="cv-field cv-field-narrow">
                  <span>Roles</span>
                  <input className="cv-input" value={s.roles} disabled={busy}
                    onChange={(e) => editSet(s.id, { roles: e.target.value })} />
                </label>
                <label className="cv-field cv-field-narrow">
                  <span>Tags</span>
                  <input className="cv-input" value={s.tags} disabled={busy}
                    onChange={(e) => editSet(s.id, { tags: e.target.value })} />
                </label>
                <label className="cv-field">
                  <span>Commands — one per line</span>
                  <textarea className="cv-input cv-mono" rows={4} value={s.commands} spellCheck={false}
                    disabled={busy} onChange={(e) => editSet(s.id, { commands: e.target.value })} />
                </label>
                <button type="button" className="cv-btn cv-btn-small" disabled={busy}
                  onClick={() => setSets((prev) => prev.filter((x) => x.id !== s.id))}>
                  Remove set
                </button>
              </fieldset>
            ))}
            <button type="button" className="cv-btn cv-btn-small" disabled={busy}
              onClick={() => setSets((prev) => [...prev, newCommandSet(prev)])}>
              Add command set
            </button>
          </div>
        </div>
      )}

      <p className="cv-discover-status">
        {/* The run's count is said once, in the results below, once it
            has ended; this line says where the files go. */}
        {problem ? <span className="cv-discover-problem">{problem}</span>
          : (busy || !showResults ? status : null) ?? `Saving to ${settings.backupFolder}`}
        {/* The way to what was saved, wherever the line above has got to. */}
        <ShowInFolder path={settings.backupFolder} label={t('backup.openFolder')} />
      </p>

      {/* What the run saved and what failed, under the line that says how
          it went and above everything there is to scroll through. What
          failed is first, with the button that backs it up again; a line
          saved with something to say of it stays in sight; the lines saved
          whole are listed while they are few and folded under their count
          once they are many. */}
      {showResults && (
        <div className="cv-backup-results" data-region="backup-results">
          <div className="cv-backup-summary">
            <strong data-field="backup-summary">
              {t(busy ? 'backup.results.soFar' : stopped ? 'backup.results.stopped' : 'backup.results.summary', { saved: saved.length, failed: failed.length })}
              {refused.length > 0 && <>{t('backup.results.refusedCount', { count: refused.length })}</>}
              {otherLogin.devices > 0 && <>{t('backup.results.loginRefusedCount', { count: otherLogin.devices })}</>}
            </strong>
            {!busy && retry.length > 0 && (
              <button type="button" className="cv-btn cv-btn-small" data-action="backup-retry-failed"
                title={t('backup.retryFailedHint')} disabled={cannotStart} onClick={retryFailed}>
                {t('backup.retryFailed', { count: retry.length })}
              </button>
            )}
          </div>
          {/* The run's own login refused and another used: what was saved
              does not say that the login being tried works. */}
          {otherLogin.said.map((line) => (
            <p key={line} className="cv-backup-early" data-region="backup-login-refused">{line}</p>
          ))}
          {refused.length > 0 && (
            <p className="cv-help" data-region="backup-refused">
              {t('backup.results.refusedLead')}{' '}
              {refused.map((r, i) => (
                <span key={r.command}>
                  {i > 0 && '; '}
                  <span className="cv-mono">{r.command}</span> {t('backup.results.refusedBy', { count: r.devices })}
                </span>
              ))}
            </p>
          )}
          {results.failed.map((f, i) => (
            <p key={`${f.name}-${i}`} className="cv-discover-problem">{f.name} — {f.reason}</p>
          ))}
          {results.warned.map((s) => <SavedLineRow key={s.path} line={s} />)}
          {/* What was said of a device that did not fail it: why something
              asked for was not taken, or was taken another way. */}
          {notes.map((n, i) => (
            <p key={`${n.address}-${i}`} className="cv-help" data-region="backup-note">{n.address}: {n.text}</p>
          ))}
          {results.whole.length > 0 && (
            <details className="cv-backup-saved" data-region="backup-saved" open={savedListed}>
              {/* The press is the panel's to answer: what it shows is its own state. */}
              <summary onClick={(e) => { e.preventDefault(); setSavedOpen(!savedListed); }}>
                {t('backup.results.savedWhole', { count: results.whole.length })}
              </summary>
              {savedListed && results.whole.map((s) => <SavedLineRow key={s.path} line={s} />)}
            </details>
          )}
        </div>
      )}

      <div className="cv-backup-columns">
        <section>
          <h4 className="cv-backup-head">Devices on the diagram</h4>
          {targets.length === 0 ? (
            <p className="cv-help">
              Nothing to back up — the diagram has no devices with addresses yet. Discover some,
              or add addresses to the nodes you have.
            </p>
          ) : (
            <>
              <div className="cv-discover-actions">
                <button type="button" className="cv-btn cv-btn-small"
                  onClick={() => setPicked(new Set(targets.map((t) => t.key)))}>
                  Select all
                </button>
                <button type="button" className="cv-btn cv-btn-small" onClick={() => setPicked(new Set())}>
                  Select none
                </button>
                <input className="cv-input cv-list-filter" data-field="backup-target-filter" value={targetFilter}
                  aria-label={t('backup.filterTargets')} placeholder={t('backup.filterTargets')}
                  onChange={(e) => setTargetFilter(e.target.value)} />
                <button type="button" className="cv-btn cv-btn-small" data-action="backup-select-shown"
                  title={t('backup.selectShownHint')} disabled={shownTargets.length === 0}
                  onClick={() => setPicked(new Set(shownTargets.map((x) => x.key)))}>
                  {t('backup.selectShown')}
                </button>
              </div>
              {shownTargets.length === 0 && <p className="cv-help">{t('backup.noneShown')}</p>}
              <table className="cv-table cv-discover-table">
                <thead>
                  <tr>
                    <th /><th>Device</th><th>Address</th><th>Commands</th>
                    {groups.length > 0 && <th>Group</th>}
                  </tr>
                </thead>
                <tbody>
                  {shownTargets.map((t) => (
                    <tr key={t.key}>
                      <td>
                        <input type="checkbox" checked={picked.has(t.key)} aria-label={`Back up ${t.name}`}
                          onChange={() => setPicked((prev) => {
                            const next = new Set(prev);
                            if (next.has(t.key)) next.delete(t.key); else next.add(t.key);
                            return next;
                          })} />
                      </td>
                      <td>{t.name}</td>
                      <td className="cv-mono">{placeText(t.address, transport === 'telnet' ? t.telnetPort : t.sshPort)}</td>
                      <td className="cv-muted" title={t.commands.join('\n') || 'Set in the device inspector, or by a command set'}>
                        {t.commands.length > 0 ? `${t.commands.length}` : '—'}
                        {t.setNames.length > 0 && (
                          <span className="cv-command-set-names"> · {t.setNames.join(', ')}</span>
                        )}
                        {t.setNames.length > 0 && t.own > 0 && (
                          <span className="cv-command-set-names"> + own</span>
                        )}
                      </td>
                      {groups.length > 0 && <td>{groupOf(groups, t).name}</td>}
                    </tr>
                  ))}
                </tbody>
              </table>
            </>
          )}
        </section>

        <section>
          <h4 className="cv-backup-head">Backups taken</h4>
          {devices.length === 0 ? (
            <EmptyState icon="backup" title={t('empty.backups.what')} line={t('empty.backups.why')} />
          ) : (
            <>
            {/* Filter as you type over the devices with backups. */}
            {devices.length > 8 && (
              <input className="cv-input cv-list-filter" value={deviceFilter} aria-label={t('filter.devices')} placeholder={t('filter.devices')}
                onChange={(e) => setDeviceFilter(e.target.value)} />
            )}
            <ul className="cv-backup-list" role="list" ref={backupListRef}>
              {devices.filter((d) => !deviceFilter.trim() || d.name.toLowerCase().includes(deviceFilter.trim().toLowerCase())).map((d) => (
                <li key={d.name}>
                  <button type="button" className={openDevice === d.name ? 'is-open' : ''}
                    onClick={() => openCaptures(d.name)}>
                    {d.name} <span className="cv-help">{t('backup.captures', { count: d.captures })}</span>
                    {/* Whether the last backup found the configuration
                        changed. Said only where there is an earlier one to
                        compare with; a first backup is neither. */}
                    {d.changedAtLatest === true && <span className="cv-backup-badge is-changed">{t('backup.changedAtLatest')}</span>}
                    {d.changedAtLatest === false && <span className="cv-backup-badge">{t('backup.unchangedAtLatest')}</span>}
                  </button>
                </li>
              ))}
            </ul>
            </>
          )}

        </section>
      </div>

      {/* A device's captures, and what is opened of them, across the
          whole width: in the second column the rows were squeezed into
          half of it, their buttons broken over four lines. */}
      {((openDevice && captures.length > 0) || live.phase !== 'idle' || (diff && compare) || reading) && (
        <section className="cv-backup-history" data-region="backup-history">
          {openDevice && captures.length > 0 && (
            <div className="cv-backup-captures">
              {/* Every capture, flagged against the previous of its
                  kind; the diff is drawn for the one somebody opens. */}
              <p className="cv-help">
                {captures.length > 1
                  ? t('backup.historyHint')
                  : t('backup.historyOne')}
              </p>
              {/* What a comparison with the device still lacks, said once
                  over the list: a button that cannot be pressed says why
                  only to a pointer resting on it. */}
              {captures.some((c) => !c.notAgain) && (liveForm.viewOnly || !liveForm.login) && (
                <p className="cv-help" data-region="live-needs">
                  {whyNotText(liveForm.viewOnly ? 'viewOnly' : 'noLogin')}
                </p>
              )}
              <ul>
                {captures.map((c) => {
                  // The newest of its kind and device, as the history
                  // itself names it: by the rule it names the previous.
                  const newest = c.newest;
                  const device = deviceFor(openDevice, c, targets);
                  const why = whyNot(c, device, liveForm);
                  const asking = live.phase === 'running' && live.device === openDevice && live.file === c.file;
                  return (
                  <li key={c.file} data-changed={c.changed === null ? 'first' : c.changed ? 'yes' : 'no'}>
                    <span className="cv-mono">{describeCapture(c.file, timeFormat)}</span>
                    {c.changed === true && <span className="cv-backup-badge is-changed">{t('backup.rowChanged')}</span>}
                    {c.changed === false && <span className="cv-backup-badge">{t('backup.rowUnchanged')}</span>}
                    {c.changed === null && <span className="cv-backup-badge">{t('backup.rowFirst')}</span>}
                    <span className="cv-backup-capture-actions">
                    {/* Read in the app, as the search's Open reads the newest. */}
                    <button type="button" className="cv-btn cv-btn-small" data-action="open-capture"
                      aria-label={t('backup.openCaptureOf', { capture: describeCapture(c.file, timeFormat) })}
                      onClick={() => readOne(openDevice, c.file)}>
                      {t('configSearch.open')}
                    </button>
                    {c.previous && (
                      <button type="button" className="cv-btn cv-btn-small" data-action="compare-previous"
                        onClick={() => runDiff(openDevice, c.previous as string, c.file, c.file)}>
                        {t('backup.diffToPrevious')}
                      </button>
                    )}
                    {newest && (
                      <button type="button" className="cv-btn cv-btn-small" data-action="compare-newest"
                        title={t('backup.compareNewestHint')}
                        onClick={() => runDiff(openDevice, c.file, newest, c.file)}>
                        {t('backup.compareNewest')}
                      </button>
                    )}
                    {/* Against the device as it is now. A capture with no
                        command to ask again has no button, and says why. */}
                    {why && NEVER.has(why) ? (
                      <span className="cv-help" data-region="live-cannot" data-why={why}>{whyNotText(why)}</span>
                    ) : asking ? (
                      <button type="button" className="cv-btn cv-btn-small cv-btn-stop" data-action="compare-live-stop"
                        disabled={!liveJob || liveJob.state !== 'running'}
                        onClick={() => liveJob && void ipc.cancelJob(liveJob.id).catch(() => false)}>
                        {liveJob?.state === 'stopping' ? t('jobs.stopping') : t('backup.live.stop')}
                      </button>
                    ) : (
                      <button type="button" className="cv-btn cv-btn-small" data-action="compare-live"
                        disabled={why !== null}
                        title={why ? whyNotText(why) : t('backup.live.hint', { address: device?.address ?? '' })}
                        onClick={() => device && compareLive(c, device)}>
                        {t('backup.live.compare')}
                      </button>
                    )}
                    {(c.kind === 'running-config' || c.kind === 'startup-config') && (
                      <button type="button" className="cv-btn cv-btn-small" data-action="use-as-baseline"
                        onClick={() => {
                          const device = openDevice;
                          void ipc
                            .baselineFromCapture(device, c.file)
                            .then((text) => setBaselineStart({ device, text }))
                            .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
                        }}>
                        {t('baselines.useCapture')}
                      </button>
                    )}
                    </span>
                    {answers.filter((a) => a.listed && a.file === c.file).map((a) => (
                      <div key={a.key} className="cv-backup-answer" data-region="capture-answer" ref={answerRef}>{a.shown}</div>
                    ))}
                  </li>
                  );
                })}
              </ul>
            </div>
          )}

          {/* Of a capture that is not in the list shown: another device's,
              or one opened before its device's list was put away. */}
          {answers.some((a) => !a.listed) && <>{answers.filter((a) => !a.listed).map((a) => <Fragment key={a.key}>{a.shown}</Fragment>)}</>}
        </section>
      )}

      {devices.length > 0 && <BackupSearch />}

      <BackupBaselines refresh={groupsEnded} start={baselineStart} onStarted={clearBaselineStart} />

      <section className="cv-before-after">
        <h4 className="cv-backup-head">Before and after</h4>
        {runs.length < 2 ? (
          <p className="cv-help">
            Take one backup before a change and one after it, and every device and every show
            command can be compared between the two runs here.
          </p>
        ) : (
          <>
            <div className="cv-before-after-pick">
              <label className="cv-field cv-field-narrow">
                <span>Before</span>
                <select className="cv-input" value={beforeRun} onChange={(e) => setBeforeRun(e.target.value)}>
                  {runs.map((r) => (
                    <option key={r.stamp} value={r.stamp}>
                      {describeStamp(r.stamp, timeFormat)} · {t('plural.device', { count: r.devices })}
                    </option>
                  ))}
                </select>
              </label>
              <label className="cv-field cv-field-narrow">
                <span>After</span>
                <select className="cv-input" value={afterRun} onChange={(e) => setAfterRun(e.target.value)}>
                  {runs.map((r) => (
                    <option key={r.stamp} value={r.stamp}>
                      {describeStamp(r.stamp, timeFormat)} · {t('plural.device', { count: r.devices })}
                    </option>
                  ))}
                </select>
              </label>
              <button type="button" className="cv-btn cv-btn-small" onClick={() => compareRuns()}
                disabled={comparing || !beforeRun || !afterRun || beforeRun === afterRun}>
                {comparing ? 'Comparing…' : 'Compare runs'}
              </button>
              {/* The run chosen as After against the one taken before it,
                  whatever Before says: the usual question, in one press. */}
              <button type="button" className="cv-btn cv-btn-small" data-action="compare-run-before"
                title={priorRun ? t('backup.compareRunBeforeHint', { before: describeStamp(priorRun.stamp, timeFormat) }) : t(oldest ? 'backup.compareRunBeforeNone' : 'backup.compareRunBeforeOthers')}
                disabled={comparing || !afterRun || !priorRun}
                onClick={() => {
                  if (!priorRun) return;
                  setBeforeRun(priorRun.stamp);
                  compareRuns(priorRun.stamp, afterRun);
                }}>
                {t('backup.compareRunBefore')}
              </button>
              <label className="cv-check cv-check-inline">
                <input type="checkbox" checked={onlyChanged} onChange={(e) => setOnlyChanged(e.target.checked)} />
                Only what changed
              </label>
            </div>
            {beforeRun && beforeRun === afterRun && (
              <p className="cv-help">Pick two different runs.</p>
            )}
            {priorRun && afterCount !== null && afterCount.shared < afterCount.devices && (
              <p className="cv-help" data-region="run-before-some">
                {t('backup.compareRunBeforeSome', { before: describeStamp(priorRun.stamp, timeFormat), shared: afterCount.shared, count: afterCount.devices })}
              </p>
            )}
            {!priorRun && afterRun && !oldest && (
              <p className="cv-help" data-region="no-run-before">{t('backup.compareRunBeforeOthers')}</p>
            )}
            {comparison && comparedPair && !shownPair && (
              <p className="cv-help" data-region="before-after-other-runs">
                {t('backup.otherRuns', { before: describeStamp(comparedPair.before, timeFormat), after: describeStamp(comparedPair.after, timeFormat) })}
              </p>
            )}
            {comparison && shownModel && (
              <div className="cv-before-after-result">
                {/* Counted by the model the saved document is made from, so
                    the two say the same and each device is counted once. */}
                <p className="cv-help" data-region="before-after-summary">
                  {comparison.length === 0
                    ? 'Neither run has any captures to compare.'
                    : beforeAfterSummary(shownModel, timeFormat)}
                </p>
                {comparison.length > 0 && !nothingShared(shownModel) && (
                  <div className="cv-discover-actions" data-region="before-after-save">
                    <button type="button" className="cv-btn cv-btn-small" data-action="before-after-save-md"
                      title={t('backup.saveHint')} disabled={savingDoc} onClick={() => void saveComparison('md')}>
                      {t('backup.saveMarkdown')}
                    </button>
                    <button type="button" className="cv-btn cv-btn-small" data-action="before-after-save-html"
                      title={t('backup.saveHint')} disabled={savingDoc} onClick={() => void saveComparison('html')}>
                      {t('backup.saveHtml')}
                    </button>
                  </div>
                )}
                {(nothingShared(shownModel) ? [] : comparison)
                  .filter((d) => !onlyChanged || d.changed > 0)
                  .map((d) => (
                    <details key={`${d.device}-${d.kind}`} className="cv-compared-device" open={d.changed > 0}>
                      <summary>
                        <strong>{d.device}</strong> · {KIND_LABEL[d.kind]} —{' '}
                        {d.changed === 0
                          ? 'no change'
                          : d.parts.length === 1
                            ? partStatus(d.parts[0]!)
                            : t('beforeAfter.commandsDiffer', { changed: d.changed, count: d.parts.length })}
                      </summary>
                      {d.parts
                        .filter((p) => !onlyChanged || p.status !== 'same')
                        .map((p) => (
                          <div key={p.name} className="cv-compared-part">
                            <p className="cv-compared-name">
                              <span className="cv-mono">{p.name}</span>{' '}
                              <span className={`cv-compared-status is-${p.status}`}>{partStatus(p)}</span>
                              {p.approximate && (
                                <span className="cv-help"> — {t('backup.compareApproximate')}</span>
                              )}
                            </p>
                            <ConfigDiffView hunks={p.hunks} />
                            {p.truncated && <p className="cv-help">{t('backup.compareMore')}</p>}
                          </div>
                        ))}
                    </details>
                  ))}
              </div>
            )}
          </>
        )}
      </section>

      <BackupChecks runs={runs} />
      </div>

      {/* The run bar, at the foot of the panel wherever the panel is, as
          Discover's: how a run goes, what a backup waits for, and Back up or
          Stop. It is beside what scrolls, not within it: as a sticky part of
          the form it could keep the picture of an earlier line after its
          text had changed. */}
      <div className="cv-discover-run" data-region="backup-run">
        <div className="cv-discover-run-said">
          {busy && status && <span className="cv-discover-run-summary" title={status}>{status}</span>}
          {!busy && missing.length > 0 && (
            <span className="cv-discover-run-needs" role="status" data-hint="backup-missing">
              {t('backup.missing.lead')}{' '}
              {missing.map((m) => <span key={m} data-missing={m}>{t(`backup.missing.${m}` as MessageKey)} </span>)}
            </span>
          )}
        </div>
        {running ? (
          <button type="button" className="cv-btn cv-btn-stop" onClick={stopBackup}>
            Stop
          </button>
        ) : (
          <button type="button" className="cv-btn cv-btn-start" onClick={() => start()}
            disabled={busy || !chosenCount || cannotStart}>
            Back up {chosenCount || 'selected'}
          </button>
        )}
      </div>
    </div>
  );
}
