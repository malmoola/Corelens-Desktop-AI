/**
 * The devices of a collection run, live: one row a device, with where it is,
 * a bar of the commands it has answered against the ones planned, and why
 * it failed if it did. Devices being worked on are listed first.
 *
 * A run of several hundred devices changes a few rows at a time. A row that
 * did not change is the same object as before and is not drawn again; each
 * row is laid out on its own, so one row's new text is not a new layout for
 * the others; and a row scrolled out of sight is not laid out or painted.
 * Where the list is narrow (a dock at the side) a row takes two lines.
 */
import { memo, useEffect, useMemo, useRef, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import type { CrawlRowState } from '../lib/crawlTable';
import {
  discoverDeviceCounts, discoverDeviceRows, rowProgress, type DiscoverDeviceRow, type DiscoverDevices,
} from '../lib/discoverDevices';
import { reasonFor } from '../lib/discoverRun';
import { sweptLine } from '../lib/subnetScan';
import { useRovingTabindex } from './useRovingTabindex';

/** The states a collection run puts a device in, in the order they are counted. */
const STATES: CrawlRowState[] = ['dialling', 'authenticating', 'retrying', 'collecting', 'collected', 'failed', 'skipped'];

function stateLabel(state: CrawlRowState): string {
  return t(`discover.list.state.${state}` as MessageKey);
}

/** What the device is doing now, or how it ended. */
function doing(row: DiscoverDeviceRow): string {
  switch (row.state) {
    case 'dialling':
      return t('discover.list.doing.dialling');
    case 'retrying':
      return t('discover.list.doing.retrying');
    case 'authenticating':
      return row.phase === 'second login' ? t('discover.list.doing.secondLogin') : t('discover.list.doing.anotherLogin');
    case 'collecting':
      if (row.phase) return row.phase === 'comparing session engines' ? t('discover.list.doing.comparing') : row.phase;
      if (row.cmd) return t('discover.list.doing.answered', { cmd: row.cmd });
      return row.planned === null ? t('discover.list.doing.recognised') : t('discover.list.doing.planned');
    case 'failed': {
      const reason = reasonFor(row.failure ?? '');
      return reason.charAt(0).toUpperCase() + reason.slice(1);
    }
    case 'skipped':
      return t('discover.list.doing.unfinished');
    default:
      return '';
  }
}

/** Commands answered, failed and still to come, as one bar. */
function Bar({ row }: { row: DiscoverDeviceRow }) {
  const p = rowProgress(row);
  if (!p) return null;
  const share = (n: number) => `${(n / p.total) * 100}%`;
  return (
    <>
      <span
        className="cv-crawl-bar"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={p.total}
        aria-valuenow={p.done + p.failed}
        aria-label={t('discover.list.bar', { done: p.done, failed: p.failed, remaining: p.remaining })}
        title={t('discover.list.bar', { done: p.done, failed: p.failed, remaining: p.remaining })}
        data-done={p.done}
        data-failed={p.failed}
        data-remaining={p.remaining}
      >
        {p.done > 0 && <span className="is-done" style={{ width: share(p.done) }} />}
        {p.failed > 0 && <span className="is-failed" style={{ width: share(p.failed) }} />}
      </span>
      <span className="cv-crawl-bar-count">{t('discover.list.barCount', { asked: p.done + p.failed, total: p.total })}</span>
    </>
  );
}

const Row = memo(function Row({ row }: { row: DiscoverDeviceRow }) {
  const now = doing(row);
  return (
    <div className="cv-device-row" role="row" data-state={row.state} data-address={row.address}>
      <span role="cell" data-cell="address" className="cv-mono" title={row.address}>{row.address}</span>
      <span role="cell" data-cell="name" title={row.name}>{row.name ?? ''}</span>
      <span role="cell" data-cell="system" title={row.system}>{row.system ?? ''}</span>
      <span role="cell" data-cell="state"><span className={`cv-crawl-state is-${row.state}`}>{stateLabel(row.state)}</span></span>
      <span role="cell" data-cell="bar"><Bar row={row} /></span>
      <span role="cell" data-cell="doing" className="cv-crawl-detail" title={now}>{now}</span>
    </div>
  );
});

/** `reveal`: the run was started from this form, so its list is brought
 *  into sight when it begins; a long form would leave it below the fold. */
export function DiscoverDeviceList({ list, reveal = false }: { list: DiscoverDevices; reveal?: boolean }) {
  const all = useMemo(() => discoverDeviceRows(list), [list]);
  const counts = useMemo(() => discoverDeviceCounts(list), [list]);
  // Filter as you type, literally, over what the row shows.
  const [filter, setFilter] = useState('');
  const q = filter.trim().toLowerCase();
  const rows = useMemo(
    () => (q ? all.filter((r) => [r.address, r.name ?? '', r.system ?? '', stateLabel(r.state), doing(r)].some((v) => v.toLowerCase().includes(q))) : all),
    [all, q],
  );
  // One tab stop, arrows between rows.
  const tableRef = useRef<HTMLDivElement>(null);
  useRovingTabindex(tableRef, [rows.length]);
  const listRef = useRef<HTMLDetailsElement>(null);
  const live = reveal && !list.ended;
  useEffect(() => {
    if (live) listRef.current?.scrollIntoView({ block: 'nearest' });
  }, [live, list.runId]);
  return (
    <details ref={listRef} className="cv-crawl-table cv-device-list" open data-region="discover-devices" data-run={list.runId} data-ended={list.ended ? 'true' : undefined}>
      <summary>
        {t('discover.list.title')}{' '}
        <span className="cv-palette-count" data-field="discover-device-counts">
          {STATES.filter((s) => counts[s]).map((s) => t('discover.list.count', { count: counts[s] ?? 0, state: stateLabel(s).toLowerCase() })).join(' · ')}
        </span>
      </summary>
      {list.sweeps.map((s, i) => (
        <p key={`${i}-${s.subnet}`} className="cv-help" data-field="discover-swept">{sweptLine(s)}</p>
      ))}
      {all.length > 8 && (
        <input className="cv-input cv-list-filter" value={filter} aria-label={t('filter.rows')} placeholder={t('filter.rows')}
          onChange={(e) => setFilter(e.target.value)} />
      )}
      {all.length === 0 ? (
        <p className="cv-help" data-hint="discover-devices-none">{t(list.ended ? 'discover.list.noneEnded' : 'discover.list.none')}</p>
      ) : (
        <div className="cv-device-rows" role="table" aria-label={t('discover.list.title')} ref={tableRef}>
          <div className="cv-device-row is-head" role="row">
            <span role="columnheader" data-cell="address">{t('discover.list.address')}</span>
            <span role="columnheader" data-cell="name">{t('discover.list.name')}</span>
            <span role="columnheader" data-cell="system">{t('discover.list.system')}</span>
            <span role="columnheader" data-cell="state">{t('discover.list.status')}</span>
            <span role="columnheader" data-cell="bar">{t('discover.list.commands')}</span>
            <span role="columnheader" data-cell="doing">{t('discover.list.now')}</span>
          </div>
          {rows.map((r) => <Row key={r.id} row={r} />)}
        </div>
      )}
    </details>
  );
}
