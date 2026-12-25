/**
 * What a run found: one device a row, each ticked or not for the diagram.
 *
 * A component of its own, with each row one too, so that a tick draws the
 * one row that changed. Inline in the panel, every tick drew every row of
 * the table again together with the whole form above it, which at several
 * hundred devices is felt on every click.
 *
 * The rows come in the order the run met them. A heading sorts by its
 * column, as the table of silent devices below and the inventory do; a
 * third press gives the run's order back.
 */
import { memo, useMemo, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { platformName } from '../lib/discoveryNames';
import type { Row } from '../lib/crawlRun';
import { partNotes } from '../lib/incomplete';
import { CLASS_LABEL, RESULT_COLUMNS, howLabel, howTitle, nextResultSort, sortResultRows, type ResultSort } from '../lib/resultRows';

import { ChromeIcon } from './chromeIcons';

const ResultRow = memo(function ResultRow({ row, note, onToggle }: {
  row: Row;
  /** Why it was read in part and what is its own of what was not read. */
  note: string | null;
  onToggle: (key: string) => void;
}) {
  return (
    <>
    <tr className={row.incomplete ? 'has-note' : undefined}>
      <td>
        <input type="checkbox" checked={row.picked} aria-label={t('crawl.results.include', { name: row.name })}
          onChange={() => onToggle(row.key)} />
      </td>
      <td className="cv-name-cell">{row.name}</td>
      <td className={row.refused ? 'cv-refused' : row.reached && row.via ? 'cv-reached' : 'cv-seen'} data-cell="how" title={howTitle(row)}>
        {howLabel(row)}
      </td>
      <td>{CLASS_LABEL[row.klass]}</td>
      <td className="cv-mono">{row.probeTarget || '—'}</td>
      <td>{platformName(row.platform) ?? '—'}</td>
    </tr>
    {/* Under the device, across the table: in the last column it was out of
        a narrow frame's sight and made the row as tall as it is long. */}
    {note !== null && (
      <tr className="cv-read-in-part-row" data-note-of={row.key}>
        <td colSpan={RESULT_COLUMNS.length + 1}><div className="cv-read-in-part" data-hint="read-in-part">{note}</div></td>
      </tr>
    )}
    </>
  );
});

export const CrawlResultsTable = memo(function CrawlResultsTable({ rows, onToggle }: {
  /** The rows the filter above leaves, in the order the run met them. */
  rows: readonly Row[];
  /** Ticks or unticks one row, by its key. The same function at every draw,
   *  or no row is spared. */
  onToggle: (key: string) => void;
}) {
  const [sort, setSort] = useState<ResultSort>(null);
  const shown = useMemo(() => sortResultRows(rows, sort), [rows, sort]);
  const part = useMemo(() => partNotes(rows.flatMap((r) => (r.incomplete ? [r.incomplete] : []))), [rows]);
  return (
    <>
    {part.common && <p className="cv-help" data-hint="part-common">{part.common}</p>}
    <div className="cv-table-scroll cv-results-scroll">
    <table className="cv-table cv-discover-table" data-region="discover-results">
      <thead>
        <tr>
          <th />
          {RESULT_COLUMNS.map((key) => {
            const label = t(`crawl.results.col.${key}` as MessageKey);
            const on = sort?.key === key;
            return (
              <th key={key} aria-sort={on ? (sort.dir === 1 ? 'ascending' : 'descending') : undefined}>
                <button type="button" className="cv-th-sort" data-column={key}
                  title={t('crawl.results.sortBy', { column: label })}
                  onClick={() => setSort((s) => nextResultSort(s, key))}>
                  {label}{on ? <ChromeIcon name={sort.dir === 1 ? 'chevron-up' : 'chevron-down'} size={11} /> : null}
                </button>
              </th>
            );
          })}
        </tr>
      </thead>
      <tbody>
        {shown.map((r) => <ResultRow key={r.key} row={r} note={r.incomplete ? part.of(r.incomplete) : null} onToggle={onToggle} />)}
      </tbody>
    </table>
    </div>
    </>
  );
});
