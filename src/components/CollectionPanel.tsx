/**
 * The collector's runs, under Discover's Advanced step. A run is started
 * from Discover's own form; here are the runs it and every other
 * collection made. The live log of the run going on; the run timeline, the
 * one place a run is chosen, and everything below shows that run: the
 * intent checks, what-if, the migration assistant, the plan preview (what
 * each device was recognised as, which capability each probe set, every
 * command with the gate that let it in, its parser and the tables it
 * feeds, and every command not sent with the reason), the command log with
 * status, duration and rows, a kept reply where the diagnostic was ticked,
 * the topology built from it and the tables the run filled. Nothing here
 * sends a command; Rust plans and sends, and every command is read-only.
 *
 * "Collect again", among the timeline's buttons, hands the chosen run's
 * scope (kept with the run, logins by id) to Discover's form, which
 * starts it or holds it for a login to be typed; when that run ends the
 * plain comparison with the run before it of the same scope opens here.
 * The built topology lists what the run saw and nothing followed, each
 * address one tick from Discover's seeds.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { t } from '../i18n';
import { ApiCertificates } from './ApiCertificates';
import { capabilityName, columnName, commandStatus, gateName, linkKindName, parserName, platformName, roleName, skippedReason, tableName, verifiedName } from '../lib/discoveryNames';
import { runName, runNameOf } from '../lib/runName';
import { runTime } from '../lib/lastRun';
import { unreadSaid } from './DiscoverDeviceList';
import { ipc, type CollectionDevice, type CollectionLogEntry, type CollectionRunDetail, type CollectionRunSummary, type TopologyBuilt, type TopologyEvidence } from '../lib/ipc';
import { comparableRun, cutShort, previousRunOfSameScope, withinOf } from '../lib/collectAgain';
import type { SeedsAdded } from '../lib/leftOut';
import { UnreachedList } from './UnreachedList';
import { ShowInFolder } from './ShowInFolder';
import { useStore } from '../state/store';
import { watchCollectionRuns } from '../lib/collectionRun';
import { IntentPanel, type IntentFocus } from './IntentPanel';
import { WhatIfPanel } from './WhatIfPanel';
import { MigrateSection } from './MigrateDialog';
import { RunTimeline } from './RunTimeline';
import { saveExport, slug } from '../lib/exports';
import { topologyCsv, topologyJson, topologyMarkdown } from '../lib/topologyExport';
import { cables, graphSummaryLine, managedRelations, waysOut } from '../lib/collectionGraph';
import { earlierEngineNote, keptByEarlierEngine, parsersDisagreed } from '../lib/collectionLog';
import { lastSaid, reasonFor } from '../lib/discoverRun';
import { LastResortLinks } from './LastResortLinks';

/** How many rows said so, and each of them one click away: its note and the command it came from. */
function EvidenceCell({ evidence }: { evidence: TopologyEvidence[] }) {
  return (
    <td><details><summary>{evidence.length}</summary><ul>{evidence.map((e, j) => <li key={j} className="cv-mono">{e.note} — {e.command}</li>)}</ul></details></td>
  );
}

/** A run's table in a frame of its own: it scrolls there, down and sideways,
 *  under its headings. A plan and a command log are hundreds of rows of
 *  columns wider than a docked panel; unframed they made the whole form as
 *  wide and as long as themselves. */
function Framed({ children }: { children: ReactNode }) {
  return <div className="cv-table-scroll cv-run-scroll">{children}</div>;
}

/** `busy`: a run is going, so none is collected again. `onCollectAgain`:
 *  the chosen run's scope handed to Discover's form. `againNote`: what
 *  Collect again did or waits for, shown on the timeline; this view writes
 *  it too, when the run collected again ends and is compared.
 *  `onAddSeeds`: addresses the topology lists, added to Discover's seeds. */
