import { Fragment, useEffect, useMemo, useState } from 'react';

import {
  baselineProblem,
  baselineVerdicts,
  differences,
  groupChoices,
  judgeBaselinesNow,
  matches,
  parseIgnore,
  takenMs,
} from '../lib/baselines';
import { ipc, type Baseline, type BaselineGroupKind, type BaselineLine, type BaselineVerdict } from '../lib/ipc';
import { useKept } from '../lib/keptState';
import { allNodes } from '../lib/pages';
import { formatTime } from '../lib/timeFormat';
import { useStore } from '../state/store';
import { t, type MessageKey } from '../i18n';

const KINDS: BaselineGroupKind[] = ['all', 'site', 'role', 'vendor', 'tag', 'device'];

/** A golden configuration being written: the ignore patterns as typed. */
type Draft = { id?: string; name: string; groupKind: BaselineGroupKind; groupValue: string; ignoreText: string; text: string };

/** A backup handed over to start a golden configuration from. */
export type BaselineStart = { device: string; text: string };

const groupLabel = (b: Pick<Baseline, 'groupKind' | 'groupValue'>) =>
  b.groupKind === 'all' ? t('baselines.group.all') : t('baselines.groupIs', { kind: t(`baselines.group.${b.groupKind}` as MessageKey), value: b.groupValue });

function Lines({ sign, lines }: { sign: '-' | '+'; lines: BaselineLine[] }) {
  return (
    <>
      {lines.map((l, i) => (
        <span key={`${sign}${l.line}-${i}`} className={sign === '-' ? 'is-removed' : 'is-added'}>
          {sign} {l.section.length > 0 && <span className="cv-muted">{l.section.join(' › ')} › </span>}
          {l.text}
          {'\n'}
        </span>
      ))}
    </>
  );
}

/**
 * Golden configurations: an approved configuration for a group of devices,
 * and every device's newest configuration, from its backups and from the
 * collection runs, judged against the ones its group has. Nothing is sent
 * to a device.
 *
 * Its own component because the Backups panel already carries capture,
 * browsing, before-and-after, checks and search.
 */
