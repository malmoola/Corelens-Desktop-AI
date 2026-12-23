/**
 * The Collect tab: a catalog-driven
 * collection from named devices. Before a run, the plan preview — what
 * each device was recognised as, which capability each probe set, every
 * command with the gate that let it in, its parser and the tables it
 * feeds, and every command not sent with the reason. During and after, the
 * command log with status, duration and rows, a kept reply where the
 * diagnostic was ticked, and the tables the run filled. Nothing here sends
 * a command; Rust plans and sends, and every command is read-only.
 *
 * "Collect again" repeats what a chosen run was pointed at (kept with the
 * run, logins by id) and, when that run ends, opens the plain comparison
 * with the run before it of the same scope. The built topology lists what
 * the run saw and nothing followed, each address one tick from the seeds.
 * A run starts only when a button is pressed.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { ipc, type CollectionDevice, type CollectionInput, type CollectionLogEntry, type CollectionRunDetail, type CollectionRunSummary, type CollectionScope, type CredentialInput, type ShadowLine, type TopologyBuilt, type TopologyEvidence } from '../lib/ipc';
import { againInput, comparableRun, leavesALimit, previousRunOfSameScope, publicRangesOf, waitsForThePerson, withoutPublicRanges } from '../lib/collectAgain';
import { withSeeds } from '../lib/leftOut';
import { UnreachedList } from './UnreachedList';
import { useStore } from '../state/store';
import { watchCollectionRuns } from '../lib/collectionRun';
import { CollectionRunDiff } from './CollectionRunDiff';
import { IntentPanel, type IntentFocus } from './IntentPanel';
import { WhatIfPanel } from './WhatIfPanel';
import { MigrateSection } from './MigrateDialog';
import { RunTimeline } from './RunTimeline';
import { saveExport } from '../lib/exports';
import { topologyCsv, topologyJson, topologyMarkdown } from '../lib/topologyExport';
import { cables, graphSummaryLine, managedRelations, waysOut } from '../lib/collectionGraph';
import { useSessionEngineSwitch } from '../lib/sessionEngineSwitch';
import { olderSshForRun, type OlderSshChoice } from '../lib/olderSsh';
import type { collectorPace } from '../lib/runPace';
import { SavedCredentialSelect } from './CredentialPicker';
import { LastResortLinks } from './LastResortLinks';

// The hosts too — Linux and Proxmox (`hosts`), ESXi, Windows.
const PLATFORMS = ['cisco_ios', 'cisco_nxos', 'cisco_iosxr', 'arista_eos', 'juniper_junos', 'fortios', 'panos', 'aoscx', 'aoss', 'cisco_asa', 'cisco_wlc_aireos', 'hosts', 'esxi', 'windows'];
const ROLES = ['switch', 'router', 'firewall', 'wlc', 'host'];

/** Nothing named and nothing forbidden: the form used by itself. */
const NO_OLDER_SSH: OlderSshChoice = { addresses: '', forbidOthers: false };

/** How many rows said so, and each of them one click away: its note and the command it came from. */
function EvidenceCell({ evidence }: { evidence: TopologyEvidence[] }) {
  return (
    <td><details><summary>{evidence.length}</summary><ul>{evidence.map((e, j) => <li key={j} className="cv-mono">{e.note} — {e.command}</li>)}</ul></details></td>
  );
}

/** `sessionEngineOverride`: the session engine for this run that Discover's
 *  Advanced step offers, sent with this form's runs too, so one choice
 *  governs both. `olderSsh`: the Discover form's addresses offered the
 *  older SSH algorithms at once and its tick that forbids them for every
 *  other device, which hold for this form's runs as well. `pace`: the
 *  retries of a login or command that timed out, the gaps between logins
 *  and the pause between commands set under Advanced, for both forms. */
