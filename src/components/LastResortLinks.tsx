/**
 * Links discovery cannot see, kept with the project: a pattern that reads
 * the far device and port from interface descriptions, and links entered
 * by hand, which replace what discovery drew on their ports. Both are
 * marked as what they are on every link they make, and are used the next
 * time the run's topology is built.
 */
import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type ManualLink } from '../lib/ipc';

/** A stored list of links, or none when what is stored does not read as one. */
export function parseManualLinks(raw: string | undefined | null): ManualLink[] {
  if (!raw) return [];
  try {
    const v: unknown = JSON.parse(raw);
    if (!Array.isArray(v)) return [];
    return v.filter((x): x is ManualLink => !!x && typeof x === 'object' && ['a', 'aPort', 'b', 'bPort'].every((k) => typeof (x as Record<string, unknown>)[k] === 'string'));
  } catch {
    return [];
  }
}

/** Whether a pattern is a regular expression with both named groups. The
 *  pattern is matched by Rust's regex engine, so its own syntax that
 *  JavaScript lacks is put into JavaScript's words before the check: a
 *  `(?P<name>` group, and inline flags such as a leading `(?i)` or a
 *  `(?i:…)` group, whose flags say nothing about whether it parses. */
export function patternProblem(pattern: string): string | null {
  const p = pattern.trim();
  if (!p) return null;
  try {
    new RegExp(p.replace(/\(\?P</g, '(?<').replace(/\(\?[imsuxUR-]+\)/g, '').replace(/\(\?[imsuxUR-]+:/g, '(?:'));
  } catch {
    return t('collect.lastResort.patternInvalid');
  }
  return /\(\?P?<device>/.test(p) && /\(\?P?<port>/.test(p) ? null : t('collect.lastResort.patternGroups');
}

const EMPTY: ManualLink = { a: '', aPort: '', b: '', bPort: '' };

export function LastResortLinks({ projectId, onProblem }: { projectId: string; onProblem: (message: string | null) => void }) {
  const [pattern, setPattern] = useState('');
  const [links, setLinks] = useState<ManualLink[]>([]);
  const [draft, setDraft] = useState<ManualLink>(EMPTY);
  const [saved, setSaved] = useState(false);

  useEffect(() => {
    void ipc.getSettings().then((s) => {
      setPattern(s.linkDescriptionPattern ?? '');
      setLinks(parseManualLinks(s.manualLinks));
    }).catch(() => { setPattern(''); setLinks([]); });
  }, [projectId]);

  const fail = (e: unknown) => onProblem(e instanceof Error ? e.message : String(e));

  const savePattern = () => {
    const problem = patternProblem(pattern);
    if (problem) { onProblem(problem); return; }
    onProblem(null);
    void ipc.setSetting('linkDescriptionPattern', pattern.trim() || null).then(() => setSaved(true)).catch(fail);
  };

  const store = (next: ManualLink[]) => {
    setLinks(next);
    setSaved(true);
    void ipc.setSetting('manualLinks', next.length ? JSON.stringify(next) : null).catch(fail);
  };

  const add = () => {
    const l = { a: draft.a.trim(), aPort: draft.aPort.trim(), b: draft.b.trim(), bPort: draft.bPort.trim() };
    if (!l.a || !l.aPort || !l.b || !l.bPort) { onProblem(t('collect.lastResort.needAll')); return; }
    onProblem(null);
    store([...links, l]);
    setDraft(EMPTY);
  };

  const field = (key: keyof ManualLink, label: string) => (
    <label className="cv-field cv-field-narrow">
      <span>{label}</span>
      <input className="cv-input cv-mono" value={draft[key]} spellCheck={false} onChange={(e) => setDraft({ ...draft, [key]: e.target.value })} data-field={`manual-${key}`} />
    </label>
  );

  return (
    <details className="cv-crawl-table" data-region="collect-last-resort">
      <summary>{t('collect.lastResort.heading')} ({links.length})</summary>
      <p className="cv-help">{t('collect.lastResort.help')}</p>
      <div className="cv-discover-form">
        <label className="cv-field">
          <span>{t('collect.lastResort.pattern')}</span>
          <input className="cv-input cv-mono" value={pattern} spellCheck={false} placeholder="^TO (?P<device>\S+) (?P<port>\S+)" onChange={(e) => { setPattern(e.target.value); setSaved(false); }} data-field="description-pattern" />
          <span className="cv-field-hint">{t('collect.lastResort.patternHint')}</span>
        </label>
        <button type="button" className="cv-btn cv-btn-small" onClick={savePattern}>{t('collect.lastResort.savePattern')}</button>
      </div>
      <h4>{t('collect.lastResort.manual')}</h4>
      {links.length > 0 && (
        <table className="cv-tr-table" data-region="collect-manual-links">
          <thead><tr><th>{t('collect.linkFrom')}</th><th>{t('collect.linkTo')}</th><th /></tr></thead>
          <tbody>
            {links.map((l, i) => (
              <tr key={`${l.a}-${l.aPort}-${l.b}-${l.bPort}-${i}`}>
                <td>{l.a} <span className="cv-mono">{l.aPort}</span></td>
                <td>{l.b} <span className="cv-mono">{l.bPort}</span></td>
                <td><button type="button" className="cv-btn cv-btn-small" onClick={() => store(links.filter((_, j) => j !== i))}>{t('collect.lastResort.remove')}</button></td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <div className="cv-discover-form">
        {field('a', t('collect.lastResort.deviceA'))}
        {field('aPort', t('collect.lastResort.portA'))}
        {field('b', t('collect.lastResort.deviceB'))}
        {field('bPort', t('collect.lastResort.portB'))}
        <button type="button" className="cv-btn cv-btn-small" onClick={add}>{t('collect.lastResort.add')}</button>
      </div>
      {saved && <p className="cv-help" data-region="collect-last-resort-saved">{t('collect.lastResort.saved')}</p>}
    </details>
  );
}
