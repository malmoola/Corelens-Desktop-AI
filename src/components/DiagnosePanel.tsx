import { ApiCertificates, ASSISTANT_KINDS } from './ApiCertificates';
import { useTimes } from './useTimes';
import { Said } from './Said';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { t } from '../i18n';
import { applyProgress, askedWords, byReason, bySeverity, canKeepAsPattern, canProposeAgain, explainPrompt, findingSources, fraction, leftBy, otherBreaks, phaseOf, planOrder, startRun, stepState, stoppedLate, uncheckedOnce, waitingProposals, waitsFor, type LiveRun } from '../lib/diagnose';
import { saveExport, slug } from '../lib/exports';
import { restampEvidence } from '../lib/stamps';
import { MAX_DIAGNOSE_NETWORKS, merakiRunChoice, scopeNames, toggled } from '../lib/merakiScope';
import { ipc, isDesktop, MERAKI_APP_KEY_ID, type MerakiNetwork, type MerakiScope, type MerakiScopeAsked, type DiagnoseArgs, type DiagnoseGap, type DiagnoseInvestigation, type DiagnosePattern, type DiagnosePreview, type DiagnoseProgress, type DiagnoseReport, type DiagnoseSpecialist, type DiagnoseScopeKind, type DiagnoseSummary } from '../lib/ipc';
import { activePage } from '../lib/pages';
import { legsOf, pagesFor, reportLegs } from '../lib/diagnosisOverlay';
import { diagnosisMapSvg } from '../lib/diagnosisMap';
import { allNodes } from '../lib/pages';
import { artworkSummary } from '../lib/thirdPartyArt';
import { useStore } from '../state/store';
import { IconButton } from './chromeIcons';
import { advisoryDeviceOf, approveAdvisoriesForDiagnosis } from './AdvisoryCheck';
import { NumberField } from './NumberField';
import { ShowInFolder } from './ShowInFolder';
import type { DeviceNodeData } from '../types/domain';
import type { AdvisoryDevice } from '../lib/ipc';
import { isDevice } from '../lib/deviceKind';

/**
 * Diagnose network: choose what to diagnose, watch the read-only sweep
 * device by device (and stop it), then read the report — the likely root
 * causes with their evidence, the findings, what passed and what could not
 * be checked — and review its fix plan, whose steps wait in the approval
 * dialog as proposals. Rust runs the sweep and proposes; this panel never
 * changes anything itself.
 */