export function CollectionPanel({ sessionEngineOverride, olderSsh = NO_OLDER_SSH, pace = {} }: { sessionEngineOverride?: 'rust' | 'sidecar'; olderSsh?: OlderSshChoice; pace?: ReturnType<typeof collectorPace> } = {}) {
  // The project by its id: its details are a new object after every save,
  // and a save is no reason to list the runs or read the settings again.
  const projectId = useStore((s) => s.meta?.id);
  // A run that ended wherever it was started: from Discover, by an assistant.
  const runsEnded = useStore((s) => s.runsEnded);
  const [targets, setTargets] = useState('');
  const [port, setPort] = useState(22);
  const [osHint, setOsHint] = useState('');
  const [role, setRole] = useState('');
  const [credentialId, setCredentialId] = useState<string | undefined>();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [enable, setEnable] = useState('');
  const [lightOnly, setLightOnly] = useState(false);
  const [keepDiagnostic, setKeepDiagnostic] = useState(false);
  // What a host refused last time is not asked again, unless ticked.
  const [askAgain, setAskAgain] = useState(false);
  // The REST side — a device's own API, or the FMC that manages an FTD.
  const [apiCredentialId, setApiCredentialId] = useState<string | undefined>();
  const [fmcHost, setFmcHost] = useState('');
  // SNMP, only for a device whose SSH session could not be opened.
  const [snmpCredentialId, setSnmpCredentialId] = useState<string | undefined>();
  // The run — whether one is going, its live log, and which one just
  // finished — lives in the store, so a tab change loses nothing.
  const collectionRun = useStore((s) => s.collectionRun);
  const busy = collectionRun.busy;
  const live = collectionRun.live;
  const setBusy = (b: boolean) => useStore.getState().setCollectionRun({ busy: b });
  const [problem, setProblem] = useState<string | null>(null);
  const [runs, setRuns] = useState<CollectionRunSummary[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  // A change opened from the timeline: its run into focus, and the intent checks on it.
  const [intentFocus, setIntentFocus] = useState<IntentFocus | null>(null);
  const openIntent = useCallback((run: string, assertion: string) => {
    setSelected(run);
    setIntentFocus((f) => ({ run, assertion, seq: (f?.seq ?? 0) + 1 }));
  }, []);
  const [detail, setDetail] = useState<CollectionRunDetail | null>(null);
  const [device, setDevice] = useState<string | null>(null);
  const [raw, setRaw] = useState<{ cmd: string; text: string } | null>(null);
  const [table, setTable] = useState<string | null>(null);
  const [rows, setRows] = useState<Record<string, unknown>[]>([]);
  const [importFolder, setImportFolder] = useState('');
  const [shadow, setShadow] = useState(false);
  // The two session engines compared on one run: a second login to every
  // device. Ticked for a run, never kept.
  const [sessionShadow, setSessionShadow] = useState(false);
  // Offered only where the switch (Settings → Session engines, or the
  // start-up variable) lets the Rust session engine be compared; with it
  // off, a tick already made asks for nothing.
  const enginesOn = useSessionEngineSwitch();
  // The topology built from the selected run, and the review toggles.
  const [topo, setTopo] = useState<TopologyBuilt | null>(null);
  const [building, setBuilding] = useState(false);
  const [collapseBundles, setCollapseBundles] = useState(true);
  const [collapseStacks, setCollapseStacks] = useState(true);
  const [placeholders, setPlaceholders] = useState(true);
  const [minConfidence, setMinConfidence] = useState(0);
  const [vlanFilter, setVlanFilter] = useState('');
  const [vrfFilter, setVrfFilter] = useState('');
  const [shadowLines, setShadowLines] = useState<ShadowLine[]>([]);
  // Collect again: what an earlier run was pointed at, kept for the next
  // Start when its login has to be typed; and the comparison it opens.
  const [againScope, setAgainScope] = useState<{ run: string; scope: CollectionScope } | null>(null);
  const [againNote, setAgainNote] = useState<string | null>(null);
  const [compareRequest, setCompareRequest] = useState<{ before: string; after: string; seq: number } | null>(null);

  /** Lists the runs again; with `compareAfter`, then compares that run with the one before it of the same scope. */
  const refreshRuns = useCallback((compareAfter?: string) => {
    if (!projectId) return;
    void ipc.listCollectionRuns(projectId).then((listed) => {
      setRuns(listed);
      if (!compareAfter) return;
      const after = listed.find((r) => r.id === compareAfter);
      if (after && !comparableRun(after)) { setAgainNote(t('collect.again.notCompared', { run: compareAfter })); return; }
      const before = previousRunOfSameScope(listed, compareAfter);
      if (!before) { setAgainNote(t('collect.again.noEarlier', { run: compareAfter })); return; }
      setAgainNote(t('collect.again.compared', { before: before.id, after: compareAfter }));
      setCompareRequest((c) => ({ before: before.id, after: compareAfter, seq: (c?.seq ?? 0) + 1 }));
    }).catch(() => setRuns([]));
    void ipc.shadowReport(projectId).then(setShadowLines).catch(() => setShadowLines([]));
  }, [projectId]);

  // The shadow flag is a project setting, so it is on for every run of the project until turned off.
  useEffect(() => {
    if (!projectId) return;
    void ipc.getSettings().then((s) => setShadow(s.collectorShadow === 'true')).catch(() => setShadow(false));
  }, [projectId]);

  const toggleShadow = (on: boolean) => {
    setShadow(on);
    void ipc.setSetting('collectorShadow', on ? 'true' : null).catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  useEffect(() => {
    refreshRuns();
  }, [refreshRuns, runsEnded]);

  useEffect(() => {
    if (!selected) {
      // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
      setDetail(null);
      return;
    }
    setTopo(null);
    void ipc.collectionRun(selected).then((d) => {
      // A run with no device list is no run to show: the view lives under
      // Discover's Advanced step now, beside a crawl that may still
      // be running, and one bad answer must not take the whole dock down.
      const run = d && Array.isArray((d as { devices?: unknown }).devices) ? d : null;
      setDetail(run);
      setDevice(run?.devices[0]?.deviceId ?? null);
      setTable(null);
      setRows([]);
      setRaw(null);
    }).catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  }, [selected]);

  // The watcher hears every run, panel or no panel; the panel reacts to a
  // run that finished — whenever it is mounted, even if that is later.
  useEffect(() => { watchCollectionRuns(); }, []);
  useEffect(() => {
    if (!collectionRun.finished) return;
    const id = collectionRun.finished;
    // A run collected again is compared with the run before it of the same scope.
    const again = useStore.getState().collectionRun.again;
    const compareIt = again === id || again === true;
    useStore.getState().setCollectionRun(compareIt ? { finished: null, again: null } : { finished: null });
    refreshRuns(compareIt ? id : undefined);
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setSelected(id);
  }, [collectionRun.finished, refreshRuns]);

  /** Sends one run. `again`: it repeats an earlier run's scope, and is compared when it ends. */
  const launch = (input: CollectionInput, login: CredentialInput | undefined, again: boolean) => {
    setProblem(null);
    useStore.getState().setCollectionRun({ live: [], busy: true, finished: null, again: again ? true : null });
    void ipc.startCollection(input, login)
      .then((id) => {
        if (again && useStore.getState().collectionRun.again === true) useStore.getState().setCollectionRun({ again: id });
      })
      .catch((e: unknown) => { useStore.getState().setCollectionRun({ busy: false, again: null }); setProblem(e instanceof Error ? e.message : String(e)); });
  };

  const start = (planOnly: boolean) => {
    if (!projectId) { setProblem(t('collect.needProject')); return; }
    if (!credentialId && !username.trim()) { setProblem(t('collect.needLogin')); return; }
    const form: CollectionInput = { projectId, targets, port, osHint: osHint || undefined, roleOverride: role || undefined, planOnly, lightOnly, credentialId: credentialId || undefined, keepDiagnostic, askAgain, apiCredentialId: apiCredentialId || undefined, fmcHost: fmcHost.trim() || undefined, snmpCredentialId: snmpCredentialId || undefined, sessionShadow: (enginesOn && sessionShadow) || undefined, sessionEngineOverride: enginesOn ? sessionEngineOverride : undefined, ...olderSshForRun(olderSsh, againScope?.scope), ...pace };
    // Collecting again: what the form cannot show (how far to follow, the
    // subnets, the saved-login rules) comes from the earlier run's scope.
    const input = againScope ? { ...againScope.scope, ...form } : form;
    if (againScope && !planOnly) { setAgainScope(null); setAgainNote(null); }
    launch(input, credentialId ? undefined : { username, password, enablePassword: enable || undefined }, !!againScope && !planOnly);
  };

  const selectedRun = useMemo(() => runs.find((r) => r.id === selected) ?? null, [runs, selected]);
  /** The chosen run's scope collected again: one press with a saved login; with a typed one, the form filled for it to be typed. */
  const collectAgain = () => {
    const run = selectedRun;
    if (!projectId || !run?.scope) return;
    const s = run.scope;
    setTargets(s.targets);
    setPort(s.port || 22);
    setOsHint(s.osHint ?? '');
    setRole(s.roleOverride ?? '');
    setLightOnly(!!s.lightOnly);
    setCredentialId(s.credentialId);
    setApiCredentialId(s.apiCredentialId);
    setFmcHost(s.fmcHost ?? '');
    setSnmpCredentialId(s.snmpCredentialId);
    // Nothing is sent in one press where the login has to be typed again,
    // or where the run was let into a public range: the form then holds
    // the scope, says which ranges, and waits for Start collection.
    const waits = waitsForThePerson(s);
    if (waits) {
      setAgainScope({ run: run.id, scope: s });
      setProblem(null);
      setAgainNote(
        waits.typeLogin
          ? t('collect.again.typeLogin', { run: run.id }) + (waits.publicRanges.length ? ` ${t('collect.again.alsoPublic')}` : '')
          : t('collect.again.heldForPublic', { run: run.id }),
      );
      return;
    }
    setAgainScope(null);
    setAgainNote(null);
    launch({ ...againInput(s, projectId, { keepDiagnostic, askAgain }), ...olderSshForRun(olderSsh, s), ...pace, sessionEngineOverride: enginesOn ? sessionEngineOverride : undefined }, undefined, true);
  };

  /** The public ranges the scope waiting for Start collection would let the run into. */
  const againPublic = useMemo(() => (againScope ? publicRangesOf(againScope.scope) : []), [againScope]);
  /** The waiting scope without them: the run then stays inside its other subnets. */
  const leavePublicOut = () => {
    if (!againScope) return;
    setAgainScope({ run: againScope.run, scope: withoutPublicRanges(againScope.scope) });
    setAgainNote(t('collect.again.publicLeft', { ranges: againPublic.join(', '), run: againScope.run }));
  };

  const doImport = () => {
    if (!projectId) { setProblem(t('collect.needProject')); return; }
    setProblem(null);
    setBusy(true);
    void ipc.importCaptures(projectId, importFolder.trim()).then((id) => { setBusy(false); refreshRuns(); setSelected(id); }).catch((e: unknown) => { setBusy(false); setProblem(e instanceof Error ? e.message : String(e)); });
  };

  const buildTopology = () => {
    if (!selected) return;
    setBuilding(true);
    setProblem(null);
    void ipc
      .collectionTopology(selected, { collapseBundles, collapseStacks, placeholders, minConfidence, vlan: vlanFilter.trim() || undefined, vrf: vrfFilter.trim() || undefined })
      .then(setTopo)
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)))
      .finally(() => setBuilding(false));
  };

  /** The built topology, written beside the project's other exports. */
  const exportTopology = (ext: 'json' | 'csv' | 'md') => {
    if (!topo || !selected) return;
    const body = ext === 'json' ? topologyJson(topo.graph) : ext === 'csv' ? topologyCsv(topo.graph) : topologyMarkdown(topo.graph, selected);
    const mime = ext === 'json' ? 'application/json' : ext === 'csv' ? 'text/csv' : 'text/markdown';
    void saveExport(`topology-${selected}.${ext}`, body, mime, useStore.getState().settings.exportFolder)
      .then(() => setProblem(null))
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  const reviewTopology = () => {
    if (!topo || !selected) return;
    useStore.getState().setPendingCrawlResult({ devices: topo.devices, notVisited: topo.notVisited, label: t('collect.handedOver', { run: selected, devices: t('plural.device', { count: topo.devices.length }) }), leftOut: topo.leftOut });
    useStore.getState().requestPanelTab('crawl');
  };

  const nameOf = (id: string) => topo?.graph.nodes.find((n) => n.id === id)?.name ?? id;
  // What the graph holds that is no cable, listed apart from the links.
  const topoWaysOut = useMemo(() => (topo ? waysOut(topo.graph) : []), [topo]);
  const topoManaged = useMemo(() => (topo ? managedRelations(topo.graph) : []), [topo]);

  const showTable = (name: string) => {
    if (!selected) return;
    setTable(name);
    void ipc.collectionTable(selected, name, device ?? undefined).then(setRows).catch(() => setRows([]));
  };

  const showRaw = (entry: CollectionLogEntry) => {
    if (!selected || !entry.rawRef) return;
    void ipc.collectionRaw(selected, entry.rawRef).then((text) => setRaw({ cmd: entry.cmd, text })).catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  const current: CollectionDevice | undefined = useMemo(() => detail?.devices.find((d) => d.deviceId === device), [detail, device]);
  const log = useMemo(() => (detail?.log ?? []).filter((l) => !device || l.deviceId === device), [detail, device]);
  // The timeline reloads when a run comes, goes or changes status: a run
  // listed while running is checkable once it has finished.
  const runsKey = useMemo(() => runs.map((r) => `${r.id}:${r.status}:${r.finishedMs ?? ''}`).join('|'), [runs]);
  const columns = useMemo(() => {
    const seen = new Set<string>();
    for (const r of rows) for (const k of Object.keys(r)) if (!k.startsWith('_')) seen.add(k);
    return [...seen];
  }, [rows]);

  return (
    <div className="cv-pathtrace cv-collect" data-region="collect">
      <p className="cv-help">{t('collect.help')}</p>
      <div className="cv-discover-form">
        <label className="cv-field">
          <span>{t('collect.targets')}</span>
          <textarea className="cv-input cv-mono" data-field="collect-targets" rows={3} value={targets} spellCheck={false} placeholder={'192.0.2.10\n192.0.2.11'} onChange={(e) => setTargets(e.target.value)} />
          <span className="cv-field-hint">{t('collect.targetsHint')}</span>
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('collect.port')}</span>
          <input className="cv-input cv-mono" type="number" min={1} max={65535} value={port} onChange={(e) => setPort(Number(e.target.value) || 22)} />
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('collect.osHint')}</span>
          <select className="cv-input" value={osHint} onChange={(e) => setOsHint(e.target.value)}>
            <option value="">{t('collect.osHintAny')}</option>
            {PLATFORMS.map((p) => <option key={p} value={p}>{p}</option>)}
          </select>
        </label>
        <label className="cv-field cv-field-narrow">
          <span>{t('collect.role')}</span>
          <select className="cv-input" value={role} onChange={(e) => setRole(e.target.value)}>
            <option value="">{t('collect.roleAuto')}</option>
            {ROLES.map((r) => <option key={r} value={r}>{r}</option>)}
          </select>
        </label>
        <SavedCredentialSelect kind="ssh" label={t('collect.credential')} value={credentialId} onChange={setCredentialId} />
        {!credentialId && (
          <>
            <label className="cv-field cv-field-narrow">
              <span>{t('collect.username')}</span>
              <input className="cv-input cv-mono" value={username} autoComplete="off" onChange={(e) => setUsername(e.target.value)} />
            </label>
            <label className="cv-field cv-field-narrow">
              <span>{t('collect.password')}</span>
              <input className="cv-input cv-mono" type="password" value={password} autoComplete="off" onChange={(e) => setPassword(e.target.value)} />
            </label>
            <label className="cv-field cv-field-narrow">
              <span>{t('collect.enable')}</span>
              <input className="cv-input cv-mono" type="password" value={enable} autoComplete="off" onChange={(e) => setEnable(e.target.value)} />
            </label>
          </>
        )}
        <SavedCredentialSelect kind="api" label={t('collect.apiCredential')} value={apiCredentialId} onChange={setApiCredentialId} />
        <label className="cv-field cv-field-narrow">
          <span>{t('collect.fmcHost')}</span>
          <input className="cv-input cv-mono" value={fmcHost} spellCheck={false} placeholder="192.0.2.5" onChange={(e) => setFmcHost(e.target.value)} />
        </label>
        <SavedCredentialSelect kind="snmp" label={t('collect.snmpCredential')} value={snmpCredentialId} onChange={setSnmpCredentialId} />
        <label className="cv-check"><input type="checkbox" checked={lightOnly} onChange={(e) => setLightOnly(e.target.checked)} /> {t('collect.lightOnly')}</label>
        <label className="cv-check"><input type="checkbox" checked={keepDiagnostic} onChange={(e) => setKeepDiagnostic(e.target.checked)} /> {t('collect.keepDiagnostic')}</label>
        <label className="cv-check" title={t('collect.askAgainHint')}><input type="checkbox" checked={askAgain} onChange={(e) => setAskAgain(e.target.checked)} /> {t('collect.askAgain')}</label>
        <label className="cv-check"><input type="checkbox" checked={shadow} onChange={(e) => toggleShadow(e.target.checked)} /> {t('collect.shadow')}</label>
        {enginesOn && <label className="cv-check"><input type="checkbox" data-field="session-shadow" checked={sessionShadow} onChange={(e) => setSessionShadow(e.target.checked)} /> {t('collect.sessionShadow')}</label>}
        {enginesOn && sessionShadow && <p className="cv-help" data-hint="session-shadow-logins">{t('collect.sessionShadowLogins')}</p>}
        <button type="button" className="cv-btn" disabled={busy || !targets.trim()} onClick={() => start(true)}>{t('collect.preview')}</button>
        <button type="button" className="cv-btn cv-btn-start" disabled={busy || !targets.trim()} onClick={() => start(false)}>{busy ? t('collect.running') : t('collect.start')}</button>
        {busy && <button type="button" className="cv-btn" onClick={() => void ipc.cancelCollection()}>{t('collect.stop')}</button>}
        {againScope && (
          <p className="cv-help" data-hint="collect-again-pending">
            {t('collect.again.pending', { run: againScope.run })}{' '}
            <button type="button" className="cv-btn cv-btn-small" data-action="again-forget" onClick={() => { setAgainScope(null); setAgainNote(null); }}>{t('collect.again.forget')}</button>
          </p>
        )}
        {againScope && againPublic.length > 0 && (
          <p className="cv-help" data-hint="collect-again-public">
            {t('collect.again.public', { count: againPublic.length, ranges: againPublic.join(', '), run: againScope.run })}{' '}
            {leavesALimit(againScope.scope) && (
              <button type="button" className="cv-btn cv-btn-small" data-action="again-leave-public" onClick={leavePublicOut}>{t('collect.again.leavePublic', { count: againPublic.length })}</button>
            )}
          </p>
        )}
      </div>
      <div className="cv-discover-form">
        <label className="cv-field">
          <span>{t('collect.importFolder')}</span>
          <input className="cv-input cv-mono" value={importFolder} spellCheck={false} onChange={(e) => setImportFolder(e.target.value)} />
          <span className="cv-field-hint">{t('collect.importHint')}</span>
        </label>
        <button type="button" className="cv-btn" disabled={busy || !importFolder.trim()} onClick={doImport}>{t('collect.import')}</button>
      </div>
      {problem && <p className="cv-problem">{problem}</p>}
      {live.length > 0 && (
        <section data-region="collect-live">
          <h3>{t('collect.live')}</h3>
          <ul className="cv-collect-live">{live.map((l, i) => <li key={i}>{l}</li>)}</ul>
        </section>
      )}
      <section data-region="collect-runs">
        <h3>{t('collect.runs')}</h3>
        {runs.length === 0 ? <p className="cv-help">{t('collect.noRuns')}</p> : (
          <select className="cv-input" value={selected ?? ''} onChange={(e) => setSelected(e.target.value || null)} aria-label={t('collect.runs')}>
            <option value="">—</option>
            {runs.map((r) => <option key={r.id} value={r.id}>{new Date(r.startedMs).toLocaleString()} · {r.source} · {r.status}{r.planOnly ? ' · plan' : ''} · {r.devices}</option>)}
          </select>
        )}
        {selectedRun && (
          <button
            type="button"
            className="cv-btn"
            data-action="collect-again"
            disabled={busy || !selectedRun.scope || selectedRun.status === 'running'}
            title={selectedRun.scope ? t('collect.again.title') : t('collect.again.noScope')}
            onClick={collectAgain}
          >
            {t('collect.again')}
          </button>
        )}
        {againNote && <p className="cv-help" data-hint="collect-again">{againNote}</p>}
      </section>
      {projectId && <RunTimeline projectId={projectId} selected={selected} onSelect={setSelected} reloadKey={runsKey} onOpenIntent={openIntent} compare={compareRequest} />}
      <section data-region="collect-shadow">
        <h3>{t('collect.shadowReport')}</h3>
        <p className="cv-help">{t('collect.shadowHelp')}</p>
        {shadowLines.length === 0 ? <p className="cv-help">{t('collect.shadowNone')}</p> : (
          <table className="cv-tr-table">
            <thead><tr><th>{t('collect.os')}</th><th>{t('collect.step')}</th><th>{t('collect.compared')}</th><th>{t('collect.mismatches')}</th><th>{t('collect.errors')}</th><th>{t('collect.firstDifference')}</th></tr></thead>
            <tbody>
              {shadowLines.map((l) => (
                <tr key={`${l.os}-${l.cmd}`} className={l.mismatches + l.errors > 0 ? 'is-warning' : ''}>
                  <td>{l.os}</td><td className="cv-mono">{l.cmd}</td><td>{l.compared}</td><td>{l.mismatches}</td><td>{l.errors}</td><td className="cv-mono">{l.lastDetail ?? ''}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
      <IntentPanel runs={runs} selected={selected} onSelect={setSelected} focus={intentFocus} />
      <WhatIfPanel runs={runs} selected={selected} />
      <MigrateSection runs={runs} />
      {detail && (
        <>
          <section data-region="collect-devices">
            <h3>{t('collect.devices')}</h3>
            <table className="cv-tr-table">
              <thead><tr><th>{t('collect.device')}</th><th>{t('collect.os')}</th><th>{t('collect.role')}</th><th>{t('collect.caps')}</th><th>{t('collect.failure')}</th></tr></thead>
              <tbody>
                {detail.devices.map((d) => (
                  <tr
                    key={d.deviceId}
                    className={d.deviceId === device ? 'is-selected' : ''}
                    tabIndex={0}
                    onClick={() => { setDevice(d.deviceId); setTable(null); setRows([]); }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') { e.preventDefault(); setDevice(d.deviceId); setTable(null); setRows([]); }
                    }}
                  >
                    <td className="cv-mono">{d.host}</td>
                    <td>{d.os ?? '—'}</td>
                    <td>{d.role ?? '—'}</td>
                    <td>{d.caps.join(', ')}</td>
                    <td>{d.failure ?? t('collect.ok')}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
          {current?.plan && (
            <section data-region="collect-plan">
              <h3>{t('collect.plan')} — {current.host}</h3>
              <p className="cv-help">{t('collect.planSteps', { count: current.plan.steps.length })}, {t('collect.planSkipped', { count: current.plan.skipped.length })}</p>
              <table className="cv-tr-table">
                <thead><tr><th>{t('collect.step')}</th><th>{t('collect.gate')}</th><th>{t('collect.parser')}</th><th>{t('collect.feeds')}</th><th>{t('collect.weight')}</th><th>{t('collect.verified')}</th></tr></thead>
                <tbody>
                  {current.plan.steps.map((s, i) => (
                    <tr key={`${s.id}-${i}`}>
                      <td className="cv-mono">{s.cmd}{s.context ? ` [${s.context[1]}]` : ''}</td>
                      <td className="cv-mono">{s.gate}</td>
                      <td className="cv-mono">{s.parser}</td>
                      <td>{s.feeds.join(', ')}</td>
                      <td>{s.weight}</td>
                      <td title={s.verified === 'unverified' ? t('collect.unverifiedNote') : undefined}>{s.verified}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              {current.plan.skipped.length > 0 && (
                <details className="cv-crawl-table">
                  <summary>{t('collect.skipped')} ({current.plan.skipped.length})</summary>
                  <table className="cv-tr-table">
                    <thead><tr><th>{t('collect.step')}</th><th>{t('collect.reason')}</th></tr></thead>
                    <tbody>{current.plan.skipped.map((s, i) => <tr key={`${s.id}-${i}`}><td className="cv-mono">{s.cmd}</td><td>{s.reason}</td></tr>)}</tbody>
                  </table>
                </details>
              )}
            </section>
          )}
          {log.length > 0 && (
            <section data-region="collect-log">
              <h3>{t('collect.log')}</h3>
              <table className="cv-tr-table">
                <thead><tr><th>{t('collect.step')}</th><th>{t('collect.context')}</th><th>{t('collect.status')}</th><th>{t('collect.rows')}</th><th>{t('collect.duration')}</th><th>{t('collect.verified')}</th><th>{t('collect.shadowColumn')}</th><th>{t('collect.raw')}</th></tr></thead>
                <tbody>
                  {log.map((l) => (
                    <tr key={`${l.deviceId}-${l.seq}`} className={l.status === 'ok' ? '' : 'is-warning'}>
                      <td className="cv-mono">{l.cmd}</td>
                      <td>{l.contextName ?? '—'}</td>
                      <td>{l.status}{l.error ? ` — ${l.error}` : ''}</td>
                      <td>{l.rows}</td>
                      <td>{l.durationMs} ms</td>
                      <td>{l.verified ?? ''}</td>
                      <td title={l.shadowDetail ?? undefined} className={l.shadow === 'mismatch' || l.shadow === 'error' ? 'is-warning' : ''}>{l.shadow ?? (l.engine === 'rust' ? 'rust' : '')}</td>
                      <td>{l.rawRef ? <button type="button" className="cv-btn cv-btn-small" onClick={() => showRaw(l)}>{t('collect.showRaw')}</button> : t('collect.noRaw')}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </section>
          )}
          {raw && (
            <section data-region="collect-raw">
              <h3>{raw.cmd}</h3>
              <pre className="cv-mono cv-collect-raw">{raw.text}</pre>
            </section>
          )}
          {selected && <CollectionRunDiff runs={runs} selected={selected} />}
          <section data-region="collect-topology">
            <h3>{t('collect.topology')}</h3>
            <p className="cv-help">{t('collect.topologyHelp')}</p>
            <div className="cv-discover-form">
              <label className="cv-check"><input type="checkbox" checked={collapseBundles} onChange={(e) => setCollapseBundles(e.target.checked)} /> {t('collect.collapseBundles')}</label>
              <label className="cv-check"><input type="checkbox" checked={collapseStacks} onChange={(e) => setCollapseStacks(e.target.checked)} /> {t('collect.collapseStacks')}</label>
              <label className="cv-check"><input type="checkbox" checked={placeholders} onChange={(e) => setPlaceholders(e.target.checked)} /> {t('collect.placeholders')}</label>
              <label className="cv-field cv-field-narrow">
                <span>{t('collect.minConfidence')}</span>
                <select className="cv-input" value={String(minConfidence)} onChange={(e) => setMinConfidence(Number(e.target.value))}>
                  <option value="0">{t('collect.confidenceAll')}</option>
                  <option value="0.7">{t('collect.confidenceSeen')}</option>
                  <option value="1">{t('collect.confidenceBoth')}</option>
                </select>
              </label>
              <label className="cv-field cv-field-narrow"><span>{t('collect.vlan')}</span><input className="cv-input cv-mono" value={vlanFilter} onChange={(e) => setVlanFilter(e.target.value)} /></label>
              <label className="cv-field cv-field-narrow"><span>{t('collect.vrf')}</span><input className="cv-input cv-mono" value={vrfFilter} onChange={(e) => setVrfFilter(e.target.value)} /></label>
              <button type="button" className="cv-btn" disabled={building} onClick={buildTopology}>{building ? t('collect.building') : t('collect.build')}</button>
              {topo && <button type="button" className="cv-btn cv-btn-start" onClick={reviewTopology}>{t('collect.review')}</button>}
              {topo && selected && (
                <span data-region="collect-topology-export">
                  <button type="button" className="cv-btn cv-btn-small" onClick={() => exportTopology('json')}>{t('cpath.exportJson')}</button>
                  <button type="button" className="cv-btn cv-btn-small" onClick={() => exportTopology('csv')}>{t('cpath.exportCsv')}</button>
                  <button type="button" className="cv-btn cv-btn-small" onClick={() => exportTopology('md')}>{t('cpath.exportMarkdown')}</button>
                </span>
              )}
            </div>
            {projectId && <LastResortLinks projectId={projectId} onProblem={setProblem} />}
            {topo && (
              <>
                <p className="cv-help" data-region="collect-topology-summary">
                  {graphSummaryLine(topo.graph)}
                </p>
                <UnreachedList key={topo.crawlRunId} place="collect" left={topo.leftOut} onAdd={(addresses) => setTargets((was) => withSeeds(was, addresses))} />
                {topo.graph.findings.length > 0 && (
                  <div data-region="collect-topology-findings">
                    <h4>{t('collect.findings')}</h4>
                    <ul>{topo.graph.findings.map((f, i) => <li key={i} className="is-warning">{f.note}</li>)}</ul>
                  </div>
                )}
                <h4>{t('collect.links')}</h4>
                <table className="cv-tr-table" data-region="collect-topology-links">
                  <thead><tr><th>{t('collect.linkFrom')}</th><th>{t('collect.linkTo')}</th><th>{t('collect.kind')}</th><th>{t('collect.confidence')}</th><th>{t('collect.evidence')}</th></tr></thead>
                  <tbody>
                    {cables(topo.graph).map((l, i) => (
                      <tr key={i} className={`cv-confidence-${String(l.confidence).replace('.', '')}${l.kind === 'inferred_mac' || l.kind === 'fdb' ? ' is-inferred' : ''}`}>
                        <td>{nameOf(l.a.node)} <span className="cv-mono">{l.a.port ?? ''}</span></td>
                        <td>{nameOf(l.b.node)} <span className="cv-mono">{l.b.port ?? ''}</span>{l.bundle ? ` (${l.bundle.members.length})` : ''}</td>
                        <td data-kind={l.kind}>{l.kind === 'manual' ? t('collect.kindManual') : l.kind === 'description' ? t('collect.kindDescription') : l.kind}{l.both_directions ? ' ⇄' : ''}</td>
                        <td>{l.confidence.toFixed(1)}</td>
                        <EvidenceCell evidence={l.evidence} />
                      </tr>
                    ))}
                  </tbody>
                </table>
                {topoWaysOut.length > 0 && (
                  <details className="cv-crawl-table" data-region="collect-topology-ways-out" open>
                    <summary>{t('collect.waysOut')} ({topoWaysOut.length})</summary>
                    <p className="cv-help">{t('collect.waysOutNote')}</p>
                    <table className="cv-tr-table">
                      <thead><tr><th>{t('collect.linkFrom')}</th><th>{t('collect.wayOutNextHop')}</th><th>{t('collect.evidence')}</th></tr></thead>
                      <tbody>
                        {topoWaysOut.map((w, i) => (
                          <tr key={i}>
                            <td>{w.device} <span className="cv-mono">{w.port ?? ''}</span></td>
                            <td className="cv-mono">{w.address}</td>
                            <EvidenceCell evidence={w.evidence} />
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </details>
                )}
                {topoManaged.length > 0 && (
                  <details className="cv-crawl-table" data-region="collect-topology-managed" open>
                    <summary>{t('collect.managed')} ({topoManaged.length})</summary>
                    <p className="cv-help">{t('collect.managedNote')}</p>
                    <table className="cv-tr-table">
                      <thead><tr><th>{t('collect.managedController')}</th><th>{t('collect.managedDevice')}</th><th>{t('collect.managedHow')}</th><th>{t('collect.managedVia')}</th><th>{t('collect.evidence')}</th></tr></thead>
                      <tbody>
                        {topoManaged.map((m, i) => (
                          <tr key={i} data-kind={m.kind}>
                            <td>{m.controller}</td>
                            <td>{m.device}</td>
                            <td>{m.how}</td>
                            <td className="cv-mono">{m.via ?? ''}</td>
                            <EvidenceCell evidence={m.evidence} />
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </details>
                )}
                {topo.graph.l3.length > 0 && (
                  <details className="cv-crawl-table">
                    <summary>{t('collect.l3')} ({topo.graph.l3.length})</summary>
                    <table className="cv-tr-table">
                      <tbody>{topo.graph.l3.map((a, i) => <tr key={i}><td>{nameOf(a.a)} {a.a_if ?? ''}</td><td>{nameOf(a.b)} {a.b_if ?? ''}</td><td className="cv-mono">{a.subnet}</td><td>{a.confirmed_by.join(', ') || '—'}</td><td>{a.confidence.toFixed(1)}</td></tr>)}</tbody>
                    </table>
                  </details>
                )}
                {(topo.graph.l3_segments ?? []).length > 0 && (
                  <details className="cv-crawl-table" data-region="collect-topology-segments">
                    <summary>{t('collect.l3Segments')} ({(topo.graph.l3_segments ?? []).length})</summary>
                    <p className="cv-help">{t('collect.l3SegmentsNote')}</p>
                    <table className="cv-tr-table">
                      <tbody>{(topo.graph.l3_segments ?? []).map((s, i) => <tr key={i}><td className="cv-mono">{s.subnet}{s.vrf ? ` (${s.vrf})` : ''}</td><td>{s.members.map((m) => `${nameOf(m.node)} ${m.iface ?? ''} ${m.ip}`.replace(/\s+/g, ' ').trim()).join(', ')}</td></tr>)}</tbody>
                    </table>
                  </details>
                )}
                {(topo.graph.unplaced ?? []).length > 0 && (
                  <details className="cv-crawl-table" data-region="collect-topology-unplaced">
                    <summary>{t('collect.unplaced')} ({(topo.graph.unplaced ?? []).length})</summary>
                    <p className="cv-help">{t('collect.unplacedNote')}</p>
                    <table className="cv-tr-table">
                      <thead><tr><th>{t('collect.export.mac')}</th><th>{t('collect.export.address')}</th><th>{t('collect.export.seenOn')}</th></tr></thead>
                      <tbody>{(topo.graph.unplaced ?? []).map((u) => <tr key={u.mac}><td className="cv-mono">{u.mac}</td><td className="cv-mono">{u.ip ?? ''}</td><td>{u.seen_on.map(([sw, port]) => `${nameOf(sw)} ${port}`).join(', ')}</td></tr>)}</tbody>
                    </table>
                  </details>
                )}
                {topo.graph.overlays.length > 0 && (
                  <details className="cv-crawl-table">
                    <summary>{t('collect.overlays')} ({topo.graph.overlays.length})</summary>
                    <p className="cv-help">{t('collect.overlaysNote')}</p>
                    <table className="cv-tr-table">
                      <tbody>{topo.graph.overlays.map((o, i) => <tr key={i}><td>{nameOf(o.a)}</td><td>{o.b ? nameOf(o.b) : (o.remote_ip ?? '')}</td><td>{o.kind}</td><td className="cv-mono">{o.name ?? ''}</td></tr>)}</tbody>
                    </table>
                  </details>
                )}
              </>
            )}
          </section>
          <section data-region="collect-tables">
            <h3>{t('collect.tables')}</h3>
            <div className="cv-collect-tables">
              {detail.tables.filter(([, n]) => n > 0).map(([name, n]) => (
                <button key={name} type="button" className={`cv-btn cv-btn-small${table === name ? ' is-active' : ''}`} onClick={() => showTable(name)}>{name} · {t('collect.tableRows', { count: n })}</button>
              ))}
            </div>
            {table && rows.length > 0 && (
              <div className="cv-crawl-table">
                <table className="cv-tr-table" data-region="collect-table">
                  <thead><tr>{columns.map((c) => <th key={c}>{c}</th>)}</tr></thead>
                  <tbody>{rows.map((r, i) => <tr key={i}>{columns.map((c) => <td key={c} className="cv-mono">{String(r[c] ?? '')}</td>)}</tr>)}</tbody>
                </table>
              </div>
            )}
          </section>
        </>
      )}
    </div>
  );
}
