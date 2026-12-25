/**
 * Choosing a PDF report: one of the templates, then the sections, each on
 * or off. The template chooses sections; the choice is still the
 * engineer's. The as-built's sections are read from a collection run,
 * chosen here, the newest by default.
 *
 * A summary of that run written by a model may be added to the Summary.
 * It is shown here under its label first, and the PDF is made with it only
 * once the engineer has ticked that they read it.
 *
 * The before-and-after of two backup runs and the checks on the after one
 * are read from a pair chosen here, the newest two by default.
 */
import { useEffect, useRef, useState } from 'react';

import { AS_BUILT_SECTIONS, REPORT_TEMPLATES, SECTION_LABEL, type ReportSection, type ReportTemplate } from '../lib/reportPdf';
import type { AsBuiltSummary, BackupRunSummary, CollectionRunSummary } from '../lib/ipc';
import { describeStamp } from '../lib/fileNames';
import { useStore } from '../state/store';
import { summaryNotes, utc } from '../lib/reportData';
import { t } from '../i18n';
import { keepKeyboardIn } from '../lib/keptKeyboard';

const ALL_SECTIONS = Object.keys(SECTION_LABEL) as ReportSection[];

export function ReportDialog({
  pages,
  runs,
  backupRuns = [],
  busy,
  onMake,
  onSummarise,
  onClose,
}: {
  /** How many pages of drawings the report will carry. */
  pages: number;
  /** The project's collection runs that collected something, newest first. */
  runs: CollectionRunSummary[];
  /** The backup runs in the backup folder, newest first. */
  backupRuns?: BackupRunSummary[];
  busy: boolean;
  onMake: (template: ReportTemplate, sections: ReportSection[], runId: string | null, summary: { summary: AsBuiltSummary; reviewed: boolean } | null, pair: { before: string | null; after: string } | null) => void;
  /** Asks the model chosen in Settings → AI for a summary of the run. */
  onSummarise: (runId: string) => Promise<AsBuiltSummary>;
  onClose: () => void;
}) {
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const [template, setTemplate] = useState<ReportTemplate>(REPORT_TEMPLATES[0]!);
  const [sections, setSections] = useState<Set<ReportSection>>(new Set(REPORT_TEMPLATES[0]!.sections));
  const [runId, setRunId] = useState<string>('');
  // The newest run, once the list arrives, unless one was chosen.
  const chosen = runs.some((r) => r.id === runId) ? runId : (runs[0]?.id ?? '');
  const fromRun = template.id === 'asbuilt' || AS_BUILT_SECTIONS.some((s) => sections.has(s));
  // The backup pair: the newest run after, the one before it before, until
  // either is chosen. An empty before is no comparison.
  const [pickedBefore, setPickedBefore] = useState<string | null>(null);
  const [pickedAfter, setPickedAfter] = useState<string | null>(null);
  const hasRun = (s: string | null) => s !== null && backupRuns.some((r) => r.stamp === s);
  const pairAfter = hasRun(pickedAfter) ? pickedAfter! : (backupRuns[0]?.stamp ?? '');
  // None where no earlier run shares a device with the after run: a pair of
  // two others would compare nothing.
  const comparable = backupRuns.find((r) => r.stamp === pairAfter)?.previous ?? '';
  const pairBefore = pickedBefore === '' ? '' : hasRun(pickedBefore) ? pickedBefore! : comparable;
  const fromBackups = sections.has('backupCompare') || sections.has('backupChecks');
  // The checks are read from the after run alone, with a before or without.
  const pair = fromBackups && backupRuns.length >= 2 && pairAfter && pairBefore !== pairAfter ? { before: pairBefore || null, after: pairAfter } : null;
  const [summary, setSummary] = useState<AsBuiltSummary | null>(null);
  // The summary the engineer ticked as read: a tick is for that summary
  // alone, so one that arrives afterwards is unread until ticked itself.
  const [readFor, setReadFor] = useState<AsBuiltSummary | null>(null);
  const [asking, setAsking] = useState(false);
  const [askError, setAskError] = useState<string | null>(null);
  // A summary is offered for the Summary section of a run's as-built, and
  // is of one run: another chosen leaves it out.
  const offered = fromRun && !!chosen && sections.has('summary');
  const held = offered && summary?.runId === chosen ? summary : null;
  const reviewed = !!held && readFor === held;
  const unread = !!held && !reviewed;
  const ask = async () => {
    const run = chosen;
    setAsking(true);
    setAskError(null);
    setReadFor(null);
    try {
      setSummary(await onSummarise(run));
    } catch (err) {
      setSummary(null);
      setAskError(err instanceof Error ? err.message : String(err));
    } finally {
      setAsking(false);
    }
  };
  const first = useRef<HTMLInputElement>(null);
  useEffect(() => first.current?.focus(), []);
  // Escape leaves it wherever the focus is. Heard on the dialog alone it
  // needed the focus inside it, and in WebKit a click on one of its radios,
  // ticks or buttons leaves the focus on nothing.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented) onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  const choose = (option: ReportTemplate) => {
    setTemplate(option);
    setSections(new Set(option.sections));
  };

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-report-dialog" role="dialog" aria-modal="true" aria-label={t('report.dialog')}>
        <h2>{t('report.dialog')}</h2>
        <fieldset className="cv-report-templates">
          <legend>{t('report.template')}</legend>
          {REPORT_TEMPLATES.map((option, i) => (
            <label key={option.id} className={`cv-report-template${template.id === option.id ? ' is-on' : ''}`}>
              <input ref={i === 0 ? first : undefined} type="radio" name="cv-report-template" checked={template.id === option.id} onChange={() => choose(option)} />
              <span>
                <strong>{option.name}</strong>
                <small>{option.purpose}</small>
              </span>
            </label>
          ))}
        </fieldset>
        <fieldset className="cv-report-sections">
          <legend>{t('report.sections')}</legend>
          {ALL_SECTIONS.map((s) => (
            <label key={s} className="cv-check cv-check-inline">
              <input type="checkbox" checked={sections.has(s)}
                onChange={(e) => setSections((prev) => {
                  const next = new Set(prev);
                  if (e.target.checked) next.add(s);
                  else next.delete(s);
                  return next;
                })} />
              {SECTION_LABEL[s]}
            </label>
          ))}
        </fieldset>
        {fromRun && (
          <label className="cv-field">
            <span>{t('report.run')}</span>
            {runs.length > 0 ? (
              <select className="cv-input" value={chosen} onChange={(e) => { setRunId(e.target.value); setReadFor(null); setAskError(null); }}>
                {runs.map((r) => (
                  <option key={r.id} value={r.id}>
                    {t('report.runOption', {
                      run: utc(r.startedMs),
                      how: r.source === 'import' ? t('asbuilt.imported') : t('asbuilt.live', { seed: r.seed }),
                      devices: t('plural.device', { count: r.devices }),
                    })}
                  </option>
                ))}
              </select>
            ) : null}
            <span className="cv-field-hint">{runs.length > 0 ? t('report.runNote') : t('report.runNone')}</span>
          </label>
        )}
        {fromBackups && (
          <fieldset className="cv-report-pair" data-region="report-pair">
            <legend>{t('report.pair')}</legend>
            {backupRuns.length >= 2 ? (
              <>
                <label className="cv-field cv-field-narrow">
                  <span>{t('report.pairBefore')}</span>
                  <select className="cv-input" value={pairBefore} onChange={(e) => setPickedBefore(e.target.value)}>
                    <option value="">{t('report.pairNone')}</option>
                    {backupRuns.map((r) => (
                      <option key={r.stamp} value={r.stamp}>{describeStamp(r.stamp, timeFormat)} · {t('plural.device', { count: r.devices })}</option>
                    ))}
                  </select>
                </label>
                <label className="cv-field cv-field-narrow">
                  <span>{t('report.pairAfter')}</span>
                  <select className="cv-input" value={pairAfter} onChange={(e) => setPickedAfter(e.target.value)}>
                    {backupRuns.map((r) => (
                      <option key={r.stamp} value={r.stamp}>{describeStamp(r.stamp, timeFormat)} · {t('plural.device', { count: r.devices })}</option>
                    ))}
                  </select>
                </label>
                {!pairBefore && !comparable && <span className="cv-field-hint" data-region="report-pair-none">{t('report.pairNoBefore')}</span>}
                <span className="cv-field-hint">{t('report.pairNote')}</span>
              </>
            ) : (
              <span className="cv-field-hint">{t('report.pairNoRuns')}</span>
            )}
          </fieldset>
        )}
        {offered && (
          <section className="cv-report-summary" aria-label={t('modelSummary.offer')}>
            <div className="cv-report-summary-head">
              <strong>{t('modelSummary.offer')}</strong>
              <button type="button" className="cv-btn" disabled={asking || busy} onClick={() => void ask()}>
                {asking ? t('modelSummary.asking') : held ? t('modelSummary.again') : t('modelSummary.ask')}
              </button>
              {held && (
                <button type="button" className="cv-btn" disabled={asking || busy} onClick={() => { setSummary(null); setReadFor(null); }}>
                  {t('modelSummary.remove')}
                </button>
              )}
            </div>
            {!held && !askError && <p className="cv-field-hint">{t('modelSummary.note')}</p>}
            {askError && <p className="cv-field-hint cv-report-summary-error" role="alert">{askError}</p>}
            {held && (
              <>
                <p className="cv-report-summary-label">{t('modelSummary.label', { model: held.model })}</p>
                <ul className="cv-report-summary-text">
                  {held.sentences.map((s, i) => <li key={i}>{s.text}</li>)}
                </ul>
                {held.dropped > 0 && <p className="cv-field-hint">{t('modelSummary.dropped', { count: held.dropped })}</p>}
                {summaryNotes(held).map((note) => <p key={note} className="cv-field-hint">{note}</p>)}
                <label className="cv-check cv-check-inline">
                  <input type="checkbox" checked={reviewed} disabled={asking} onChange={(e) => setReadFor(e.target.checked ? held : null)} />
                  {t('modelSummary.reviewed')}
                </label>
                {unread && <p className="cv-field-hint">{t('modelSummary.needsTick')}</p>}
              </>
            )}
          </section>
        )}
        <p className="cv-help">
          {sections.has('diagrams') && !(template.id === 'asbuilt' && chosen) ? `${t('report.drawings', { count: pages })} ` : ''}
          {sections.has('diffs') ? `${t('report.changesNote')} ` : ''}
          {t('report.local')}
        </p>
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" onClick={onClose}>{t('report.cancel')}</button>
          <button type="button" className="cv-btn cv-btn-start" disabled={busy || asking || sections.size === 0 || unread}
            onClick={() => onMake(template, ALL_SECTIONS.filter((s) => sections.has(s)), fromRun && chosen ? chosen : null, held ? { summary: held, reviewed } : null, pair)}>
            {busy ? t('report.making') : t('report.make')}
          </button>
        </div>
      </div>
    </div>
  );
}
