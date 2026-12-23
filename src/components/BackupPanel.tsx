import { FolderSettings } from './FolderSettings';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  backupAwaiting, backupFailed, backupNotes, backupGroupsEnded, backupProblem, backupProgress, backupPush, backupRunning, backupSaved, backupStatus,
  byName, launchGroup, retryTargets, startCollection, stopBackup, stopCollection, watchBackupRuns, type GroupProgress,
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
import { diagramTargets, matchesTarget, type DrawnDevice } from '../lib/backupTargets';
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
import { beforeAfterHtml, beforeAfterMarkdown, beforeAfterModel } from '../lib/beforeAfterDoc';
import { saveExport, slug } from '../lib/exports';
import { ConfigDiffView } from './ConfigDiffView';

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

import { FILE_TOKENS, describeCapture, describeStamp, patternProblem, previewFileName } from '../lib/fileNames';
import { t } from '../i18n';
import { EmptyState } from './EmptyState';
import { useRovingTabindex } from './useRovingTabindex';
import { ManagedNote, useAdminPolicy } from './AdminPolicy';

/** How many changed lines of a diff are drawn before it asks to be shown whole. */
const DIFF_SHOWN = 200;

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
  fromCrawl?: { address: string; name: string }[];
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
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [enablePassword, setEnablePassword] = useState('');
  const [secondFactor, setSecondFactor] = useState(false);
  const [port, setPort] = useState(22);
  const [transport, setTransport] = useState<'ssh' | 'telnet' | 'sshThenTelnet'>('ssh');
  const telnetOff = !!useAdminPolicy()?.telnetOff;
  const [credentialId, setCredentialId] = useState<string | null>(null);
  // Ask Cisco devices to send their configuration over SNMP to the
  // project's SFTP server. Off unless ticked, every run: it is a write to
  // the device, small as it is, and the tick says so.
  const [snmpCopy, setSnmpCopy] = useState(false);
  const [snmpCredentialId, setSnmpCredentialId] = useState<string | undefined>(undefined);
  const [kinds, setKinds] = useState<('running' | 'startup')[]>(['running']);
  // Show commands filed beside the configurations. Off unless ticked,
  // so an ordinary backup never runs a list someone typed last week. The list
  // and the paging choice are remembered; whether to run them is not.
  const [showOn, setShowOn] = useState(false);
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
  const [pauseBetween, setPauseBetween] = useState(true);
  const [stopOnFailure, setStopOnFailure] = useState(true);
  // What the run is doing and what it has done are kept apart from this
  // panel, which leaves the screen when another tab is shown while the run
  // goes on: the groups' progress, the wait between two of them, the
  // results, and the collection in flight itself.
  const [progress] = useKept(backupProgress);
  const [awaitingNext] = useKept(backupAwaiting);
  const [picked, setPicked] = useState<Set<string>>(new Set());

  const [running] = useKept(backupRunning);
  /** Running, or paused between groups: either way the form is locked. */
  const busy = running || awaitingNext !== null;
  const [status] = useKept(backupStatus);
  const [pushMessage] = useKept(backupPush);
  const [problem, setProblem] = useKept(backupProblem);
  const [saved] = useKept(backupSaved);
  const [failed] = useKept(backupFailed);
  const [notes] = useKept(backupNotes);
  const [groupsEnded] = useKept(backupGroupsEnded);

  // Browsing what is already there.
  const [devices, setDevices] = useState<BackupDevice[]>([]);
  const [openDevice, setOpenDevice] = useState<string | null>(null);
  const [captures, setCaptures] = useState<CaptureHistoryRow[]>([]);
  // The device list, filtered as you type and walked with the arrows.
  const [deviceFilter, setDeviceFilter] = useState('');
  const backupListRef = useRef<HTMLUListElement>(null);
  useRovingTabindex(backupListRef, [devices.length, deviceFilter]);
  const [compare, setCompare] = useState<[string, string] | null>(null);
  const [diff, setDiff] = useState<ConfigDiff | null>(null);
  // Whether every changed line of the diff is drawn, or the first of them.
  const [diffAll, setDiffAll] = useState(false);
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
  // A backup handed to the golden configurations to start one from.
  const [baselineStart, setBaselineStart] = useState<BaselineStart | null>(null);
  const clearBaselineStart = useCallback(() => setBaselineStart(null), []);

  /** What a crawl's review sent here to be backed up, for as long as this
   *  panel is drawn. */
  const [handed, setHanded] = useState<typeof fromCrawl>([]);
  /** What can be backed up: the diagram's devices, plus anything a crawl just
   *  handed over. Merged by address so a device that is both does not appear
   *  twice. */
  const targets = useMemo(() => {
    // Every page: a device's config doesn't care which page it is
    // drawn on, the same reasoning as the Monitored Objects table.
    const fromDiagram = diagramTargets(
      drawn.filter((n) => n.type === 'device').map((n) => n.data as DrawnDevice),
      sets,
      site,
    );

    const seen = new Set(fromDiagram.map((t) => t.address));
    // A device handed over from a crawl has no inspector entry yet, so it has
    // no commands of its own — only the global list applies to it.
    return [
      ...fromDiagram,
      ...handed
        .filter((t) => t.address && !seen.has(t.address))
        .map((t) => ({
          ...t,
          role: undefined as string | undefined,
          tags: [] as string[],
          commands: [] as string[],
          own: 0,
          setNames: [] as string[],
          site,
        })),
    ];
  }, [drawn, site, handed, sets]);

  // The ticked devices that are in the list: what a press will back up,
  // which is what the button counts.
  const chosenCount = useMemo(() => targets.filter((t) => picked.has(t.address)).length, [targets, picked]);
  // The list narrowed as a filter is typed over it. A device ticked and
  // then filtered out stays ticked; "Select what is shown" makes the ticks
  // exactly what the filter shows.
  const [targetFilter, setTargetFilter] = useState('');
  const shownTargets = useMemo(() => targets.filter((t) => matchesTarget(t, targetFilter)), [targets, targetFilter]);

  // The devices the last run failed on, as the list has them now: what
  // "Back up the N that failed" backs up. One the list no longer has (a
  // crawl's hand-over is not kept when the tab is left) goes as it failed.
  const retry = useMemo(
    () =>
      retryTargets(failed, targets, (f) => ({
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
  // Devices read side by side finish in any order; shown by name.
  const savedShown = useMemo(() => byName(saved), [saved]);
  const failedShown = useMemo(() => byName(failed), [failed]);

  const refreshDevices = () => {
    void ipc
      .listBackupDevices()
      .then(setDevices)
      .catch(() => setDevices([]));
    // The newest run is the natural "after" and the one before it the
    // "before"; a choice already made is kept while it still exists.
    void ipc
      .listBackupRuns()
      .then((r) => {
        setRuns(r);
        const has = (s: string) => r.some((x) => x.stamp === s);
        setAfterRun((prev) => (prev && has(prev) ? prev : r[0]?.stamp ?? ''));
        setBeforeRun((prev) => (prev && has(prev) ? prev : r[1]?.stamp ?? ''));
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
  const sample = targets.find((t) => picked.has(t.address)) ?? targets[0];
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
      targets.some((t) => picked.has(t.address) && (t.commands?.length ?? 0) > 0));

  // Handed-over devices arrive already chosen — they were picked a moment ago
  // in the other tab, and asking again would be asking twice.
  useEffect(() => {
    if (!fromCrawl.length) return;
    // Kept here before the hand-over is acknowledged. The list of targets
    // was built from the prop, which acknowledging it empties: a device a
    // crawl found that is not drawn yet left the list at once, the button
    // went on reading "Back up 3" over nothing, and pressing it backed up
    // nothing and said nothing.
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setHanded(fromCrawl);
    setPicked(new Set(fromCrawl.map((t) => t.address)));
    onConsumed?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [fromCrawl]);

  useEffect(() => {
    watchBackupRuns();
  }, []);

  const start = (from: typeof targets = targets.filter((t) => picked.has(t.address))) => {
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
    const unlisted = retry.filter((r) => !targets.some((t) => t.address === r.address));
    if (unlisted.length) setHanded((prev) => [...prev, ...unlisted.map((r) => ({ address: r.address, name: r.name }))]);
    setPicked(new Set(retry.map((r) => r.address)));
    start(retry);
  };

  const openCaptures = (device: string) => {
    setOpenDevice(device);
    setDiff(null);
    setCompare(null);
    void ipc.deviceCaptureHistory(device).then(setCaptures).catch(() => setCaptures([]));
  };

  const runDiff = (device: string, before: string, after: string) => {
    setCompare([before, after]);
    setDiffAll(false);
    void ipc
      .diffCaptures(device, before, after)
      .then(setDiff)
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  const compareRuns = () => {
    setProblem(null);
    setComparison(null);
    setComparing(true);
    const pair = { before: beforeRun, after: afterRun };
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
        made: new Date().toISOString().slice(0, 19).replace('T', ' ') + ' UTC',
      });
      const name = `${slug(meta?.name ?? 'project')}-before-after-${comparedPair.before}-${comparedPair.after}.${format}`;
      const path = await saveExport(
        name,
        format === 'md' ? beforeAfterMarkdown(model) : beforeAfterHtml(model),
        format === 'md' ? 'text/markdown' : 'text/html',
        settings.exportFolder,
      );
      if (path) useStore.getState().setStatusMessage(t('backup.saved', { path }));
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
  /** What stops any backup from starting, whichever devices it is of. */
  const cannotStart =
    (!credentialId && (!username || !password) && !(snmpCopy && snmpCredentialId)) ||
    (snmpCopy && (!snmpCredentialId || !settings.sftpHost)) ||
    (!kinds.length && !anyShowCommand && !tablesOn) ||
    !!patternIssue;

  return (
    <div className="cv-discover">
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
          <span>Port</span>
          <input className="cv-input" type="number" value={port} disabled={busy}
            onChange={(e) => setPort(Number(e.target.value) || 22)} />
        </label>
        <label className="cv-field">
          <span>{t('backup.transport')}</span>
          <select className="cv-input" data-field="backup-transport" value={transport} disabled={busy}
            onChange={(e) => setTransport(e.target.value === 'telnet' || e.target.value === 'sshThenTelnet' ? e.target.value : 'ssh')}>
            <option value="ssh">{t('backup.transportSsh')}</option>
            <option value="sshThenTelnet" disabled={telnetOff}>{t('backup.transportFallback')}</option>
            <option value="telnet" disabled={telnetOff}>{t('backup.transportTelnet')}</option>
          </select>
          <ManagedNote policyKey="telnet" />
        </label>
      </div>
      {transport !== 'ssh' && <p className="cv-help cv-transport-warning" data-hint="backup-telnet">{t('backup.telnetWarning')}</p>}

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
            <p className={settings.sftpHost ? 'cv-help' : 'cv-problem'} data-hint="snmp-backup">
              {settings.sftpHost ? t('backup.snmpCost', { server: settings.sftpHost }) : t('backup.snmpNoServer')}
            </p>
          </>
        )}
      </div>

      <div className="cv-discover-run">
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
        {problem ? <span className="cv-discover-problem">{problem}</span>
          : status ?? `Saving to ${settings.backupFolder}`}
      </p>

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
                  onClick={() => setPicked(new Set(targets.map((t) => t.address)))}>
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
                  onClick={() => setPicked(new Set(shownTargets.map((x) => x.address)))}>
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
                    <tr key={t.address}>
                      <td>
                        <input type="checkbox" checked={picked.has(t.address)} aria-label={`Back up ${t.name}`}
                          onChange={() => setPicked((prev) => {
                            const next = new Set(prev);
                            if (next.has(t.address)) next.delete(t.address); else next.add(t.address);
                            return next;
                          })} />
                      </td>
                      <td>{t.name}</td>
                      <td className="cv-mono">{t.address}</td>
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

          {openDevice && captures.length > 0 && (
            <div className="cv-backup-captures">
              {/* Every capture, flagged against the previous of its
                  kind; the diff is drawn for the one somebody opens. */}
              <p className="cv-help">
                {captures.length > 1
                  ? t('backup.historyHint')
                  : t('backup.historyOne')}
              </p>
              <ul>
                {captures.map((c) => (
                  <li key={c.file} data-changed={c.changed === null ? 'first' : c.changed ? 'yes' : 'no'}>
                    <span className="cv-mono">{describeCapture(c.file)}</span>
                    {c.changed === true && <span className="cv-backup-badge is-changed">{t('backup.rowChanged')}</span>}
                    {c.changed === false && <span className="cv-backup-badge">{t('backup.rowUnchanged')}</span>}
                    {c.changed === null && <span className="cv-backup-badge">{t('backup.rowFirst')}</span>}
                    {c.previous && (
                      <button type="button" className="cv-btn cv-btn-small"
                        onClick={() => runDiff(openDevice, c.previous as string, c.file)}>
                        {t('backup.diffToPrevious')}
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
                  </li>
                ))}
              </ul>
            </div>
          )}

          {diff && compare && (
            <div className="cv-diff">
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
        </section>
      </div>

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
                      {describeStamp(r.stamp)} · {t('plural.device', { count: r.devices })}
                    </option>
                  ))}
                </select>
              </label>
              <label className="cv-field cv-field-narrow">
                <span>After</span>
                <select className="cv-input" value={afterRun} onChange={(e) => setAfterRun(e.target.value)}>
                  {runs.map((r) => (
                    <option key={r.stamp} value={r.stamp}>
                      {describeStamp(r.stamp)} · {t('plural.device', { count: r.devices })}
                    </option>
                  ))}
                </select>
              </label>
              <button type="button" className="cv-btn cv-btn-small" onClick={compareRuns}
                disabled={comparing || !beforeRun || !afterRun || beforeRun === afterRun}>
                {comparing ? 'Comparing…' : 'Compare runs'}
              </button>
              <label className="cv-check cv-check-inline">
                <input type="checkbox" checked={onlyChanged} onChange={(e) => setOnlyChanged(e.target.checked)} />
                Only what changed
              </label>
            </div>
            {beforeRun && beforeRun === afterRun && (
              <p className="cv-help">Pick two different runs.</p>
            )}
            {comparison && (
              <div className="cv-before-after-result">
                <p className="cv-help">
                  {comparison.length === 0
                    ? 'Neither run has any captures to compare.'
                    : `${comparison.filter((d) => d.changed > 0).length} of ${t('plural.capture', { count: comparison.length })} changed between ${describeStamp(beforeRun)} and ${describeStamp(afterRun)}.`}
                </p>
                {comparison.length > 0 && comparedPair && (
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
                {comparison
                  .filter((d) => !onlyChanged || d.changed > 0)
                  .map((d) => (
                    <details key={`${d.device}-${d.kind}`} className="cv-compared-device" open={d.changed > 0}>
                      <summary>
                        <strong>{d.device}</strong> · {KIND_LABEL[d.kind]} —{' '}
                        {d.changed === 0
                          ? 'no change'
                          : d.parts.length === 1
                            ? partStatus(d.parts[0]!)
                            : `${d.changed} of ${d.parts.length} commands differ`}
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

      {(saved.length > 0 || failed.length > 0 || notes.length > 0) && (
        <div className="cv-backup-results">
          {!busy && retry.length > 0 && (
            <div className="cv-discover-actions">
              <button type="button" className="cv-btn cv-btn-small" data-action="backup-retry-failed"
                title={t('backup.retryFailedHint')} disabled={cannotStart} onClick={retryFailed}>
                {t('backup.retryFailed', { count: retry.length })}
              </button>
            </div>
          )}
          {savedShown.map((s) => (
            <p key={s.path} className="cv-help">
              {/* Defensive: a payload that arrives without a
                  byte count must read as unknown, never throw. */}
              <span className="cv-reached">Saved</span> {s.name ?? 'device'} —{' '}
              {typeof s.bytes === 'number' ? `${s.bytes.toLocaleString()} bytes` : 'size unknown'}
              {s.unchanged && ' (unchanged since the last capture)'}
              {s.endsEarly && <span className="cv-backup-early" data-hint="ends-early"> {t('backup.savedEndsEarly')}</span>}
            </p>
          ))}
          {failedShown.map((f, i) => (
            <p key={`${f.name}-${i}`} className="cv-discover-problem">{f.name} — {f.reason}</p>
          ))}
          {/* What was said of a device that did not fail it: why something
              asked for was not taken, or was taken another way. */}
          {notes.map((n, i) => (
            <p key={`${n.address}-${i}`} className="cv-help" data-region="backup-note">{n.address}: {n.text}</p>
          ))}
        </div>
      )}
    </div>
  );
}