export function CollectionPanel({ busy, onCollectAgain, againNote, setAgainNote, onAddSeeds }: {
  busy: boolean;
  onCollectAgain: (run: CollectionRunSummary) => void;
  againNote: string | null;
  setAgainNote: (note: string | null) => void;
  onAddSeeds: (addresses: string[]) => SeedsAdded;
}) {
  // The project by its id: its details are a new object after every save,
  // and a save is no reason to list the runs or read the settings again.
  const projectId = useStore((s) => s.meta?.id);
  // A run that ended wherever it was started: from Discover, by an assistant.
  const runsEnded = useStore((s) => s.runsEnded);
  // The run's live log, and which one just finished, live in the store,
  // so a tab change loses nothing.
  const collectionRun = useStore((s) => s.collectionRun);
  const live = collectionRun.live;
  // The live log scrolls in its own box; its newest line stays in sight
  // unless the person has scrolled back to read an earlier one.
  const liveList = useRef<HTMLUListElement | null>(null);
  const liveAtEnd = useRef(true);
  const hasLive = live.length > 0;
  useEffect(() => {
    const ul = liveList.current;
    if (!ul) return;
    const onScroll = () => { liveAtEnd.current = ul.scrollHeight - ul.scrollTop - ul.clientHeight < 8; };
    ul.addEventListener('scroll', onScroll);
    return () => ul.removeEventListener('scroll', onScroll);
  }, [hasLive]);
  useEffect(() => {
    const ul = liveList.current;
    if (ul && liveAtEnd.current) ul.scrollTop = ul.scrollHeight;
  }, [live]);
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
  // The topology built from the selected run, and the review toggles.
  const [topo, setTopo] = useState<TopologyBuilt | null>(null);
  const [building, setBuilding] = useState(false);
  const [collapseBundles, setCollapseBundles] = useState(true);
  const [collapseStacks, setCollapseStacks] = useState(true);
  const [placeholders, setPlaceholders] = useState(true);
  const [minConfidence, setMinConfidence] = useState(0);
  const [vlanFilter, setVlanFilter] = useState('');
  const [vrfFilter, setVrfFilter] = useState('');
  // The comparison a run collected again opens when it ends.
  const [compareRequest, setCompareRequest] = useState<{ before: string; after: string; seq: number } | null>(null);

  /** Lists the runs again; with `compareAfter`, then compares that run with the one before it of the same scope. */
  const refreshRuns = useCallback((compareAfter?: string) => {
    if (!projectId) return;
    void ipc.listCollectionRuns(projectId).then((listed) => {
      setRuns(listed);
      if (!compareAfter) return;
      const after = listed.find((r) => r.id === compareAfter);
      if (after && !comparableRun(after)) { setAgainNote(t('collect.again.notCompared', { run: runName(after.startedMs) })); return; }
      const before = previousRunOfSameScope(listed, compareAfter);
      if (!before) { setAgainNote(t('collect.again.noEarlier', { run: runNameOf(compareAfter, listed, t('timeline.earlierRun')) })); return; }
      setAgainNote(t('collect.again.compared', { before: runName(before.startedMs), after: runNameOf(compareAfter, listed, t('timeline.earlierRun')) }));
      setCompareRequest((c) => ({ before: before.id, after: compareAfter, seq: (c?.seq ?? 0) + 1 }));
    }).catch(() => setRuns([]));
  }, [projectId, setAgainNote]);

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

  const selectedRun = useMemo(() => runs.find((r) => r.id === selected) ?? null, [runs, selected]);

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
    const named = runNameOf(selected, runs, t('timeline.earlierRun'));
    const body = ext === 'json' ? topologyJson(topo.graph) : ext === 'csv' ? topologyCsv(topo.graph) : topologyMarkdown(topo.graph, named);
    const mime = ext === 'json' ? 'application/json' : ext === 'csv' ? 'text/csv' : 'text/markdown';
    // Where it went is said: with an export folder set there is no dialog,
    // and nothing else shows that a file was written.
    void saveExport(`topology-${slug(named)}.${ext}`, body, mime, useStore.getState().settings.exportFolder)
      .then((path) => {
        setProblem(null);
        if (path) useStore.getState().setStatusMessage(t('export.saved', { path }), path);
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  const reviewTopology = () => {
    if (!topo || !selected) return;
    // Its tables are as old as the run, however its result is opened.
    const run = runs.find((r) => r.id === selected);
    useStore.getState().setPendingCrawlResult({ devices: topo.devices, notVisited: topo.notVisited, label: t('collect.handedOver', { run: runNameOf(selected ?? '', runs, t('timeline.earlierRun')), devices: t('plural.device', { count: topo.devices.length }) }), leftOut: topo.leftOut, ...(run ? { readAt: runTime(run), cancelled: cutShort(run) || undefined, within: withinOf(run) } : {}), reveal: true });
    useStore.getState().requestPanelTab('crawl');
  };

  const nameOf = (id: string) => topo?.graph.nodes.find((n) => n.id === id)?.name ?? id;
  // A device of the run by its address, never by the id the tables keep it under.
  const hostOf = (id: string) => detail?.devices.find((d) => d.deviceId === id)?.host ?? id;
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
  // A run kept by an earlier version says which session engine carried
  // each command; the log has that column only for such a run.
  const earlierEngine = useMemo(() => keptByEarlierEngine(detail?.log ?? []), [detail]);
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
      {problem && <p className="cv-problem">{problem}</p>}
      {live.length > 0 && (
        <section data-region="collect-live">
          <h3>{t('collect.live')}</h3>
          <ul className="cv-collect-live" ref={liveList}>{live.map((l, i) => <li key={i}>{l}</li>)}</ul>
        </section>
      )}
      <ApiCertificates watch={`${projectId ?? ''}|${runsKey}`} />
      {/* The run timeline is where a run is chosen, for everything below
          it; "Collect again" acts on the run chosen there. */}
      {projectId && (
        <RunTimeline
          projectId={projectId}
          selected={selected}
          onSelect={setSelected}
          listed={runs}
          reloadKey={runsKey}
          onOpenIntent={openIntent}
          compare={compareRequest}
          actions={selectedRun && (
            <button
              type="button"
              className="cv-btn"
              data-action="collect-again"
              disabled={busy || !selectedRun.scope || selectedRun.status === 'running'}
              title={selectedRun.scope ? t('collect.again.title') : t('collect.again.noScope')}
              onClick={() => onCollectAgain(selectedRun)}
            >
              {t('collect.again')}
            </button>
          )}
          note={againNote && <p className="cv-help" data-hint="collect-again">{againNote}</p>}
        />
      )}
      <IntentPanel runs={runs} selected={selected} onSelect={setSelected} focus={intentFocus} />
      <WhatIfPanel runs={runs} selected={selected} />
      <MigrateSection runs={runs} />
      {/* Where a live run kept every reply, redacted: the folder, and the
          way to it. An import's folder is the one it was read from. */}
      {selectedRun?.source === 'live' && selectedRun.diagnosticDir && (
        <p className="cv-help cv-collect-replies" data-region="collect-replies-folder">
          {t('collect.repliesKeptIn')} <code className="cv-failure-log-path">{selectedRun.diagnosticDir}</code>{' '}
          <ShowInFolder path={selectedRun.diagnosticDir} className="cv-btn cv-btn-small" />
        </p>
      )}
      {detail && (
        <>
          <section data-region="collect-devices">
            <h3>{t('collect.devices')}</h3>
            <Framed><table className="cv-tr-table">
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
                    <td>{platformName(d.os) ?? '—'}</td>
                    <td>{d.role ? roleName(d.role) : '—'}</td>
                    <td title={d.caps.join(', ')}>{d.caps.map(capabilityName).join(', ')}</td>
                    <td data-field="outcome">
                      {d.failure != null ? (
                        <>
                          {reasonFor(d.failure)}
                          {/* What the device's session last said: the reason a bare code leaves out. */}
                          {lastSaid(d.failure, d.log) && <span className="cv-help">{' '}{t('collect.failureSaid', { said: lastSaid(d.failure, d.log)! })}</span>}
                        </>
                      ) : t(detail.run?.planOnly ? 'collect.plannedOnly' : 'collect.ok')}
                      {d.unread && d.unread.length > 0 && <span className="cv-help" data-field="unread">{' '}{unreadSaid(d.unread)}</span>}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table></Framed>
          </section>
          {current?.plan && (
            <section data-region="collect-plan">
              <h3>{t('collect.plan')} — {current.host}</h3>
              <p className="cv-help">{t('collect.planSteps', { count: current.plan.steps.length })}, {t('collect.planSkipped', { count: current.plan.skipped.length })}</p>
              <Framed><table className="cv-tr-table">
                <thead><tr><th>{t('collect.step')}</th><th>{t('collect.gate')}</th><th>{t('collect.parser')}</th><th>{t('collect.feeds')}</th><th>{t('collect.weight')}</th><th>{t('collect.verified')}</th></tr></thead>
                <tbody>
                  {current.plan.steps.map((s, i) => (
                    <tr key={`${s.id}-${i}`}>
                      <td className="cv-mono">{s.cmd}{s.context ? ` [${s.context[1]}]` : ''}</td>
                      <td title={s.gate}>{gateName(s.gate)}</td>
                      <td title={s.parser}>{parserName(s.parser)}</td>
                      <td>{s.feeds.map(tableName).join(', ')}</td>
                      <td>{s.weight}</td>
                      <td title={s.verified === 'unverified' ? t('collect.unverifiedNote') : undefined}>{verifiedName(s.verified)}</td>
                    </tr>
                  ))}
                </tbody>
              </table></Framed>
              {current.plan.skipped.length > 0 && (
                <details className="cv-crawl-table">
                  <summary>{t('collect.skipped')} ({current.plan.skipped.length})</summary>
                  <table className="cv-tr-table">
                    <thead><tr><th>{t('collect.step')}</th><th>{t('collect.reason')}</th></tr></thead>
                    <tbody>{current.plan.skipped.map((s, i) => <tr key={`${s.id}-${i}`}><td className="cv-mono">{s.cmd}</td><td>{skippedReason(s.reason)}</td></tr>)}</tbody>
                  </table>
                </details>
              )}
            </section>
          )}
          {log.length > 0 && (
            <section data-region="collect-log">
              <h3>{t('collect.log')}</h3>
              <Framed><table className="cv-tr-table">
                <thead><tr><th>{t('collect.step')}</th><th>{t('collect.context')}</th><th>{t('collect.status')}</th><th>{t('collect.rows')}</th><th>{t('collect.duration')}</th><th>{t('collect.verified')}</th>{earlierEngine && <th data-column="earlier-engine">{t('collect.engineColumn')}</th>}<th>{t('collect.raw')}</th></tr></thead>
                <tbody>
                  {log.map((l) => (
                    <tr key={`${l.deviceId}-${l.seq}`} className={l.status === 'ok' ? '' : 'is-warning'}>
                      <td className="cv-mono">{l.cmd}</td>
                      <td>{l.contextName ?? '—'}</td>
                      <td title={l.status}>{commandStatus(l.status)}{l.error ? ` — ${l.error}` : ''}</td>
                      <td>{l.rows}</td>
                      <td>{l.durationMs} ms</td>
                      <td>{l.verified ? verifiedName(l.verified) : ''}</td>
                      {earlierEngine && <td data-column="earlier-engine" title={l.shadowDetail ?? undefined} className={parsersDisagreed(l) ? 'is-warning' : ''}>{earlierEngineNote(l)}</td>}
                      <td>{l.rawRef ? <button type="button" className="cv-btn cv-btn-small" onClick={() => showRaw(l)}>{t('collect.showRaw')}</button> : t('collect.noRaw')}</td>
                    </tr>
                  ))}
                </tbody>
              </table></Framed>
            </section>
          )}
          {raw && (
            <section data-region="collect-raw">
              <h3>{raw.cmd}</h3>
              <pre className="cv-mono cv-collect-raw">{raw.text}</pre>
            </section>
          )}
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
                <UnreachedList key={topo.crawlRunId} place="collect" left={topo.leftOut} onAdd={onAddSeeds} />
                {topo.graph.findings.length > 0 && (
                  <div data-region="collect-topology-findings">
                    <h4>{t('collect.findings')}</h4>
                    <ul>{topo.graph.findings.map((f, i) => <li key={i} className="is-warning">{f.note}</li>)}</ul>
                  </div>
                )}
                <h4>{t('collect.links')}</h4>
                <Framed><table className="cv-tr-table" data-region="collect-topology-links">
                  <thead><tr><th>{t('collect.linkFrom')}</th><th>{t('collect.linkTo')}</th><th>{t('collect.kind')}</th><th>{t('collect.confidence')}</th><th>{t('collect.evidence')}</th></tr></thead>
                  <tbody>
                    {cables(topo.graph).map((l, i) => (
                      <tr key={i} className={`cv-confidence-${String(l.confidence).replace('.', '')}${l.kind === 'inferred_mac' || l.kind === 'fdb' ? ' is-inferred' : ''}`}>
                        <td>{nameOf(l.a.node)} <span className="cv-mono">{l.a.port ?? ''}</span></td>
                        <td>{nameOf(l.b.node)} <span className="cv-mono">{l.b.port ?? ''}</span>{l.bundle ? ` (${l.bundle.members.length})` : ''}</td>
                        <td data-kind={l.kind}>{linkKindName(l.kind)}{l.both_directions ? ' ⇄' : ''}</td>
                        <td>{l.confidence.toFixed(1)}</td>
                        <EvidenceCell evidence={l.evidence} />
                      </tr>
                    ))}
                  </tbody>
                </table></Framed>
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
                <button key={name} type="button" className={`cv-btn cv-btn-small${table === name ? ' is-active' : ''}`} onClick={() => showTable(name)}>{tableName(name)} · {t('collect.tableRows', { count: n })}</button>
              ))}
            </div>
            {table && rows.length > 0 && (
              <Framed>
                <table className="cv-tr-table" data-region="collect-table">
                  <thead><tr>{columns.map((c) => <th key={c}>{columnName(c)}</th>)}</tr></thead>
                  <tbody>{rows.map((r, i) => <tr key={i}>{columns.map((c) => <td key={c} className="cv-mono">{c === 'device_id' ? hostOf(String(r[c] ?? '')) : String(r[c] ?? '')}</td>)}</tr>)}</tbody>
                </table>
              </Framed>
            )}
          </section>
        </>
      )}
    </div>
  );
}
