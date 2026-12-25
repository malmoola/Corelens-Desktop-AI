import { useTimes } from './useTimes';
import { useEffect, useMemo, useRef, useState } from 'react';

import { t } from '../i18n';
import { chatCostText, clock, deviceNames, IDLE_MINUTES, isOpen, LIVE_DEFAULT_MINUTES, LIVE_MAX_MINUTES, LIVE_MIN_MINUTES, liveMinutes, nextWaiting } from '../lib/investigations';
import { saveExport, slug } from '../lib/exports';
import { ipc, isDesktop, type IncidentAudience, type IncidentSummary, type Investigation, type InvestigationsView } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { useStore } from '../state/store';
import { ChromeIcon } from './chromeIcons';
import { ShowInFolder } from './ShowInFolder';

/**
 * Investigations: an assistant reaches a device only inside one the
 * engineer approved. This file is the window's part of that: the dialog a
 * proposal opens, the live session's countdown in the top bar, and the
 * live session's setup with the project's investigations in Settings.
 */

/** The time now in milliseconds, ticking once a second while `on`. */
function useNow(on: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!on) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- a ticking clock starts from the current time
    setNow(Date.now());
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [on]);
  return now;
}

/** Reads the open project's investigations again, and keeps them. */
function refresh() {
  return ipc
    .investigationList()
    .then((v) => useStore.getState().setInvestigations(v))
    .catch(() => undefined);
}

/**
 * Where a proposed investigation is decided. A proposal from the bridge or
 * the chat arrives on `corelens://investigations-changed` and opens this
 * dialog: who is asking, the complaint, every device in scope and the
 * command budget. Approve or Deny; letting the clock run out denies it. The
 * dialog goes when the proposal is decided here or an event says it is no
 * longer proposed.
 *
 * Mounted for as long as the window is, so it is also where every change
 * Rust reports is heard — a decision, an expiry, a close, commands or chat
 * answers counted, the live session started or ended — whoever made it: the
 * view is updated from the event and the list read again.
 */