export function BackupBaselines({ refresh, start, onStarted }: { refresh: number; start: BaselineStart | null; onStarted: () => void }) {
  const doc = useStore((s) => s.doc);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const [baselines, setBaselines] = useState<Baseline[]>([]);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [onlyDiffering, setOnlyDiffering] = useState(false);
  const [verdicts] = useKept(baselineVerdicts);
  const [judgeProblem] = useKept(baselineProblem);

  const load = () => {
    void ipc
      .listBaselines()
      .then(setBaselines)
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  useEffect(load, []);
  // Judged as the tab opens and as each group of a backup run ends: what is
  // on disk has changed, whether or not the panel was on the screen for it.
  useEffect(() => {
    void judgeBaselinesNow();
  }, [refresh]);

  // A backup handed over from the captures list starts a new one, for that
  // device alone until someone says otherwise.
  useEffect(() => {
    if (!start) return;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- takes a one-shot request, acts on it and clears it
    setDraft({ name: start.device, groupKind: 'device', groupValue: start.device, ignoreText: '', text: start.text });
    setProblem(null);
    onStarted();
  }, [start, onStarted]);

  const choices = useMemo(() => (draft ? groupChoices(allNodes(doc), draft.groupKind) : []), [doc, draft]);

  const save = () => {
    if (!draft) return;
    setProblem(null);
    setSaving(true);
    void ipc
      .saveBaseline({ id: draft.id, name: draft.name, groupKind: draft.groupKind, groupValue: draft.groupValue, ignore: parseIgnore(draft.ignoreText), text: draft.text })
      .then(() => {
        setDraft(null);
        load();
        void judgeBaselinesNow();
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)))
      .finally(() => setSaving(false));
  };

  const remove = (id: string) => {
    setProblem(null);
    void ipc
      .deleteBaseline(id)
      .then(() => {
        setDeleting(null);
        load();
        void judgeBaselinesNow();
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };

  const shown = (verdicts ?? []).filter((v) => !onlyDiffering || !matches(v));
  const differing = (verdicts ?? []).filter((v) => !matches(v)).length;
  const key = (v: BaselineVerdict) => `${v.baselineId}|${v.source}|${v.device}|${v.address ?? ''}`;
  const taken = (v: BaselineVerdict) => {
    const ms = takenMs(v);
    return ms ? formatTime(ms, timeFormat) : '';
  };

  return (
    <section className="cv-baselines" data-region="baselines">
      <h4 className="cv-backup-head">{t('baselines.title')}</h4>
      <p className="cv-help">{t('baselines.hint')}</p>

      {baselines.length > 0 && (
        <table className="cv-table cv-baselines-list">
          <thead>
            <tr>
              <th>{t('baselines.colName')}</th>
              <th>{t('baselines.colFor')}</th>
              <th>{t('baselines.colIgnored')}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {baselines.map((b) => (
              <tr key={b.id} data-baseline={b.name}>
                <td>{b.name}</td>
                <td>{groupLabel(b)}</td>
                <td className="cv-muted">{b.ignore.length > 0 ? t('baselines.patterns', { count: b.ignore.length }) : ''}</td>
                <td className="cv-baselines-actions">
                  <button type="button" className="cv-btn cv-btn-small" data-action="edit-baseline"
                    onClick={() => setDraft({ id: b.id, name: b.name, groupKind: b.groupKind, groupValue: b.groupValue, ignoreText: b.ignore.join('\n'), text: b.text })}>
                    {t('baselines.edit')}
                  </button>
                  {deleting === b.id ? (
                    <>
                      <button type="button" className="cv-btn cv-btn-small cv-btn-danger" data-action="confirm-delete-baseline" onClick={() => remove(b.id)}>
                        {t('baselines.confirmDelete', { name: b.name })}
                      </button>
                      <button type="button" className="cv-btn cv-btn-small" onClick={() => setDeleting(null)}>{t('baselines.cancel')}</button>
                    </>
                  ) : (
                    <button type="button" className="cv-btn cv-btn-small" data-action="delete-baseline" onClick={() => setDeleting(b.id)}>
                      {t('baselines.delete')}
                    </button>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      {!draft && (
        <div className="cv-discover-actions">
          <button type="button" className="cv-btn cv-btn-small" data-action="new-baseline"
            onClick={() => setDraft({ name: '', groupKind: 'role', groupValue: '', ignoreText: '', text: '' })}>
            {t('baselines.new')}
          </button>
          <span className="cv-help">{t('baselines.fromCaptureHint')}</span>
        </div>
      )}

      {draft && (
        <form className="cv-baseline-form" data-region="baseline-form"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}>
          <label className="cv-field">
            <span>{t('baselines.name')}</span>
            <input className="cv-input" aria-label={t('baselines.name')} value={draft.name} maxLength={120} onChange={(e) => setDraft({ ...draft, name: e.target.value })} />
          </label>
          <div className="cv-baseline-group">
            <label className="cv-field cv-field-narrow">
              <span>{t('baselines.for')}</span>
              <select className="cv-input" aria-label={t('baselines.for')} value={draft.groupKind}
                onChange={(e) => setDraft({ ...draft, groupKind: e.target.value as BaselineGroupKind })}>
                {KINDS.map((k) => (
                  <option key={k} value={k}>{t(`baselines.group.${k}` as MessageKey)}</option>
                ))}
              </select>
            </label>
            {draft.groupKind !== 'all' && (
              <label className="cv-field cv-field-narrow">
                <span>{t(`baselines.group.${draft.groupKind}` as MessageKey)}</span>
                <input className="cv-input" aria-label={t(`baselines.group.${draft.groupKind}` as MessageKey)} value={draft.groupValue} list="cv-baseline-choices"
                  onChange={(e) => setDraft({ ...draft, groupValue: e.target.value })} />
                <datalist id="cv-baseline-choices">
                  {choices.map((c) => <option key={c} value={c} />)}
                </datalist>
              </label>
            )}
          </div>
          <label className="cv-field">
            <span>{t('baselines.ignore')}</span>
            <textarea className="cv-input cv-mono" aria-label={t('baselines.ignore')} rows={3} value={draft.ignoreText} spellCheck={false}
              placeholder={t('baselines.ignorePlaceholder')}
              onChange={(e) => setDraft({ ...draft, ignoreText: e.target.value })} />
          </label>
          <p className="cv-help">{t('baselines.ignoreHint')}</p>
          <label className="cv-field">
            <span>{t('baselines.text')}</span>
            <textarea className="cv-input cv-mono cv-baseline-text" aria-label={t('baselines.text')} rows={14} value={draft.text} spellCheck={false}
              onChange={(e) => setDraft({ ...draft, text: e.target.value })} />
          </label>
          <p className="cv-help">{t('baselines.textHint')}</p>
          <div className="cv-discover-actions">
            <button type="submit" className="cv-btn cv-btn-small" data-action="save-baseline"
              disabled={saving || !draft.name.trim() || !draft.text.trim() || (draft.groupKind !== 'all' && !draft.groupValue.trim())}>
              {saving ? t('baselines.saving') : t('baselines.save')}
            </button>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => { setDraft(null); setProblem(null); }}>{t('baselines.cancel')}</button>
          </div>
        </form>
      )}

      {problem && <p className="cv-discover-problem" role="alert">{problem}</p>}
      {judgeProblem && baselines.length > 0 && <p className="cv-discover-problem">{judgeProblem}</p>}

      {baselines.length > 0 && verdicts && (
        <div className="cv-baseline-verdicts" data-region="baseline-verdicts">
          <p className="cv-help" data-region="baseline-summary">
            {verdicts.length === 0
              ? t('baselines.nothingJudged')
              : t('baselines.summary', { differing, count: verdicts.length })}
          </p>
          {verdicts.length > 0 && (
            <label className="cv-check cv-check-inline">
              <input type="checkbox" checked={onlyDiffering} onChange={(e) => setOnlyDiffering(e.target.checked)} />
              {t('baselines.onlyDiffering')}
            </label>
          )}
          {shown.length > 0 && (
            <table className="cv-table cv-baseline-table">
              <thead>
                <tr>
                  <th>{t('baselines.colDevice')}</th>
                  <th>{t('baselines.colBaseline')}</th>
                  <th>{t('baselines.colFrom')}</th>
                  <th>{t('baselines.colTaken')}</th>
                  <th>{t('baselines.colResult')}</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((v) => {
                  const k = key(v);
                  const isOpen = open.has(k);
                  return (
                    <Fragment key={k}>
                      <tr data-device={v.device} data-result={matches(v) ? 'matches' : 'differs'}>
                        <td>{v.device}</td>
                        <td>{v.baselineName}</td>
                        <td>{t(v.source === 'backup' ? 'baselines.fromBackup' : 'baselines.fromCollection')}</td>
                        <td className="cv-mono">{taken(v)}</td>
                        <td>
                          <span className={`cv-baseline-result ${matches(v) ? 'is-match' : 'is-differ'}`}>{differences(v)}</span>
                          {v.secrets > 0 && (
                            <span className="cv-muted cv-baseline-secrets" data-region="baseline-secrets" title={t('baselines.secretsHint')}>
                              {t('baselines.secrets', { count: v.secrets })}
                            </span>
                          )}
                          {v.cut > 0 && (
                            <span className="cv-muted cv-baseline-secrets" data-region="baseline-cut" title={t('baselines.cutHint')}>
                              {t('baselines.cut', { count: v.cut })}
                            </span>
                          )}
                          {!matches(v) && (
                            <button type="button" className="cv-btn cv-btn-small" data-action="baseline-lines" aria-expanded={isOpen}
                              onClick={() => setOpen((prev) => {
                                const next = new Set(prev);
                                if (next.has(k)) next.delete(k); else next.add(k);
                                return next;
                              })}>
                              {isOpen ? t('baselines.hideLines') : t('baselines.showLines')}
                            </button>
                          )}
                        </td>
                      </tr>
                      {isOpen && (
                        <tr className="cv-baseline-lines-row">
                          <td colSpan={5}>
                            <pre className="cv-diff-body" data-region="baseline-lines">
                              <Lines sign="-" lines={v.missing} />
                              <Lines sign="+" lines={v.extra} />
                            </pre>
                            {v.truncated && <p className="cv-help">{t('baselines.truncated')}</p>}
                          </td>
                        </tr>
                      )}
                    </Fragment>
                  );
                })}
              </tbody>
            </table>
          )}
        </div>
      )}
    </section>
  );
}
