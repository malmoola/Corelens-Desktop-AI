/**
 * The selected collection run against an earlier one — what
 * appeared, what went and what changed, in devices, links, CDP/LLDP
 * neighbours, routing neighbours, routes and overlays. Devices are matched
 * by serial and MAC in Rust (`corelens-topology/src/diff.rs`), so a switch
 * reached on another address, or renamed, is the same switch. Below that,
 * every table a device returned in either run, fact by fact, a device at a
 * time and opened on demand, since a busy switch's tables run long. A table
 * read in only one of the two runs has all its facts new or gone.
 */
import { useState } from 'react';

import { t } from '../i18n';
import { saveExport } from '../lib/exports';
import { ipc, type CollectionDiff, type CollectionRunSummary, type FactChange, type RunChange } from '../lib/ipc';
import { asDiffRows, diffCsv, diffMarkdown, groupedFacts } from '../lib/runDiff';
import { useStore } from '../state/store';

const KINDS: RunChange['kind'][] = ['device', 'link', 'neighbor', 'routing_neighbor', 'route', 'overlay'];

/** One device's fact changes, as a summary that opens onto its table. */
function DeviceFacts({ device, facts }: { device: string; facts: FactChange[] }) {
  const [open, setOpen] = useState(false);
  const tables = new Set(facts.map((f) => f.table)).size;
  return (
    <details data-device={device} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{t('collect.diff.facts.device', { device, count: facts.length, tables: t('collect.diff.facts.tables', { count: tables }) })}</summary>
      {open && (
        <table className="cv-table" data-region="collect-diff-facts-table">
          <thead>
            <tr>
              <th>{t('collect.diff.facts.table')}</th>
              <th>{t('collect.diff.facts.key')}</th>
              <th>{t('collect.diff.change')}</th>
              <th>{t('collect.diff.facts.column')}</th>
              <th>{t('collect.diff.before')}</th>
              <th>{t('collect.diff.after')}</th>
            </tr>
          </thead>
          <tbody>
            {facts.flatMap((f, i) => {
              const columns = f.columns.length ? f.columns : [{ column: '', before: '', after: '' }];
              const span = columns.length;
              return columns.map((c, j) => (
                <tr key={`${i}-${j}`} data-change={f.change} data-table={f.table} className={f.change === 'lost' ? 'is-warning' : undefined}>
                  {j === 0 && <td rowSpan={span}>{f.table}</td>}
                  {j === 0 && <td rowSpan={span} className="cv-mono">{f.key || '—'}</td>}
                  {j === 0 && <td rowSpan={span}>{t(`collect.diff.fact.${f.change}`, { table: f.table })}</td>}
                  <td className="cv-mono">{c.column || '—'}</td>
                  <td className="cv-mono">{c.before || '—'}</td>
                  <td className="cv-mono">{c.after || '—'}</td>
                </tr>
              ));
            })}
          </tbody>
        </table>
      )}
    </details>
  );
}

export function CollectionRunDiff({ runs, selected }: { runs: CollectionRunSummary[]; selected: string }) {
  const earlier = runs.filter((r) => r.id !== selected && !r.planOnly);
  const [before, setBefore] = useState('');
  const [diff, setDiff] = useState<CollectionDiff | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const label = (id: string) => {
    const r = runs.find((x) => x.id === id);
    return r ? `${id} (${new Date(r.startedMs).toLocaleString()})` : id;
  };
  const facts = diff ? groupedFacts(diff) : [];
  const factDevices = [...new Set(facts.map((f) => f.device))];
  const compare = () => {
    setProblem(null);
    void ipc.collectionDiff(before, selected).then(setDiff).catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  const save = (ext: 'md' | 'csv') => {
    if (!diff) return;
    const rows = asDiffRows(diff);
    const body = ext === 'md' ? diffMarkdown(t('collect.diff.title'), label(before), label(selected), rows) : diffCsv(rows);
    void saveExport(`collection-diff-${before}-${selected}.${ext}`, body, ext === 'md' ? 'text/markdown' : 'text/csv', useStore.getState().settings.exportFolder)
      .then((path) => setNote(path ? t('trace.exported', { path }) : null))
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  return (
    <section data-region="collect-diff">
      <h3>{t('collect.diff.heading')}</h3>
      <div className="cv-discover-form">
        <label className="cv-field cv-field-narrow">
          <span>{t('collect.diff.against')}</span>
          <select className="cv-input" value={before} onChange={(e) => { setBefore(e.target.value); setDiff(null); }}>
            <option value="">{earlier.length ? t('collect.diff.choose') : t('collect.diff.none')}</option>
            {earlier.map((r) => <option key={r.id} value={r.id}>{label(r.id)}</option>)}
          </select>
        </label>
        <button type="button" className="cv-btn" disabled={!before} onClick={compare}>{t('collect.diff.compare')}</button>
        {diff && (
          <>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => save('md')}>{t('cpath.exportMarkdown')}</button>
            <button type="button" className="cv-btn cv-btn-small" onClick={() => save('csv')}>{t('cpath.exportCsv')}</button>
          </>
        )}
      </div>
      {problem && <p className="cv-problem">{problem}</p>}
      {!problem && note && <p className="cv-help">{note}</p>}
      {diff && (
        <>
          <p className="cv-help" data-region="collect-diff-counts">
            {diff.changes.length === 0 && facts.length === 0
              ? t('collect.diff.same')
              : [
                  ...diff.counts.filter((c) => c.new + c.lost + c.changed > 0).map((c) => t('collect.diff.count', { kind: t(`collect.diff.kind.${c.kind}`), new: c.new, lost: c.lost, changed: c.changed })),
                  ...(facts.length ? [t('collect.diff.factCount', { count: facts.length, devices: t('collect.diff.factDevices', { count: factDevices.length }) })] : []),
                ].join(' · ')}
          </p>
          {diff.changes.length > 0 && (
            <table className="cv-table" data-region="collect-diff-table">
              <thead>
                <tr>
                  <th>{t('collect.diff.what')}</th>
                  <th>{t('collect.diff.change')}</th>
                  <th>{t('collect.diff.before')}</th>
                  <th>{t('collect.diff.after')}</th>
                </tr>
              </thead>
              <tbody>
                {KINDS.flatMap((k) => diff.changes.filter((c) => c.kind === k)).map((c, i) => (
                  <tr key={i} data-change={c.change} className={c.change === 'lost' ? 'is-warning' : undefined}>
                    <td>{c.subject}</td>
                    <td>{t(`collect.diff.${c.change}`, { kind: t(`collect.diff.kind.${c.kind}`) })}</td>
                    <td className="cv-mono">{c.before || '—'}</td>
                    <td className="cv-mono">{c.after || '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {facts.length > 0 && (
            <div data-region="collect-diff-facts">
              <h4>{t('collect.diff.facts.heading')}</h4>
              <p className="cv-help">{t('collect.diff.facts.help')}</p>
              {factDevices.map((device) => <DeviceFacts key={device} device={device} facts={facts.filter((f) => f.device === device)} />)}
            </div>
          )}
        </>
      )}
    </section>
  );
}