export function InvestigationApproval() {
  const projectId = useStore((s) => s.meta?.id ?? null);
  const view = useStore((s) => s.investigations);
  const apply = useStore((s) => s.applyInvestigationChange);

  useEffect(() => {
    // Removed even when it arrives after cleanup (React mounts twice in
    // development), so no event is applied twice.
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc.onInvestigationsChanged((c) => {
      apply(c);
      void refresh();
    }).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, [apply]);

  // What is waiting when the window opens, and on every project opened.
  useEffect(() => {
    if (projectId) void refresh();
  }, [projectId]);

  const shown = nextWaiting(view);
  const now = useNow(!!shown);
  if (!shown) return null;
  return <Dialog key={shown.id} inv={shown} now={now} />;
}

function Dialog({ inv, now }: { inv: Investigation; now: number }) {
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const decide = async (approve: boolean) => {
    setBusy(true);
    setProblem(null);
    try {
      useStore.getState().setInvestigations(await ipc.investigationDecide(inv.id, approve, note.trim() || null));
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
      // Already decided elsewhere or lapsed: the list says which.
      void refresh();
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog cv-investigation-dialog" role="dialog" aria-modal="true" aria-label={t('investigations.title')} data-region="investigation-approval" data-investigation={inv.id}>
        <div className="cv-change-head">
          <h2>{t('investigations.title')}</h2>
          <span className="cv-change-clock" data-hint="investigation-deadline">
            {t('investigations.deadline', { time: clock(inv.deadlineMs - now) })}
          </span>
        </div>
        <dl className="cv-investigation-facts">
          <dt>{t('investigations.asking')}</dt>
          <dd data-field="investigation-proposer">{inv.proposer}</dd>
          <dt>{t('investigations.symptom')}</dt>
          <dd data-field="investigation-symptom">{inv.symptom}</dd>
          <dt>{t('investigations.devices', { count: inv.devices.length })}</dt>
          <dd>
            <ul className="cv-investigation-devices" data-field="investigation-devices">
              {inv.devices.map((d) => (
                <li key={d} className="cv-mono" data-device={d}>{d}</li>
              ))}
            </ul>
          </dd>
          <dt>{t('investigations.budget')}</dt>
          <dd data-field="investigation-budget">{t('plural.command', { count: inv.budget })}</dd>
        </dl>
        <p className="cv-help" data-hint="investigation-readonly">
          <ChromeIcon name="lock" size={12} /> {t('investigations.readOnly')}
        </p>
        <p className="cv-help" data-hint="investigation-fixed">{t('investigations.fixed', { minutes: IDLE_MINUTES })}</p>
        <label className="cv-field">
          <span>{t('investigations.note')}</span>
          <input className="cv-input" data-field="investigation-note" value={note} autoComplete="off" onChange={(e) => setNote(e.target.value)} />
        </label>
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn is-danger" data-action="investigation-deny" disabled={busy} onClick={() => void decide(false)}>
            {t('investigations.deny')}
          </button>
          <button type="button" className="cv-btn cv-btn-primary" data-action="investigation-approve" disabled={busy} onClick={() => void decide(true)}>
            {t('investigations.approve')}
          </button>
        </div>
      </div>
    </div>
  );
}

/**
 * The live session in the top bar, for as long as it is on: the time left,
 * ticking, and Stop. When it reaches zero Rust has ended it, and the list
 * is read again to say so.
 */
export function LiveSessionSign() {
  const live = useStore((s) => s.investigations.live);
  const now = useNow(!!live);
  const [busy, setBusy] = useState(false);
  const left = live ? live.untilMs - now : 0;
  const askedAtEnd = useRef<number | null>(null);
  useEffect(() => {
    if (live && left <= 0 && askedAtEnd.current !== live.untilMs) {
      askedAtEnd.current = live.untilMs;
      void refresh();
    }
  }, [live, left]);
  if (!live) return null;
  const stop = async () => {
    setBusy(true);
    try {
      useStore.getState().setInvestigations(await ipc.liveSessionStop());
    } catch {
      void refresh();
    } finally {
      setBusy(false);
    }
  };
  return (
    <span className="cv-live-session" role="status" data-region="live-session" title={t('live.scope', { devices: live.devices.join(', ') })}>
      <ChromeIcon name="pulse" size={12} />
      <span className="cv-live-session-text" data-hint="live-session-left">{t('live.sign', { time: clock(left) })}</span>
      <button type="button" className="cv-btn cv-btn-small cv-btn-stop" data-action="live-session-stop" disabled={busy} onClick={() => void stop()}>
        {t('live.stop')}
      </button>
    </span>
  );
}

/**
 * Settings → AI in this project: the live session, off until started here
 * for chosen devices and a time, and every investigation of the project
 * with what it has used, an open one closable.
 */
export function LiveSessionSetup() {
  const times = useTimes();
  const doc = useStore((s) => s.doc);
  const view = useStore((s) => s.investigations);
  const names = useMemo(() => deviceNames(doc.pages), [doc]);
  const [chosen, setChosen] = useState<Set<string>>(() => new Set());
  const [minutes, setMinutes] = useState(String(LIVE_DEFAULT_MINUTES));
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [reporting, setReporting] = useState<Investigation | null>(null);
  const live = view.live;
  const now = useNow(!!live);

  useEffect(() => {
    void refresh();
  }, []);

  const run = async (what: () => Promise<InvestigationsView>) => {
    setBusy(true);
    setProblem(null);
    try {
      useStore.getState().setInvestigations(await what());
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const asked = liveMinutes(minutes);
  const scope = names.filter((n) => chosen.has(n));
  const toggle = (name: string, on: boolean) => {
    const next = new Set(chosen);
    if (on) next.add(name);
    else next.delete(name);
    setChosen(next);
  };

  return (
    <div className="cv-ai-part" data-region="live-session-setup">
      <h3>{t('live.title')}</h3>
      <p className="cv-help">{t('live.hint')}</p>
      {live ? (
        <div className="cv-row" data-region="live-session-on">
          <span className="cv-help" data-hint="live-session-until">
            {t('live.on', { time: clock(live.untilMs - now), devices: live.devices.join(', ') })}
          </span>
          <button type="button" className="cv-btn cv-btn-small cv-btn-stop" data-action="live-session-stop" disabled={busy} onClick={() => void run(() => ipc.liveSessionStop())}>
            {t('live.stop')}
          </button>
        </div>
      ) : names.length === 0 ? (
        <p className="cv-help" data-hint="live-session-no-devices">{t('live.noDevices')}</p>
      ) : (
        <>
          <div className="cv-row">
            <span className="cv-help">{t('live.devices', { count: scope.length })}</span>
            <button type="button" className="cv-btn cv-btn-small" data-action="live-session-all" onClick={() => setChosen(new Set(names))}>{t('live.all')}</button>
            <button type="button" className="cv-btn cv-btn-small" data-action="live-session-none" disabled={chosen.size === 0} onClick={() => setChosen(new Set())}>{t('live.none')}</button>
          </div>
          <div className="cv-live-devices" role="group" aria-label={t('live.devicesLabel')}>
            {names.map((n) => (
              <label key={n} className="cv-check">
                <input type="checkbox" data-field="live-session-device" value={n} checked={chosen.has(n)} onChange={(e) => toggle(n, e.target.checked)} />
                <span className="cv-mono">{n}</span>
              </label>
            ))}
          </div>
          <div className="cv-row">
            <label className="cv-field cv-live-minutes">
              <span>{t('live.minutes', { min: LIVE_MIN_MINUTES, max: LIVE_MAX_MINUTES })}</span>
              <input className="cv-input" type="number" min={LIVE_MIN_MINUTES} max={LIVE_MAX_MINUTES} step={1} data-field="live-session-minutes" value={minutes} onChange={(e) => setMinutes(e.target.value)} />
            </label>
            <button
              type="button"
              className="cv-btn cv-btn-primary"
              data-action="live-session-start"
              disabled={busy || !isDesktop || scope.length === 0 || asked === null}
              onClick={() => void run(() => ipc.liveSessionStart(scope, asked))}
            >
              {t('live.start')}
            </button>
          </div>
          {asked === null && <p className="cv-help" data-hint="live-session-minutes-bad">{t('live.minutesBad', { min: LIVE_MIN_MINUTES, max: LIVE_MAX_MINUTES })}</p>}
        </>
      )}
      <h4>{t('investigations.listTitle')}</h4>
      {view.chatTotal && (
        <p className="cv-help" data-hint="investigations-chat-total" title={t('investigations.costHint')}>
          {t('investigations.chatTotal', { cost: chatCostText(view.chatTotal) })}
        </p>
      )}
      {view.items.length === 0 ? (
        <p className="cv-help" data-hint="investigations-none">{t('investigations.none')}</p>
      ) : (
        <ul className="cv-ai-activity" data-region="investigations-list">
          {view.items.map((i) => {
            const summary = view.summaries[i.id];
            return (
              <li key={i.id} data-investigation={i.id} data-state={i.state}>
                <span>
                  <span className="cv-mono">{times.when(i.createdMs)}</span> · {t(`investigations.state.${i.state}`)} · {i.devices.join(', ')} ·{' '}
                  <span data-hint="investigation-used">{t('investigations.used', { used: i.used, count: i.budget })}</span>
                </span>
                <span className="cv-help"> {i.symptom}</span>
                {summary?.chat && (
                  <span className="cv-help cv-investigation-cost" data-hint="investigation-cost" data-known={summary.chat.known} title={t('investigations.costHint')}>
                    {t('investigations.chatRow', { cost: chatCostText(summary.chat) })}
                    {summary.chat.shared > 0 && <span data-hint="investigation-shared"> · {t('investigations.shared', { count: summary.chat.shared })}</span>}
                  </span>
                )}
                {(summary?.external ?? (i.source === 'mcp' || !!i.bridge)) && (
                  <span className="cv-help cv-investigation-cost" data-hint="investigation-external">
                    {t('investigations.external')}
                  </span>
                )}
                {isOpen(i.state) && (
                  <>
                    {' '}
                    <button type="button" className="cv-btn cv-btn-small" data-action="investigation-close" disabled={busy} onClick={() => void run(() => ipc.investigationClose(i.id))}>
                      {t('investigations.close')}
                    </button>
                  </>
                )}
                {reportable(i.state) && (
                  <>
                    {' '}
                    <button type="button" className="cv-btn cv-btn-small" data-action="investigation-report" onClick={() => setReporting(i)}>
                      {t('investigations.report')}
                    </button>
                  </>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
      {reporting && <IncidentReportDialog key={reporting.id} inv={reporting} onClose={() => setReporting(null)} />}
    </div>
  );
}

/** An investigation that was approved has something to report. */
function reportable(state: Investigation['state']): boolean {
  return state === 'approved' || state === 'opened' || state === 'closed' || state === 'expired';
}

/**
 * The incident report of one investigation, for the engineer or for the
 * customer, as a PDF or Markdown. A summary written by a model may be
 * added; the report is saved with it only once the engineer has ticked
 * that they read that summary.
 */
function IncidentReportDialog({ inv, onClose }: { inv: Investigation; onClose: () => void }) {
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const [audience, setAudience] = useState<IncidentAudience>('customer');
  const [format, setFormat] = useState<'pdf' | 'md'>('pdf');
  const [summary, setSummary] = useState<IncidentSummary | null>(null);
  // The summary the engineer ticked as read: one that arrives afterwards
  // is unread until ticked itself.
  const [readFor, setReadFor] = useState<IncidentSummary | null>(null);
  const [asking, setAsking] = useState(false);
  const [askError, setAskError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [saved, setSaved] = useState<string | null>(null);
  const read = !!summary && readFor === summary;
  const unread = !!summary && !read;

  const ask = async () => {
    setAsking(true);
    setAskError(null);
    try {
      setSummary(await ipc.incidentSummary(inv.id));
      setReadFor(null);
    } catch (e) {
      setAskError(e instanceof Error ? e.message : String(e));
    } finally {
      setAsking(false);
    }
  };

  const save = async () => {
    setBusy(true);
    setProblem(null);
    setSaved(null);
    try {
      const bytes = await ipc.incidentReport(inv.id, audience, format, summary, read);
      const path = await saveExport(`${slug(projectName)}-incident-${audience}.${format}`, bytes, format === 'pdf' ? 'application/pdf' : 'text/markdown', useStore.getState().settings.exportFolder);
      if (path) setSaved(path);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog" role="dialog" aria-modal="true" aria-label={t('incidentReport.title')} data-region="incident-report" data-investigation={inv.id}>
        <h2>{t('incidentReport.title')}</h2>
        <p className="cv-help" data-field="incident-symptom">{inv.symptom}</p>
        <p className="cv-help">{t('incidentReport.intro')}</p>
        <fieldset className="cv-field" data-field="incident-audience">
          <legend>{t('incidentReport.audience')}</legend>
          {(['customer', 'engineer'] as const).map((a) => (
            <label key={a} className="cv-check">
              <input type="radio" name="incident-audience" value={a} checked={audience === a} onChange={() => setAudience(a)} />
              <span>
                {t(`incidentReport.${a}`)} <span className="cv-field-hint">{t(`incidentReport.${a}Hint`)}</span>
              </span>
            </label>
          ))}
        </fieldset>
        <label className="cv-field">
          <span>{t('incidentReport.format')}</span>
          <select className="cv-input" data-field="incident-format" value={format} onChange={(e) => setFormat(e.target.value === 'md' ? 'md' : 'pdf')}>
            <option value="pdf">{t('incidentReport.pdf')}</option>
            <option value="md">{t('incidentReport.md')}</option>
          </select>
        </label>
        <section className="cv-report-summary" aria-label={t('modelSummary.offer')} data-region="incident-summary">
          <div className="cv-report-summary-head">
            <strong>{t('modelSummary.offer')}</strong>
            <button type="button" className="cv-btn" data-action="incident-summary-ask" disabled={asking || busy} onClick={() => void ask()}>
              {asking ? t('modelSummary.asking') : summary ? t('modelSummary.again') : t('modelSummary.ask')}
            </button>
            {summary && (
              <button type="button" className="cv-btn" data-action="incident-summary-remove" disabled={asking || busy} onClick={() => { setSummary(null); setReadFor(null); }}>
                {t('modelSummary.remove')}
              </button>
            )}
          </div>
          {!summary && !askError && <p className="cv-field-hint">{t('incidentReport.summaryNote')}</p>}
          {askError && <p className="cv-field-hint cv-report-summary-error" role="alert" data-hint="incident-summary-error">{askError}</p>}
          {summary && (
            <>
              <p className="cv-report-summary-label" data-hint="incident-summary-label">{t('modelSummary.label', { model: summary.model })}</p>
              <ul className="cv-report-summary-text" data-field="incident-summary-text">
                {summary.sentences.map((s, n) => <li key={n}>{s}</li>)}
              </ul>
              {summary.dropped > 0 && <p className="cv-field-hint">{t('modelSummary.dropped', { count: summary.dropped })}</p>}
              {summary.withheldFacts > 0 && <p className="cv-field-hint">{t('modelSummary.withheld', { count: summary.withheldFacts })}</p>}
              <label className="cv-check cv-check-inline">
                <input type="checkbox" data-field="incident-summary-read" checked={read} disabled={asking} onChange={(e) => setReadFor(e.target.checked ? summary : null)} />
                {t('modelSummary.reviewed')}
              </label>
              {unread && <p className="cv-field-hint" data-hint="incident-summary-unread">{t('incidentReport.needsTick')}</p>}
            </>
          )}
        </section>
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        {saved && <p className="cv-help" role="status" data-hint="incident-saved">{t('incidentReport.saved', { path: saved })}<ShowInFolder path={saved} /></p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-action="incident-cancel" data-escape onClick={onClose}>{t('incidentReport.cancel')}</button>
          <button type="button" className="cv-btn cv-btn-primary" data-action="incident-export" disabled={busy || asking || unread} onClick={() => void save()}>
            {busy ? t('incidentReport.exporting') : t('incidentReport.export')}
          </button>
        </div>
      </div>
    </div>
  );
}
