/**
 * Two collection runs compared, as the run timeline shows them: what
 * appeared, what went and what changed, in devices, links, CDP/LLDP
 * neighbours, routing neighbours, routes and overlays, with a count per
 * kind. Devices are matched by serial and MAC in Rust
 * (`corelens-topology/src/diff.rs`), so a switch reached on another
 * address, or renamed, is the same switch. A device one of the runs did
 * not visit is named as not visited, and so is what only it reported,
 * never counted as gone or new.
 *
 * Below that, every table a device returned in either run, fact by fact,
 * a device at a time, since a busy switch's tables run long: a comparison
 * of a few facts opens every device, a long one leaves them shut until
 * opened. Each fact names, on each side, the command it was read from and
 * when its reply arrived. A table read in only one of the two runs says
 * that it was not collected in the other.
 *
 * The whole comparison goes out as Markdown or CSV, the commands with it.
 */
import { useMemo, useState } from 'react';

import { t } from '../i18n';
import { saveExport, slug } from '../lib/exports';
import type { RunChange, SourcedDiff, SourcedFact } from '../lib/ipc';
import { asDiffRows, diffCsv, diffMarkdown, groupedFacts } from '../lib/runDiff';
import { citeLabel } from '../lib/runTimeline';
import { columnName, factColumns, tableName } from '../lib/discoveryNames';
import { useStore } from '../state/store';
import { ShowInFolder, useWrittenPath } from './ShowInFolder';
import { useTimes } from './useTimes';

const KINDS: RunChange['kind'][] = ['device', 'link', 'neighbor', 'routing_neighbor', 'route', 'overlay'];
/** Up to this many facts, every device's table is open when the comparison is drawn. */
const OPEN_UP_TO = 40;
/** A change or a fact that took something away. */
const gone = (change: string) => change === 'lost' || change === 'noneFound';

/** One device's fact changes, as a summary that opens onto its table. */
function DeviceFacts({ device, facts, diff, startOpen }: { device: string; facts: SourcedFact[]; diff: SourcedDiff; startOpen: boolean }) {
  const [open, setOpen] = useState(startOpen);
  const times = useTimes();
  const tables = new Set(facts.map((f) => f.table)).size;
  return (
    <details data-device={device} open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{t('collect.diff.facts.device', { device, count: facts.length, tables: t('collect.diff.facts.tables', { count: tables }) })}</summary>
      {open && (
        <div className="cv-table-scroll cv-diff-scroll">
        <table className="cv-table cv-diff-table" data-region="run-timeline-facts-table">
          <thead>
            <tr>
              <th>{t('collect.diff.facts.table')}</th>
              <th>{t('collect.diff.facts.key')}</th>
              <th>{t('collect.diff.change')}</th>
              <th>{t('collect.diff.facts.column')}</th>
              <th>{t('collect.diff.before')}</th>
              <th>{t('collect.diff.after')}</th>
              <th>{t('collect.diff.facts.readFrom')}</th>
            </tr>
          </thead>
          <tbody>
            {facts.flatMap((f, i) => {
              const read = factColumns(f.columns);
              const columns = read.length ? read : [{ column: '', before: '', after: '' }];
              const span = columns.length;
              return columns.map((c, j) => (
                <tr key={`${i}-${j}`} data-device={f.device} data-change={f.change} data-table={f.table} className={gone(f.change) ? 'is-warning' : undefined}>
                  {j === 0 && <td rowSpan={span}>{tableName(f.table)}</td>}
                  {j === 0 && <td rowSpan={span} className="cv-mono">{f.key || '—'}</td>}
                  {j === 0 && <td rowSpan={span}>{t(`collect.diff.fact.${f.change}`, { table: tableName(f.table) })}</td>}
                  <td>{c.column ? columnName(c.column) : '—'}</td>
                  <td className="cv-mono"><div className="cv-diff-value">{c.before || '—'}</div></td>
                  <td className="cv-mono"><div className="cv-diff-value">{c.after || '—'}</div></td>
                  {j === 0 && (
                    <td rowSpan={span}>
                      {(['before', 'after'] as const).flatMap((side) =>
                        (side === 'before' ? f.beforeCite : f.afterCite).map((cite, k) => {
                          const l = citeLabel(cite, diff[side].atKind, f.device, times.when);
                          return <span key={`${side}${k}`} className="cv-timeline-cite" data-cite={side} title={l.title}>{t(`timeline.side.${side}`)}: {l.text}</span>;
                        }),
                      )}
                    </td>
                  )}
                </tr>
              ));
            })}
          </tbody>
        </table>
        </div>
      )}
    </details>
  );
}

