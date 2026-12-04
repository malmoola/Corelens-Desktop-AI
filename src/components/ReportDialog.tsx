/**
 * Choosing a PDF report: one of the templates, then the sections, each on
 * or off. The template chooses sections; the choice is still the
 * engineer's. The as-built's sections are read from a collection run,
 * chosen here, the newest by default.
 */
import { useEffect, useRef, useState } from 'react';

import { AS_BUILT_SECTIONS, REPORT_TEMPLATES, SECTION_LABEL, type ReportSection, type ReportTemplate } from '../lib/reportPdf';
import type { CollectionRunSummary } from '../lib/ipc';
import { utc } from '../lib/reportData';
import { t } from '../i18n';
import { keepKeyboardIn } from '../lib/keptKeyboard';

const ALL_SECTIONS = Object.keys(SECTION_LABEL) as ReportSection[];

export function ReportDialog({
  pages,
  runs,
  busy,
  onMake,
  onClose,
}: {
  /** How many pages of drawings the report will carry. */
  pages: number;
  /** The project's collection runs that collected something, newest first. */
  runs: CollectionRunSummary[];
  busy: boolean;
  onMake: (template: ReportTemplate, sections: ReportSection[], runId: string | null) => void;
  onClose: () => void;
}) {
  const [template, setTemplate] = useState<ReportTemplate>(REPORT_TEMPLATES[0]!);
  const [sections, setSections] = useState<Set<ReportSection>>(new Set(REPORT_TEMPLATES[0]!.sections));
  const [runId, setRunId] = useState<string>('');
  // The newest run, once the list arrives, unless one was chosen.
  const chosen = runs.some((r) => r.id === runId) ? runId : (runs[0]?.id ?? '');
  const fromRun = template.id === 'asbuilt' || AS_BUILT_SECTIONS.some((s) => sections.has(s));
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
              <select className="cv-input" value={chosen} onChange={(e) => setRunId(e.target.value)}>
                {runs.map((r) => (
                  <option key={r.id} value={r.id}>
                    {t('report.runOption', {
                      run: r.id,
                      how: r.source === 'import' ? t('asbuilt.imported') : t('asbuilt.live', { seed: r.seed }),
                      time: utc(r.finishedMs ?? r.startedMs),
                      devices: t('plural.device', { count: r.devices }),
                    })}
                  </option>
                ))}
              </select>
            ) : null}
            <span className="cv-field-hint">{runs.length > 0 ? t('report.runNote') : t('report.runNone')}</span>
          </label>
        )}
        <p className="cv-help">
          {sections.has('diagrams') && !(template.id === 'asbuilt' && chosen) ? `${t('report.drawings', { count: pages })} ` : ''}
          {sections.has('diffs') ? `${t('report.changesNote')} ` : ''}
          {t('report.local')}
        </p>
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" onClick={onClose}>{t('report.cancel')}</button>
          <button type="button" className="cv-btn cv-btn-start" disabled={busy || sections.size === 0}
            onClick={() => onMake(template, ALL_SECTIONS.filter((s) => sections.has(s)), fromRun && chosen ? chosen : null)}>
            {busy ? t('report.making') : t('report.make')}
          </button>
        </div>
      </div>
    </div>
  );
}