export function DiagnosePanel() {
  const times = useTimes();
  const open = useStore((s) => s.diagnoseOpen);
  const request = useStore((s) => s.diagnoseRequest);
  const setOpen = useStore((s) => s.setDiagnoseOpen);
  const changes = useStore((s) => s.aiChanges);
  const openApproval = useStore((s) => s.openApproval);
  const projectId = useStore((s) => s.meta?.id ?? null);
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  // The document is followed while the panel is open, and not otherwise:
  // the panel is mounted all the time, to hear of a run and to take a
  // request, and it went through every device of every page for each click
  // on the diagram while it was closed.
  const doc = useStore((s) => (s.diagnoseOpen ? s.doc : null));
  const [args, setArgs] = useState<DiagnoseArgs>({ scope: 'project', depth: 'auto' });
  const [run, setRun] = useState<LiveRun | null>(null);
  const [report, setReport] = useState<DiagnoseReport | null>(null);
  const [history, setHistory] = useState<DiagnoseSummary[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  // No diagnosis can log in to anything: no vault was made yet, or it is
  // locked. Said in the form, with the way to where that is put right.
  const [noLogins, setNoLogins] = useState<'none' | 'locked' | null>(null);
  // A form whose run could not start waits as it was filled in, the panel
  // closed and opened again meanwhile.
  const waits = useRef(false);
  // The file last saved from a report, and which report it was.
  const [written, setWritten] = useState<{ report: string; path: string } | null>(null);
  const [preview, setPreview] = useState<DiagnosePreview[]>([]);
  // Off by default: asking the online advisory sources is chosen per run,
  // and approved before anything is sent.
  const [onlineAdvisories, setOnlineAdvisories] = useState(false);

  // Meraki networks, offered when the project has a Meraki scope: the
  // scope's networks are read only once the choice is made.
  const [meraki, setMeraki] = useState(false);
  const [merakiScope, setMerakiScope] = useState<MerakiScope | null>(null);
  const [merakiNets, setMerakiNets] = useState<MerakiNetwork[] | null>(null);
  const [merakiTicks, setMerakiTicks] = useState<string[]>([]);
  const [merakiAllowed, setMerakiAllowed] = useState(0);
  useEffect(() => {
    if (!open) return;
    let live = true;
    // A project opened since starts over: its own scope, its own networks.
    const fresh = (s: MerakiScope | null) => { if (!live) return; setMerakiScope(s); setMerakiNets(null); setMerakiTicks([]); if (!s) setMeraki(false); };
    ipc.merakiScope().then(fresh).catch(() => fresh(null));
    return () => { live = false; };
  }, [open, projectId, merakiAllowed]);
  // Organisations a Meraki device of the project was found in that the
  // project has not been allowed to use: offered here after a run names one.
  const [merakiAsked, setMerakiAsked] = useState<MerakiScopeAsked[]>([]);
  useEffect(() => {
    if (!open) return;
    let live = true;
    ipc.merakiScopeAsked().then((a) => { if (live) setMerakiAsked(a); }).catch(() => { if (live) setMerakiAsked([]); });
    return () => { live = false; };
  }, [open, projectId, report, merakiAllowed]);
  const allowMeraki = async (organizationId: string) => {
    try {
      await ipc.merakiScopeAllow(organizationId);
      setMerakiAllowed((n) => n + 1);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };
  useEffect(() => {
    if (!open || !meraki || merakiNets !== null) return;
    let live = true;
    ipc.merakiScopeNetworks()
      .then((n) => { if (live) setMerakiNets(n); })
      .catch((e) => { if (live) { setMerakiNets([]); setProblem(e instanceof Error ? e.message : String(e)); } });
    return () => { live = false; };
  }, [open, meraki, merakiNets]);

  const [specialists, setSpecialists] = useState<DiagnoseSpecialist[]>([]);
  useEffect(() => {
    if (!open) return;
    ipc.diagnoseSpecialists().then(setSpecialists).catch(() => setSpecialists([]));
  }, [open]);

  // What the chosen depth would ask, per platform, before anything is sent.
  const depthChosen = args.depth ?? 'auto';
  const focusKey = (args.specialists ?? []).join(',');
  useEffect(() => {
    if (!open) return;
    let live = true;
    ipc.diagnosePreview(depthChosen, focusKey ? focusKey.split(',') : null).then((p) => { if (live) setPreview(p); }).catch(() => { if (live) setPreview([]); });
    return () => { live = false; };
  }, [open, depthChosen, focusKey]);

  const devices = useMemo(() => {
    const out: { label: string; site: string; selected: boolean }[] = [];
    if (!doc) return out;
    for (const page of doc.pages) {
      for (const n of page.nodes) {
        if (!isDevice(n)) continue;
        const d = n.data as { label?: string; site?: string };
        out.push({ label: String(d.label ?? ''), site: String(d.site ?? ''), selected: page.id === activePage(doc).id && !!n.selected });
      }
    }
    return out;
  }, [doc]);
  const sites = useMemo(() => [...new Set(devices.map((d) => d.site).filter(Boolean))].sort(), [devices]);
  const selected = devices.filter((d) => d.selected).map((d) => d.label);

  // The note of a cleared history lasts until the history has runs again,
  // or the form is opened again (`fresh`), in this project or another.
  const [historyNote, setHistoryNote] = useState<string | null>(null);
  const loadHistory = useCallback((fresh = false) => {
    void ipc.diagnoseList(30).then((h) => {
      setHistory(h);
      if (fresh || h.length > 0) setHistoryNote(null);
    }).catch(() => {
      setHistory([]);
      if (fresh) setHistoryNote(null);
    });
  }, []);
  // The fixes kept as patterns, listed with the earlier diagnoses so that
  // one kept by mistake, or no longer true, can be taken away.
  const [patterns, setPatterns] = useState<DiagnosePattern[]>([]);
  const loadPatterns = useCallback(() => {
    void ipc.diagnosePatterns().then(setPatterns).catch(() => setPatterns([]));
  }, []);
  const clearHistory = useCallback(async () => {
    try {
      const cleared = await ipc.diagnoseClear();
      setHistoryNote(t('diagnose.cleared', { count: cleared }));
      setProblem(null);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
    loadHistory();
  }, [loadHistory]);
  const deletePattern = useCallback(async (id: number) => {
    try {
      setPatterns(await ipc.diagnosePatternDelete(id));
      setProblem(null);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      loadPatterns();
    }
  }, [loadPatterns]);

  const showReport = useCallback(async (id: string) => {
    try {
      setReport(await ipc.diagnoseGet(id));
      setProblem(null);
    } catch (e) {
      setProblem(String(e));
    }
  }, []);

  /** The devices a run of this scope may reach, for the advisory approval. */
  const scopeDevices = useCallback((a: DiagnoseArgs): AdvisoryDevice[] => {
    const seen = new Set<string>();
    const out: AdvisoryDevice[] = [];
    // As the project is when the run is asked for.
    for (const page of useStore.getState().doc.pages) {
      for (const n of page.nodes) {
        if (!isDevice(n)) continue;
        const d = n.data as DeviceNodeData;
        const label = String(d.label ?? '');
        if (!label || seen.has(label)) continue;
        if (a.scope === 'site' && (d.site ?? '') !== a.site) continue;
        if (a.scope === 'devices' && !(a.targets ?? []).includes(label)) continue;
        seen.add(label);
        out.push(advisoryDeviceOf(n.id, d));
      }
    }
    return out;
  }, []);

  /** A run that could not be carried out leaves nothing to look at: the
   *  form comes back as it was filled in, with why over it. */
  const didNotRun = useCallback((why: string) => {
    waits.current = true;
    setRun(null);
    setProblem(why ? t('diagnose.failed', { error: why }) : null);
  }, []);
  /** Whether saved logins can be used; where not, the form says so. */
  const loginsReady = useCallback(async (): Promise<boolean> => {
    const v = await ipc.vaultStatus().catch(() => null);
    if (v?.unlocked !== false) return true;
    setNoLogins(v.exists ? 'locked' : 'none');
    didNotRun('');
    return false;
  }, [didNotRun]);

  // A run says what it is about, and may even have ended, before this
  // window has been told its id: what came before that is kept, and is
  // taken when the id comes.
  const early = useRef<DiagnoseProgress[]>([]);
  const began = useCallback((id: string, about: string) => {
    const said = early.current.filter((p) => p.runId === id);
    early.current = [];
    waits.current = false;
    const failed = said.find((p) => p.kind === 'failed');
    if (failed) {
      didNotRun(failed.error);
      return;
    }
    setRun(said.reduce(applyProgress, startRun(id, about)));
    if (said.some((p) => p.kind === 'finished')) {
      void showReport(id);
      loadHistory();
    }
  }, [showReport, loadHistory, didNotRun]);

  const start = useCallback(async (a: DiagnoseArgs) => {
    setProblem(null);
    setNoLogins(null);
    setReport(null);
    try {
      if (!(await loginsReady())) return;
      if (onlineAdvisories) {
        const approval = await approveAdvisoriesForDiagnosis(scopeDevices(a));
        // Cancelled: the run does not start.
        if (approval === undefined) return;
        a = { ...a, advisoryApproval: approval };
      }
      // Diagnose reads the project as it is saved: a port or a login typed
      // on a device a moment ago is written before it is looked for.
      const now = useStore.getState();
      if (now.dirty) await now.saveProject({ auto: true });
      began(await ipc.diagnoseStart(a), askedWords(a));
    } catch (e) {
      didNotRun(e instanceof Error ? e.message : String(e));
    }
  }, [began, onlineAdvisories, scopeDevices, loginsReady, didNotRun]);

  const startMeraki = useCallback(async (ids: string[], names: string, depth: DiagnoseArgs['depth'], symptom: string | null | undefined) => {
    setProblem(null);
    setNoLogins(null);
    setReport(null);
    try {
      const id = await ipc.diagnoseMerakiStart(MERAKI_APP_KEY_ID, ids, depth === 'full' ? 'full' : 'quick', symptom?.trim() || null);
      began(id, names);
    } catch (e) {
      didNotRun(e instanceof Error ? e.message : String(e));
    }
  }, [began, didNotRun]);

  useEffect(() => {
    if (open) loadHistory(true);
  }, [open, projectId, loadHistory]);
  // Read again whenever the form is shown: a pattern is kept from a report.
  const formShown = open && !run && !report;
  useEffect(() => {
    if (formShown) loadPatterns();
  }, [formShown, projectId, loadPatterns]);

  // A path report is drawn on the map when it opens; any report can be
  // with Show on map. It goes off the map with the report and the panel.
  // A report fetched again (its plan moved on) replaces the one drawn
  // without fitting the view again, and one taken off the map by hand is
  // not put back by it.
  const shownOnce = useRef<string | null>(null);
  useEffect(() => {
    const st = useStore.getState();
    if (!open || !report) {
      shownOnce.current = null;
      st.clearDiagnosis();
      return;
    }
    if (st.diagnosis?.report.id === report.id) {
      useStore.setState({ diagnosis: { ...st.diagnosis, report } });
      return;
    }
    if (shownOnce.current === report.id) return;
    shownOnce.current = report.id;
    if (st.diagnosis) st.clearDiagnosis();
    if (report.path) st.showDiagnosis(report);
  }, [open, report]);

  // The plan on screen, in its own order, is the order its steps are
  // reviewed in: the approval dialog goes on by it, not by which proposal
  // was made first.
  useEffect(() => {
    useStore.getState().setPlanOrder(open && report ? planOrder(report) : []);
  }, [open, report]);

  // A button elsewhere (a device, a link, two devices) asks for a run.
  useEffect(() => {
    if (!request) return;
    // Taken once. Left in the store it was acted on again every time this
    // panel was put on the screen anew: the same run, started unasked.
    useStore.setState({ diagnoseRequest: null });
    // Opened again, for nothing in particular, after a run that could not
    // start: the form is still the one that was filled in.
    if (waits.current && !request.start && request.args.scope === 'project') {
      setRun(null);
      setReport(null);
      return;
    }
    waits.current = false;
    setArgs({ depth: 'auto', ...request.args });
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    if (request.start) void start({ depth: 'auto', ...request.args });
    else {
      setRun(null);
      setReport(null);
      setProblem(null);
      setNoLogins(null);
    }
  }, [request, start]);
  // Another project's form is another form.
  useEffect(() => {
    waits.current = false;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- a project opened since starts over
    setNoLogins(null);
  }, [projectId]);
  // A login saved, or the vault opened, since: the way is clear.
  const vaultRevision = useStore((s) => s.vaultRevision);
  useEffect(() => {
    if (!open || !noLogins) return;
    let live = true;
    void ipc.vaultStatus().then((v) => { if (live && v.unlocked) setNoLogins(null); }).catch(() => undefined);
    return () => { live = false; };
  }, [open, noLogins, vaultRevision]);

  const shownRun = useRef<string | null>(null);
  useEffect(() => {
    shownRun.current = run?.runId ?? null;
  }, [run]);
  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc
      .onDiagnose((p) => {
        if (p.projectId && p.projectId !== useStore.getState().meta?.id) return;
        if (p.runId !== shownRun.current) early.current = [...early.current.slice(-499), p];
        if (p.runId === shownRun.current && p.kind === 'failed') {
          didNotRun(p.error);
          return;
        }
        setRun((r) => {
          if (!r) return r;
          const next = applyProgress(r, p);
          if (p.runId === r.runId && p.kind === 'finished') {
            void showReport(p.runId);
            loadHistory();
          }
          return next;
        });
        if (p.kind === 'plan') {
          setReport((rep) => {
            if (rep && rep.id === p.runId) void showReport(p.runId);
            return rep;
          });
        }
      })
      .then((s) => {
        if (gone) s();
        else stop = s;
      });
    return () => {
      gone = true;
      stop?.();
    };
  }, [showReport, loadHistory, didNotRun]);

  // A step proposed through a vendor's API stands where its change does:
  // the report is read again when that moves.
  const apiSteps = (report?.plan ?? []).map((s) => s.apiProposalId ?? '').filter(Boolean).join(' ');
  const reportId = report?.id;
  useEffect(() => {
    if (!open || !reportId || !apiSteps) return;
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc
      .onApiChange((c) => { if (apiSteps.split(' ').includes(c.id)) void showReport(reportId); })
      .then((s) => {
        if (gone) s();
        else stop = s;
      });
    return () => {
      gone = true;
      stop?.();
    };
  }, [open, reportId, apiSteps, showReport]);

  if (!open || !projectId) return null;
  const running = run && !run.finished;
  const kinds: DiagnoseScopeKind[] = ['project', 'site', 'devices', 'path'];
  const merakiChoice = merakiRunChoice(merakiTicks, merakiNets ?? []);
  // Why Run diagnosis cannot be pressed yet, in the words it is grey for.
  const blocked = ((): string | null => {
    if (meraki) return merakiChoice.canRun ? null : t('diagnose.why.meraki');
    if (args.budget != null && args.budget < 3) return t('diagnose.budgetLow', { min: 3 });
    switch (args.scope) {
      case 'project':
        return null;
      case 'site':
        return args.site ? null : sites.length === 0 ? t('diagnose.noSites') : t('diagnose.why.site');
      case 'devices':
        return (args.targets?.length || selected.length) > 0 ? null : t('diagnose.noSelection');
      case 'path':
        return args.src?.trim() && args.dst?.trim() ? null : t('diagnose.why.path');
    }
  })();
  const canRun = isDesktop && !running && blocked === null;
  const runArgs = (): DiagnoseArgs => (args.scope === 'devices' && !args.targets?.length ? { ...args, targets: selected } : args);

  // Where the project's other exports go. Said in the panel, which lies
  // over the line where the window says it of the others.
  const saved = async (r: DiagnoseReport, name: string, content: string | Uint8Array, mime: string) => {
    const path = await saveExport(name, content, mime, useStore.getState().settings.exportFolder);
    setProblem(null);
    if (path) setWritten({ report: r.id, path });
  };
  const exportMd = async (r: DiagnoseReport) => {
    try {
      await saved(r, `${slug(projectName)}-diagnosis-${r.id}.md`, await ipc.diagnoseExportMd(r.id), 'text/markdown');
    } catch (e) {
      setProblem(String(e));
    }
  };
  const exportPdf = async (r: DiagnoseReport) => {
    try {
      // The map page is drawn from the document and the report, whichever
      // page is on screen and whether or not the report is on the map.
      const st = useStore.getState();
      const mapSvg = st.meta ? diagnosisMapSvg(st.doc, st.meta, r, { vendorSafe: st.exportVendorSafe }) : null;
      await saved(r, `${slug(projectName)}-diagnosis-${r.id}.pdf`, await ipc.diagnoseExportPdf(r.id, mapSvg), 'application/pdf');
    } catch (e) {
      setProblem(String(e));
    }
  };

  return (
    <section className="cv-diagnose" data-region="diagnose" aria-label={t('diagnose.title')}>
      <header className="cv-diagnose-head">
        <strong>{t('diagnose.title')}</strong>
        <span className="cv-diagnose-tools">
          {(report || run) && !running && (
            <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-new" onClick={() => { setRun(null); setReport(null); }}>
              {t('diagnose.new')}
            </button>
          )}
          <IconButton icon="x" label={t('diagnose.close')} onClick={() => setOpen(false)} region="diagnose-close" />
        </span>
      </header>
      <div className="cv-diagnose-body">
        {problem && <p className="cv-help cv-update-problem" role="alert" data-hint="diagnose-problem">{problem}</p>}
        {/* A device met for the first time was sent no login: its key waits here. */}
        <ApiCertificates only={ASSISTANT_KINDS} watch={`${run?.finished ? run.runId : ''}|${reportId ?? ''}`} />
        {noLogins && (
          <div className="cv-diagnose-keep" role="alert" data-region="diagnose-no-logins" data-vault={noLogins}>
            <h4>{t('diagnose.noLogins.title')}</h4>
            <p>{t(`diagnose.noLogins.${noLogins}`)}</p>
            <button type="button" className="cv-btn cv-btn-primary" data-action="diagnose-to-logins" onClick={() => { setOpen(false); useStore.getState().openProjectSettings('credentials'); }}>
              {t(noLogins === 'none' ? 'diagnose.noLogins.save' : 'diagnose.noLogins.unlock')}
            </button>
          </div>
        )}
        {merakiAsked.map((a) => (
          <p key={a.organizationId} className="cv-help" data-region="diagnose-meraki-asked">
            {t('meraki.scope.asked', { name: a.organizationName, devices: a.devices.join(', ') })}{' '}
            <button type="button" data-action={`diagnose-meraki-allow-${a.organizationId}`} onClick={() => void allowMeraki(a.organizationId)}>
              {t('meraki.scope.allow', { name: a.organizationName })}
            </button>
          </p>
        ))}

        {!run && !report && (
          <form className="cv-diagnose-form" onSubmit={(e) => { e.preventDefault(); if (!canRun) return; if (meraki) void startMeraki(merakiChoice.ids, (merakiNets ?? []).filter((n) => merakiChoice.ids.includes(n.id)).map((n) => n.name).join(', '), args.depth, args.symptom); else void start(runArgs()); }}>
            <fieldset>
              <legend>{t('diagnose.scope')}</legend>
              {kinds.map((k) => (
                <label key={k} className="cv-check">
                  <input type="radio" name="diagnose-scope" value={k} data-field={`diagnose-scope-${k}`} checked={!meraki && args.scope === k} onChange={() => { setMeraki(false); setArgs({ ...args, scope: k, targets: k === 'devices' ? selected : null }); }} />
                  {t(`diagnose.scope.${k}`)}
                </label>
              ))}
              {merakiScope && (
                <label className="cv-check">
                  <input type="radio" name="diagnose-scope" value="meraki" data-field="diagnose-scope-meraki" checked={meraki} onChange={() => setMeraki(true)} />
                  {t('diagnose.scope.meraki')}
                </label>
              )}
            </fieldset>
            {meraki && merakiScope && (
              <fieldset className="cv-diagnose-meraki" data-region="diagnose-meraki">
                <legend>{t('diagnose.scope.meraki')}</legend>
                <p className="cv-help">{t('diagnose.meraki.hint', { name: scopeNames(merakiScope) })}</p>
                {merakiNets === null && <p className="cv-help">{t('diagnose.meraki.loading')}</p>}
                {merakiNets !== null && merakiNets.length === 0 && <p className="cv-help" data-hint="diagnose-meraki-none">{t('diagnose.meraki.none')}</p>}
                {(merakiNets ?? []).map((n) => (
                  <label key={n.id} className="cv-check">
                    <input type="checkbox" data-field={`diagnose-meraki-${n.id}`} checked={merakiTicks.includes(n.id)} onChange={() => setMerakiTicks(toggled(merakiTicks, n.id))} />
                    {n.name}
                  </label>
                ))}
                {merakiChoice.tooMany && <p className="cv-help cv-update-problem" data-hint="diagnose-meraki-too-many">{t('diagnose.meraki.tooMany', { max: MAX_DIAGNOSE_NETWORKS })}</p>}
              </fieldset>
            )}
            {!meraki && args.scope === 'site' && sites.length === 0 && <p className="cv-help" data-hint="diagnose-no-sites">{t('diagnose.noSites')}</p>}
            {!meraki && args.scope === 'site' && sites.length > 0 && (
              <label className="cv-field">
                {t('diagnose.site')}
                <select className="cv-input" data-field="diagnose-site" value={args.site ?? ''} onChange={(e) => setArgs({ ...args, site: e.target.value })}>
                  <option value="" />
                  {sites.map((s) => <option key={s} value={s}>{s}</option>)}
                </select>
              </label>
            )}
            {!meraki && args.scope === 'devices' && (
              <p className="cv-help" data-hint="diagnose-targets">
                {(args.targets?.length ? args.targets : selected).join(', ') || t('diagnose.noSelection')}
              </p>
            )}
            {!meraki && args.scope === 'path' && (
              <>
                <label className="cv-field">{t('diagnose.src')}<input className="cv-input" data-field="diagnose-src" list="cv-diagnose-devices" value={args.src ?? ''} onChange={(e) => setArgs({ ...args, src: e.target.value })} /></label>
                <label className="cv-field">{t('diagnose.dst')}<input className="cv-input" data-field="diagnose-dst" list="cv-diagnose-devices" value={args.dst ?? ''} onChange={(e) => setArgs({ ...args, dst: e.target.value })} /></label>
                <label className="cv-field">{t('diagnose.port')}<NumberField className="cv-input" data-field="diagnose-port" inputMode="numeric" min={1} max={65535} optional value={args.port ?? null} onCommit={(port) => setArgs({ ...args, port })} /></label>
                <datalist id="cv-diagnose-devices">{devices.map((d) => <option key={d.label} value={d.label} />)}</datalist>
              </>
            )}
            <label className="cv-field">
              {/* What the chosen depth does is said in words beside its name: a dropdown shows one line and cuts it. */}
              <div className="cv-diagnose-depth">
                {t('diagnose.depth')}
                <span className="cv-help" data-hint="diagnose-depth-about">{depthChosen === 'quick' ? t('diagnose.depth.quick.about') : depthChosen === 'full' ? t('diagnose.depth.full.about') : t('diagnose.depth.auto.about')}</span>
              </div>
              <select className="cv-input" data-field="diagnose-depth" value={args.depth ?? 'auto'} onChange={(e) => setArgs({ ...args, depth: e.target.value as 'auto' | 'quick' | 'full' })}>
                <option value="auto">{t('diagnose.depth.auto')}</option>
                <option value="quick">{t('diagnose.depth.quick')}</option>
                <option value="full">{t('diagnose.depth.full')}</option>
              </select>
            </label>
            {!meraki && (<>
            <label className="cv-field">
              {t('diagnose.budget')}
              <NumberField className="cv-input" data-field="diagnose-budget" inputMode="numeric" placeholder={t('diagnose.budgetNone')} title={t('diagnose.budgetHint')} min={1} optional value={args.budget ?? null}
                onCommit={(budget) => setArgs({ ...args, budget })} />
            </label>
            {args.budget != null && args.budget < 3 && <p className="cv-help cv-update-problem" data-hint="diagnose-budget-low">{t('diagnose.budgetLow', { min: 3 })}</p>}
            {preview.length > 0 && (
              <details className="cv-diagnose-preview" data-region="diagnose-preview">
                <summary>{t('diagnose.preview')}</summary>
                <p className="cv-help">{t(depthChosen === 'auto' ? 'diagnose.previewAuto' : 'diagnose.previewFixed')}</p>
                {preview.map((p) => {
                  const cap = args.budget ?? null;
                  return (
                    <details key={p.platform} data-platform={p.platform}>
                      <summary>{p.title} — {t('diagnose.previewCount', { count: p.first.length + p.then.length })}{cap != null && p.first.length + p.then.length > cap ? ` · ${t('diagnose.previewCapped', { count: cap })}` : ''}</summary>
                      <ol className="cv-mono">
                        {[...p.first.map((c) => ({ c, then: false })), ...p.then.map((c) => ({ c, then: true }))].map(({ c, then }, i) => (
                          <li key={c} data-then={then || undefined} data-over={cap != null && i >= cap ? true : undefined}>{c}{then ? ` — ${t('diagnose.previewThen')}` : ''}{cap != null && i >= cap ? ` — ${t('diagnose.previewOver')}` : ''}</li>
                        ))}
                      </ol>
                    </details>
                  );
                })}
              </details>
            )}
            {specialists.length > 0 && (
              <fieldset className="cv-diagnose-focus" data-region="diagnose-focus">
                <legend>{t('diagnose.focus')}</legend>
                <p className="cv-help">{t('diagnose.focusHint')}</p>
                {specialists.map((s) => {
                  const on = (args.specialists ?? []).includes(s.id);
                  return (
                    <label key={s.id} className="cv-check" title={s.about}>
                      <input type="checkbox" data-field={`diagnose-focus-${s.id}`} checked={on}
                        onChange={() => { const now = (args.specialists ?? []).filter((x) => x !== s.id); setArgs({ ...args, specialists: on ? now : [...now, s.id] }); }} />
                      {s.title}
                    </label>
                  );
                })}
              </fieldset>
            )}
            </>)}
            <label className="cv-field">
              {t('diagnose.symptom')}
              <input className="cv-input" data-field="diagnose-symptom" value={args.symptom ?? ''} title={t('diagnose.symptomHint')} onChange={(e) => setArgs({ ...args, symptom: e.target.value })} />
            </label>
            {!meraki && (<>
            <label className="cv-field">
              {t('diagnose.client')}
              <input className="cv-input" data-field="diagnose-client" value={args.client ?? ''} title={t('diagnose.clientHint')} onChange={(e) => setArgs({ ...args, client: e.target.value })} />
            </label>
            <label className="cv-check" title={t('advisories.diagnoseHint')}>
              <input type="checkbox" data-field="diagnose-online-advisories" checked={onlineAdvisories} onChange={(e) => setOnlineAdvisories(e.target.checked)} />
              {t('advisories.diagnoseOption')}
            </label>
            </>)}
            <p className="cv-help">{t('diagnose.readOnly')}</p>
            <button type="submit" className="cv-btn cv-btn-primary" data-action="diagnose-run" disabled={!canRun} title={blocked ?? undefined}>{t('diagnose.run')}</button>
            <h4>{t('diagnose.history')}</h4>
            {history.length === 0 && <p className="cv-help">{t('diagnose.noHistory')}</p>}
            <ul className="cv-diagnose-history" data-region="diagnose-history">
              {history.map((h) => (
                <li key={h.id}>
                  <button type="button" className="cv-link" data-action="diagnose-open-report" onClick={() => void showReport(h.id)}>
                    {times.when(h.startedMs, false)} · {h.scope} · {h.critical} critical, {h.warning} warning{h.topCause ? ` · ${h.topCause}` : ''}
                  </button>
                </li>
              ))}
            </ul>
            {history.length > 0 && <ClearHistory onClear={clearHistory} />}
            {historyNote && <p className="cv-help" role="status" data-hint="diagnose-history-cleared">{historyNote}</p>}
            <KeptPatterns patterns={patterns} when={(ms) => times.when(ms, false)} onDelete={deletePattern} />
          </form>
        )}

        {run && !report && (
          <div className="cv-diagnose-progress" data-region="diagnose-progress">
            <p>{t('diagnose.running', { scope: run.scope })}</p>
            <progress max={1} value={fraction(run)} aria-label={t('diagnose.running', { scope: run.scope })} />
            {phaseOf(run) !== 'reading' && <p className="cv-help" role="status" data-hint="diagnose-phase" data-phase={phaseOf(run)}>{t(phaseOf(run) === 'judging' ? 'diagnose.phase.judging' : args.scope === 'path' && !meraki ? 'diagnose.phase.path' : 'diagnose.phase.starting')}</p>}
            <ul>
              {run.order.map((d) => {
                const s = run.devices[d];
                return (
                  <li key={d} data-device={d} data-state={s?.state} className={`is-${s?.state ?? 'waiting'}`}>
                    <strong>{d}</strong> {t(`diagnose.state.${s?.state ?? 'waiting'}`)}
                    {s?.state === 'running' && s.total > 0 && <> · {s.done}/{s.total} · <code>{s.command}</code></>}
                    {s?.error && <span className="cv-help"> — {s.error}</span>}
                  </li>
                );
              })}
            </ul>
            {running && (
              <button type="button" className="cv-btn cv-btn-stop" data-action="diagnose-cancel" disabled={run.stopping}
                onClick={() => {
                  setRun({ ...run, stopping: true });
                  void ipc.diagnoseCancel(run.runId);
                }}>
                {t(run.stopping ? 'diagnose.stopping' : 'diagnose.cancel')}
              </button>
            )}
            {run.stopping && <p className="cv-help" role="status" data-hint="diagnose-stopping">{t('diagnose.stoppingNote')}</p>}
          </div>
        )}

        {report && <ReportView report={report} late={stoppedLate(run, report)} written={written?.report === report.id ? written.path : null} onWritten={(path) => setWritten({ report: report.id, path })} changes={changes} onReview={(id) => openApproval(id)} onExportMd={() => void exportMd(report)} onExportPdf={() => void exportPdf(report)} onProposeAgain={(seq) => void ipc.diagnosePropose(report.id, seq).catch((e) => setProblem(String(e)))} onKeep={async (seq) => { try { await ipc.diagnosePatternSave(report.id, seq); return null; } catch (e) { return String(e); } }} />}
      </div>
    </section>
  );
}

/** Deletes the open project's earlier diagnoses, once the engineer has
 *  said yes to the question. */
function ClearHistory({ onClear }: { onClear: () => Promise<void> }) {
  const [asking, setAsking] = useState(false);
  if (!asking) {
    return <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-clear-history" onClick={() => setAsking(true)}>{t('diagnose.clearHistory')}</button>;
  }
  return (
    <div className="cv-diagnose-keep" data-region="diagnose-clear-ask">
      <p>{t('diagnose.clearAsk')}</p>
      <button type="button" className="cv-btn cv-btn-small cv-btn-danger" data-action="diagnose-clear-yes" onClick={() => { setAsking(false); void onClear(); }}>{t('diagnose.clearYes')}</button>
      <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-clear-no" onClick={() => setAsking(false)}>{t('diagnose.clearNo')}</button>
    </div>
  );
}

/** The fixes kept as patterns, newest first. One of this project's has
 *  Delete; one kept in another project shows only the kind of cause, as the
 *  backend gives it, and is deleted only from the project that kept it. */
function KeptPatterns({ patterns, when, onDelete }: { patterns: DiagnosePattern[]; when: (ms: number) => string; onDelete: (id: number) => Promise<void> }) {
  const [asking, setAsking] = useState<number | null>(null);
  return (
    <div className="cv-diagnose-patterns" data-region="diagnose-patterns">
      <h4>{t('diagnose.patterns')}</h4>
      {patterns.length === 0 ? (
        <p className="cv-help" data-hint="diagnose-no-patterns">{t('diagnose.noPatterns')}</p>
      ) : (
        <>
          <p className="cv-help">{t('diagnose.patternsHint')}</p>
          <ul className="cv-diagnose-history">
            {patterns.map((p) => (
              <li key={p.id} data-pattern={p.id}>
                <span>
                  <strong>{p.cause}</strong> · {p.playbook}{p.platform ? ` · ${p.platform}` : ''} · {when(p.savedMs)}
                  {p.sameProject && p.symptom ? <> · “{p.symptom}”</> : null}
                  {!p.sameProject && <span className="cv-help"> · {t('diagnose.patternElsewhere')}</span>}
                </span>
                {!p.sameProject ? null : asking === p.id ? (
                  <span className="cv-diagnose-keep" data-region="diagnose-pattern-delete-ask">
                    {t('diagnose.patternDeleteAsk')}{' '}
                    <button type="button" className="cv-btn cv-btn-small cv-btn-danger" data-action="diagnose-pattern-delete-yes" onClick={() => { setAsking(null); void onDelete(p.id); }}>{t('diagnose.patternDeleteYes')}</button>
                    <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-pattern-delete-no" onClick={() => setAsking(null)}>{t('diagnose.patternDeleteNo')}</button>
                  </span>
                ) : (
                  <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-pattern-delete" onClick={() => setAsking(p.id)}>{t('diagnose.patternDelete')}</button>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

/** Keeps a verified fix as a pattern, at the engineer's word: asked once,
 *  saying what is kept and who will see what. */
function KeepPattern({ seq, report, onKeep }: { seq: number; report: DiagnoseReport; onKeep: (seq: number) => Promise<string | null> }) {
  const [asking, setAsking] = useState(false);
  const [kept, setKept] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  if (kept) return <p className="cv-help" data-hint="diagnose-pattern-kept">{t('diagnose.patternKept')}</p>;
  if (!asking) {
    return <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-keep-pattern" onClick={() => setAsking(true)}>{t('diagnose.keepPattern')}</button>;
  }
  return (
    <div className="cv-diagnose-keep" data-region="diagnose-keep-ask">
      <p>{t('diagnose.keepAsk', { symptom: report.symptom ?? '' })}</p>
      <button type="button" className="cv-btn cv-btn-small cv-btn-primary" data-action="diagnose-keep-yes" onClick={() => void onKeep(seq).then((err) => { if (err) setProblem(err); else setKept(true); })}>{t('diagnose.keepYes')}</button>
      <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-keep-no" onClick={() => setAsking(false)}>{t('diagnose.keepNo')}</button>
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
    </div>
  );
}

/** The devices something was not settled on, each reason once with the
 *  devices it holds for. */
function Gaps({ gaps }: { gaps: DiagnoseGap[] }) {
  return (
    <ul>
      {byReason(gaps).map((g) => (
        <li key={g.why} data-reason={g.why}>
          {g.devices.map((d, i) => <span key={d}>{i > 0 && ', '}<strong data-device={d}>{d}</strong></span>)} — <Said text={g.why} />
        </li>
      ))}
    </ul>
  );
}

/** What an automatic run's investigation left unknown, and the exact
 *  check to ask next, or what to look at by hand. */
function InvestigationView({ inv }: { inv: DiagnoseInvestigation }) {
  return (
    <>
      {inv.stopped && <p className="cv-help" data-hint="diagnose-stopped">{t('diagnose.investigation.stopped', { why: inv.stopped })}</p>}
      {inv.unknown.length > 0 && (
        <div className="cv-diagnose-unknowns" data-region="diagnose-unknowns">
          <h4>{t('diagnose.investigation.unknown')}</h4>
          <ul>
            {inv.unknown.map((u) => (
              <li key={u.cause} data-hypothesis={u.cause} data-state={u.state}>
                <span className="cv-diagnose-hypothesis-status">{t(`diagnose.investigation.state.${u.state}`)}</span> <strong>{u.title}</strong> <span className="cv-help"><Said text={u.why} /></span>
                {u.devices.length > 0 && <Gaps gaps={u.devices} />}
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="cv-diagnose-next" data-region="diagnose-next-check">
        {inv.next ? (
          <>
            <h4>{t('diagnose.investigation.next', { title: inv.next.title, devices: inv.next.devices.join(', ') })}</h4>
            <p className="cv-help">{t('diagnose.investigation.cost', { count: inv.next.cost })} · {t('diagnose.investigation.settles', { list: inv.next.settles.join('; ') })}</p>
            <pre className="cv-mono" data-hint="diagnose-next-commands">{inv.next.commands.join('\n')}</pre>
            {inv.next.blocked && <p className="cv-help" data-hint="diagnose-next-blocked">{t('diagnose.investigation.blocked', { why: inv.next.blocked })}</p>}
          </>
        ) : (
          <p className="cv-help" data-hint={inv.settled ? 'diagnose-next-settled' : 'diagnose-next-none'}>{t(inv.settled ? 'diagnose.investigation.nextSettled' : 'diagnose.investigation.nextNone')}</p>
        )}
        {inv.byHand.length > 0 && (
          <>
            <h4>{t('diagnose.investigation.byHand')}</h4>
            <ul data-hint="diagnose-by-hand">{inv.byHand.map((n, i) => <li key={i}><Said text={n} /></li>)}</ul>
          </>
        )}
      </div>
    </>
  );
}

function ReportView({ report, late, written, onWritten, changes, onReview, onExportMd, onExportPdf, onProposeAgain, onKeep }: {
  report: DiagnoseReport;
  /** Stop was pressed once there was nothing left to stop. */
  late: boolean;
  /** Where the last file saved from this report went. */
  written: string | null;
  onWritten: (path: string) => void;
  changes: ReturnType<typeof useStore.getState>['aiChanges'];
  onReview: (id: string | null) => void;
  onExportMd: () => void;
  onExportPdf: () => void;
  onProposeAgain: (seq: number) => void;
  /** Keeps a verified fix as a pattern; resolves to an error to show, or null. */
  onKeep: (seq: number) => Promise<string | null>;
}) {
  const times = useTimes();
  const waiting = waitingProposals(report, changes);
  const unchecked = uncheckedOnce(report.notChecked);
  const titleOf = (id: string) => report.findings.find((f) => f.id === id);
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const [downloadProblem, setDownloadProblem] = useState<string | null>(null);
  // One step's proposal as a document to carry out by hand; nothing is sent.
  const downloadStep = async (id: string) => {
    if (!id) return;
    setDownloadProblem(null);
    try {
      const bytes = await ipc.proposalDownload(id, 'md');
      const path = await saveExport(`${slug(projectName)}-proposal-${id}.md`, bytes, 'text/markdown', useStore.getState().settings.exportFolder);
      if (path) onWritten(path);
    } catch (e) {
      setDownloadProblem(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <div className="cv-diagnose-report" data-region="diagnose-report" data-run={report.id}>
      <div className="cv-diagnose-actions">
        <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-export-md" onClick={onExportMd}>{t('diagnose.exportMd')}</button>
        <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-export-pdf" onClick={onExportPdf}>{t('diagnose.exportPdf')}</button>
        <ExportVendorSafe />
        <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-explain" onClick={() => useStore.getState().askAi(null, explainPrompt(report))}>{t('diagnose.explain')}</button>
      </div>
      {written && <p className="cv-help" role="status" data-hint="diagnose-saved">{t('changes.saved', { path: written })} <ShowInFolder path={written} /></p>}
      <MapControls report={report} />
      <h4>{t('diagnose.summary')}</h4>
      <ul className="cv-diagnose-summary" data-region="diagnose-summary">{report.summary.map((l, i) => <li key={i}><Said text={l} /></li>)}</ul>
      {late && <p className="cv-help" data-hint="diagnose-stop-late">{t('diagnose.stopLate')}</p>}
      {report.cancelled && <p className="cv-help">{t('diagnose.stoppedNote')}</p>}

      {(report.specialists?.length ?? 0) > 0 && (
        <details className="cv-diagnose-specialists" data-region="diagnose-specialists">
          <summary>{t('diagnose.specialists', { count: report.specialists!.length })}</summary>
          <ul>
            {report.specialists!.map((s) => (
              <li key={s.id} data-specialist={s.id} data-called={s.called ? 'yes' : 'no'} data-worst={s.worst ?? 'none'}>
                <strong>{s.title}</strong>{s.called ? ` (${t('diagnose.specialistCalled')})` : ''} — {t('diagnose.specialistLine', { passed: s.passed, findings: s.findings, unchecked: s.notChecked })}
                {s.causes.length > 0 && <span className="cv-help"> · {s.causes.join('; ')}</span>}
              </li>
            ))}
          </ul>
        </details>
      )}
      {(report.timeline?.length ?? 0) > 1 && (
        <details className="cv-diagnose-timeline" data-region="diagnose-timeline">
          <summary>{t('diagnose.timeline', { count: report.timeline!.length })}</summary>
          <ol>{report.timeline!.map((s, i) => <li key={i}><strong>{s.title}</strong> — <Said text={s.detail} /></li>)}</ol>
        </details>
      )}
      {(report.seenBefore?.length ?? 0) > 0 && (
        <div className="cv-diagnose-seen" data-region="diagnose-seen-before">
          <h4>{t('diagnose.seenBefore')}</h4>
          <ul>
            {report.seenBefore!.map((p) => (
              <li key={p.pattern} data-pattern={p.pattern} data-found={p.foundNow ? 'yes' : 'no'}>
                {t('diagnose.seenLine', { when: times.day(p.savedMs), title: p.title })} — {t(p.foundNow ? 'diagnose.seenFound' : 'diagnose.seenNotFound')}
                {p.sameProject && p.symptom && <span className="cv-help"> · “{p.symptom}”</span>}
                {p.sameProject && p.commands.length > 0 && <pre className="cv-mono">{p.commands.join('\n')}</pre>}
              </li>
            ))}
          </ul>
        </div>
      )}
      {(report.hypotheses?.length ?? 0) > 0 && (
        <>
          <h4>{t('diagnose.considered')}</h4>
          <ul className="cv-diagnose-hypotheses" data-region="diagnose-hypotheses">
            {report.hypotheses!.map((h) => (
              <li key={h.cause} data-hypothesis={h.cause} data-status={h.status} className={`is-${h.status}`}>
                <span className="cv-diagnose-hypothesis-status">{t(`diagnose.hypothesis.${h.status}`)}</span> <strong>{h.title}</strong> <span className="cv-help"><Said text={h.why} /></span>
                {h.status === 'not_checked' && (h.left?.length ?? 0) > 0 && (
                  <div className="cv-help" data-hint="diagnose-hypothesis-left">
                    {t('diagnose.hypothesis.left', { count: h.left!.length })}
                    <Gaps gaps={h.left!} />
                  </div>
                )}
                {h.note && <div className="cv-help" data-hint="diagnose-hypothesis-note"><Said text={h.note} /></div>}
              </li>
            ))}
          </ul>
        </>
      )}
      {report.investigation && <InvestigationView inv={report.investigation} />}

      <h4>{t('diagnose.causes')}</h4>
      {report.causes.length === 0 && <p className="cv-help">{t('diagnose.noCauses')}</p>}
      <ol className="cv-diagnose-causes">
        {report.causes.map((c) => (
          <li key={c.id} data-cause={c.id.split('|')[0]} className={`is-${c.severity}`}>
            <strong>{c.title}</strong> <span className="cv-help">{c.risk ? t('diagnose.riskNotCause') : t('diagnose.confidence', { pct: Math.round(c.confidence * 100) })}</span>
            <p><Said text={c.why} /></p>
            {c.supporting.length > 0 && (
              <details><summary>{t('diagnose.supporting')}</summary><pre className="cv-mono">{c.supporting.map((l) => restampEvidence(l, times.when)).join('\n')}</pre></details>
            )}
            {c.rulingOut.length > 0 && (
              <details><summary>{t('diagnose.rulingOut')}</summary><ul>{c.rulingOut.map((r, i) => <li key={i}><Said text={r} /></li>)}</ul></details>
            )}
          </li>
        ))}
      </ol>

      <h4>{t('diagnose.plan')}</h4>
      {report.plan.length === 0 && <p className="cv-help">{t('diagnose.noPlan')}</p>}
      {report.plan.length > 0 && (
        <>
          <button type="button" className="cv-btn cv-btn-primary" data-action="diagnose-review" disabled={waiting.length === 0} onClick={() => onReview(waiting[0] ?? null)}>
            {t('diagnose.review')}{waiting.length > 0 ? ` (${waiting.length})` : ''}
          </button>
          <p className="cv-help">{t('diagnose.reviewHint')}</p>
        </>
      )}
      {downloadProblem && <p className="cv-help cv-update-problem" role="alert">{downloadProblem}</p>}
      <ol className="cv-diagnose-plan" data-region="diagnose-plan">
        {report.plan.map((s) => {
          const state = stepState(s, changes, report.queue, report.api);
          const undecided = state === 'left' ? leftBy(s, report.plan, changes) : null;
          return (
            <li key={s.seq} data-step={s.seq} data-state={state}>
              <strong>{s.title}</strong> <span className="cv-help">· {s.device} · {undecided !== null ? t('diagnose.step.leftBy', { step: undecided }) : t(`diagnose.step.${state}`, { step: waitsFor(s, report.queue) ?? '' })}</span>
              {s.commands.length > 0 && <pre className="cv-mono">{s.commands.join('\n')}</pre>}
              {s.risk && <p><em>{t('diagnose.risk')}:</em> <Said text={s.risk} /></p>}
              <p><em>{t('diagnose.impact')}:</em> <Said text={s.impact} /></p>
              {s.verify.length > 0 && <p><em>{t('diagnose.verify')}:</em> <code>{s.verify.join(', ')}</code></p>}
              <p className="cv-help"><em>{t('diagnose.rollback')}:</em> <Said text={s.rollback} /></p>
              {s.note && <p className="cv-help" data-hint="diagnose-step-note"><Said text={s.note} /></p>}
              {state === 'pending' && s.proposalId && (
                <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-open-step" onClick={() => onReview(s.proposalId)}>{t('aiChat.openApproval')}</button>
              )}
              {s.apiProposalId && (
                <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-open-api-step" onClick={() => onReview(s.apiProposalId ?? null)}>{t('aiChat.openApproval')}</button>
              )}
              {(s.apiProposalId ?? s.proposalId) && (
                <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-download-step" title={t('changes.downloadHint')} onClick={() => void downloadStep(s.apiProposalId ?? s.proposalId ?? '')}>{t('changes.downloadProposal')}</button>
              )}
              {canProposeAgain(state) && (
                <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-propose-again" onClick={() => onProposeAgain(s.seq)}>{state === 'suggested' || state === 'left' ? t('diagnose.proposeSuggested') : t('diagnose.proposeAgain')}</button>
              )}
              {canKeepAsPattern(s, changes, !!report.symptom) && <KeepPattern seq={s.seq} report={report} onKeep={onKeep} />}
            </li>
          );
        })}
      </ol>

      {report.path && (
        <>
          <h4>{t('diagnose.pathTitle', { src: report.path.src, dst: report.path.dst })}</h4>
          <ol className="cv-diagnose-path" data-region="diagnose-path">
            {report.path.hops.map((h, i) => (
              <li
                key={i}
                className={report.path?.firstBreak === i ? 'is-break' : ''}
                data-hop={`0:${i}`}
                onMouseEnter={() => useStore.getState().setDiagnosisHover({ leg: 0, hop: i })}
                onMouseLeave={() => useStore.getState().setDiagnosisHover(null)}
              >
                <strong>{h.device}</strong> <span className="cv-help">({h.inPort || '-'} → {h.outPort || '-'}){report.path?.firstBreak === i ? ` — ${t('diagnose.breaksHere')}` : ''}</span>
                <ul>{h.checks.map((c, j) => <li key={j} className={c.ok ? 'is-ok' : 'is-bad'}>{c.what}: <Said text={c.detail} /></li>)}</ul>
              </li>
            ))}
          </ol>
          {otherBreaks(report.path).map((b) => <p key={b.leg} data-hint="diagnose-other-break">{t('diagnose.otherBreak', { n: b.leg, device: b.device, why: b.why })}</p>)}
          {(report.path.openEnds ?? []).map((s) => <p key={s} data-hint="diagnose-open-end"><Said text={s} /></p>)}
          {report.path.note && <p className="cv-help"><Said text={report.path.note} /></p>}
        </>
      )}

      <h4>{t('diagnose.findings')}</h4>
      {bySeverity(report).map((g) => (
        <details key={g.severity} open={g.severity === 'critical'} data-severity={g.severity}>
          <summary>{g.severity} ({g.findings.length})</summary>
          <ul className="cv-diagnose-findings">
            {g.findings.map((f) => (
              <li key={f.id} data-check={f.check}>
                <strong>{f.device}</strong> — <Said text={f.says} />
                {f.evidence.length > 0 && <pre className="cv-mono">{f.evidence.map((l) => restampEvidence(l, times.when)).join('\n')}</pre>}
                {findingSources(f).length > 0 && (
                  <ul className="cv-help cv-diagnose-cites" data-region="diagnose-cites">
                    {findingSources(f).map((c, i) => (
                      <li key={i}>
                        {t('diagnose.cite', { device: c.device, command: c.command, time: c.atMs > 0 ? times.when(c.atMs) : t('diagnose.citeNoTime') })}
                        {c.earlierRun && <> ({t('diagnose.citeEarlier')})</>}
                        {c.collected && <> ({t('diagnose.citeCollected')})</>}
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            ))}
          </ul>
        </details>
      ))}

      <details>
        <summary>{t('diagnose.passed')} ({report.passed.length})</summary>
        <ul>{report.passed.map((p) => <li key={p.check}>{p.title} — {p.says} <span className="cv-help">({p.devices.join(', ')})</span></li>)}</ul>
      </details>
      {report.devices.some((d) => d.via) && (
        <details>
          <summary>{t('diagnose.readThrough')} ({report.devices.filter((d) => d.via).length})</summary>
          <ul data-region="diagnose-read-through">{report.devices.filter((d) => d.via).map((d) => <li key={d.name}><strong>{d.name}</strong> {t('diagnose.readThroughLine', { via: d.via ?? '' })}</li>)}</ul>
        </details>
      )}
      <details open={report.notChecked.some((n) => n.check === '*')}>
        <summary>{t('diagnose.notChecked')} ({unchecked.length})</summary>
        <ul data-region="diagnose-not-checked">{unchecked.map((n, i) => <li key={i}>{n.title ? <>{n.title} — <Said text={n.why} /> <span className="cv-help">({n.devices.join(', ')})</span></> : <><strong>{n.devices.join(', ')}</strong> <Said text={n.why} /></>}</li>)}</ul>
      </details>
      {report.diff && (
        <>
          <h4>{t('diagnose.diff')}</h4>
          <p>{t(report.diff.notChecked?.length ? 'diagnose.diffLineUnchecked' : 'diagnose.diffLine', { new: report.diff.new.length, resolved: report.diff.resolved.length, unchanged: report.diff.unchanged, unchecked: report.diff.notChecked?.length ?? 0 })}</p>
          <ul>
            {report.diff.new.map((id) => <li key={id}>+ {titleOf(id)?.device} — {titleOf(id)?.says}</li>)}
            {report.diff.resolved.map((x, i) => <li key={i}>− {x}</li>)}
            {(report.diff.notChecked ?? []).map((x, i) => <li key={`u${i}`}>{t('diagnose.diffUnchecked', { finding: x })}</li>)}
          </ul>
        </>
      )}
      <p className="cv-help">{report.playbooks.length > 0 ? t('diagnose.playbooks', { list: report.playbooks.join(', ') }) : t('diagnose.playbooksNone')}</p>
    </div>
  );
}

/** Vendor-safe for the PDF's map page, where the project has imported
 *  stencils to leave out: the same choice as the Export menu's. */
function ExportVendorSafe() {
  const on = useStore((s) => s.exportVendorSafe);
  const doc = useStore((s) => s.doc);
  const art = useMemo(() => artworkSummary(allNodes(doc)).devices > 0, [doc]);
  if (!art) return null;
  return (
    <label className="cv-check" title={t('diagnose.exportVendorSafeHint')}>
      <input type="checkbox" data-field="diagnose-export-vendor-safe" checked={on} onChange={(e) => useStore.getState().setExportVendorSafe(e.target.checked)} />
      {t('diagnose.exportVendorSafe')}
    </label>
  );
}

/** Show on map, where the parts not on this page are, and what the map's
 *  marks mean. */
function MapControls({ report }: { report: DiagnoseReport }) {
  const shown = useStore((s) => s.diagnosis?.report.id === report.id);
  const doc = useStore((s) => s.doc);
  const where = useMemo(() => {
    const { legs, firstBreak } = reportLegs(report);
    return pagesFor(doc, legs, firstBreak);
  }, [doc, report]);
  const legs = useMemo(() => legsOf(report), [report]);
  const nameOf = (leg: number, hop: number) => legs[leg]?.hops[hop]?.device ?? '';
  const others = shown ? [where.pageId, ...where.others.map((o) => o.pageId)].filter((id) => id && id !== doc.activePageId) : [];
  const pageName = (id: string) => doc.pages.find((p) => p.id === id)?.name ?? id;
  const hopsOn = (id: string) => (id === where.pageId ? where.hops : (where.others.find((o) => o.pageId === id)?.hops ?? []));
  return (
    <div className="cv-diagnose-map" data-region="diagnose-map">
      <label className="cv-check" title={t('diagnose.map.showHint')}>
        <input
          type="checkbox"
          data-field="diagnose-show-on-map"
          checked={shown}
          onChange={(e) => {
            const st = useStore.getState();
            if (e.target.checked) st.showDiagnosis(report);
            else st.clearDiagnosis(report.id);
          }}
        />
        {t('diagnose.map.show')}
      </label>
      {shown && where.pageId === null && <p className="cv-help" data-hint="diagnose-map-nothing">{t('diagnose.map.nothingDrawn')}</p>}
      {others.length > 0 && (
        <div data-region="diagnose-off-page">
          <span className="cv-help">{t('diagnose.map.offPage')}</span>
          <ul>
            {others.map((id) => (
              <li key={id!} data-page={id!}>
                {t('diagnose.map.offPageHops', { count: hopsOn(id!).length, page: pageName(id!) })}
                {report.path && <span className="cv-help"> ({[...new Set(hopsOn(id!).map((h) => nameOf(h.leg, h.hop)))].join(', ')})</span>}{' '}
                <button type="button" className="cv-btn cv-btn-small" data-action="diagnose-go-to-page" onClick={() => { useStore.getState().setActivePage(id!); useStore.getState().requestFit(); }}>
                  {t('diagnose.map.goToPage')}
                </button>
              </li>
            ))}
          </ul>
        </div>
      )}
      {shown && where.nowhere.length > 0 && report.path && (
        <p className="cv-help" data-hint="diagnose-map-nowhere">
          {t('diagnose.map.nowhere', { count: where.nowhere.length, devices: [...new Set(where.nowhere.map((h) => nameOf(h.leg, h.hop)))].join(', ') })}
        </p>
      )}
      {shown && (
        <details className="cv-diagnose-legend" data-region="diagnose-legend">
          <summary>{t('diagnose.map.legend')}</summary>
          <ul>
            {(report.path
              ? (['path', 'unreached', 'break', 'degraded', 'gap'] as const)
              : (['critical', 'warning', 'link', 'notChecked', 'cause'] as const)
            ).map((k) => <li key={k} data-legend={k}>{t(`diagnose.map.legend.${k}`)}</li>)}
          </ul>
        </details>
      )}
    </div>
  );
}