/** `label` names a run as the timeline does: when it was taken. */
export function RunComparison({ diff, label }: { diff: SourcedDiff; label: (runId: string) => string }) {
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [written, keepWritten] = useWrittenPath(note);
  const facts = useMemo(() => groupedFacts(diff), [diff]);
  const factDevices = useMemo(() => [...new Set(facts.map((f) => f.device))], [facts]);
  const { before, after } = diff;
  const save = (ext: 'md' | 'csv') => {
    setProblem(null);
    setNote(null);
    const rows = asDiffRows(diff);
    const body = ext === 'md' ? diffMarkdown(t('collect.diff.title'), label(before.id), label(after.id), rows) : diffCsv(rows);
    void saveExport(`collection-diff-${slug(label(before.id))}-${slug(label(after.id))}.${ext}`, body, ext === 'md' ? 'text/markdown' : 'text/csv', useStore.getState().settings.exportFolder)
      .then((path) => {
        const line = path ? t('trace.exported', { path }) : null;
        if (line && path) keepWritten(line, path);
        setNote(line);
      })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  const counted = diff.counts.filter((c) => c.new + c.lost + c.changed > 0);
  const same = diff.changes.length === 0 && facts.length === 0;
  return (
    <div data-region="run-timeline-diff" data-before={before.id} data-after={after.id}>
      <p className="cv-help">{t('timeline.diffHead', { before: label(before.id), after: label(after.id), facts: diff.facts.length })}</p>
      <p className="cv-help" data-region="run-timeline-counts">
        {same
          ? t('collect.diff.same')
          : [
              ...counted.map((c) => t('collect.diff.count', { kind: t(`collect.diff.kind.${c.kind}`), new: c.new, lost: c.lost, changed: c.changed })),
              ...(facts.length ? [t('collect.diff.factCount', { count: facts.length, devices: t('collect.diff.factDevices', { count: factDevices.length }) })] : []),
            ].join(' · ')}
      </p>
      {diff.notVisited.length > 0 && (
        <p className="cv-help" data-region="run-timeline-notvisited">{t('timeline.notVisited', { devices: [...new Set(diff.notVisited.map((n) => n.device))].join(', ') })}</p>
      )}
      {diff.withheld.length > 0 && <p className="cv-help is-warning" data-region="run-timeline-withheld">{t('whatChanged.withheld', { parts: diff.withheld.join('; ') })}</p>}
      {!same && (
        <div className="cv-discover-form">
          <button type="button" className="cv-btn cv-btn-small" data-action="export-diff-md" onClick={() => save('md')}>{t('cpath.exportMarkdown')}</button>
          <button type="button" className="cv-btn cv-btn-small" data-action="export-diff-csv" onClick={() => save('csv')}>{t('cpath.exportCsv')}</button>
        </div>
      )}
      {problem && <p className="cv-problem">{problem}</p>}
      {!problem && note && <p className="cv-help" data-hint="run-timeline-exported">{note}<ShowInFolder path={written} /></p>}
      {diff.changes.length > 0 && (
        <div className="cv-table-scroll cv-diff-scroll">
        <table className="cv-table cv-diff-table" data-region="run-timeline-changes">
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
              <tr key={i} data-kind={c.kind} data-change={c.change} className={gone(c.change) ? 'is-warning' : undefined}>
                <td>{c.subject}</td>
                <td>{t(`collect.diff.${c.change}`, { kind: t(`collect.diff.kind.${c.kind}`) })}</td>
                <td className="cv-mono"><div className="cv-diff-value">{c.before || '—'}</div></td>
                <td className="cv-mono"><div className="cv-diff-value">{c.after || '—'}</div></td>
              </tr>
            ))}
          </tbody>
        </table>
        </div>
      )}
      {facts.length > 0 && (
        <div data-region="run-timeline-facts">
          <h4>{t('collect.diff.facts.heading')}</h4>
          <p className="cv-help">{t('collect.diff.facts.help')} {t('timeline.citedToCommand')}</p>
          {factDevices.map((device) => (
            <DeviceFacts key={device} device={device} facts={facts.filter((f) => f.device === device)} diff={diff} startOpen={facts.length <= OPEN_UP_TO} />
          ))}
        </div>
      )}
    </div>
  );
}
