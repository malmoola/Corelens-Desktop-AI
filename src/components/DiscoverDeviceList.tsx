/**
 * The devices of a collection run, live: one row a device, with where it is,
 * a bar of the commands it has answered against the ones planned, and why
 * it failed if it did. Devices being worked on are listed first, then the
 * ones that failed.
 *
 * A run of several hundred devices changes a few rows at a time. A row that
 * did not change is the same object as before and is not drawn again; each
 * row is laid out on its own, so one row's new text is not a new layout for
 * the others; and a row scrolled out of sight is not laid out or painted.
 * Where the list is narrow (a dock at the side) a row takes two lines.
 *
 * The heading counts the devices by state, and each count is a chip that
 * filters: pressed, only the devices in that state are listed, so the ones
 * that failed are one press away in a run of several hundred.
 */
import { memo, useEffect, useMemo, useRef, useState } from 'react';

import { t, type MessageKey } from '../i18n';
import { platformName } from '../lib/discoveryNames';
import {
  STOPPED, discoverDeviceCounts, discoverDeviceRows, discoverStateChips, rowProgress, rowsInStates, type DiscoverDeviceRow, type DiscoverDevices, type DiscoverRowState,
} from '../lib/discoverDevices';
import { reasonFor } from '../lib/discoverRun';
import { sweptLine } from '../lib/subnetScan';
import { useRovingTabindex } from './useRovingTabindex';

function stateLabel(state: DiscoverRowState): string {
  return t(`discover.list.state.${state}` as MessageKey);
}

/** What a device answered and nothing was read from, with the commands. */
export function unreadSaid(unread: readonly string[] | undefined): string {
  return unread?.length ? t('discover.list.doing.unread', { count: unread.length, commands: unread.join(', ') }) : '';
}

/** What nothing was read of, the device having refused every command for it. */
function refusedSaid(row: DiscoverDeviceRow): string {
  return row.missing?.length ? t('discover.list.doing.refused', { count: row.refused ?? row.missing.length, tables: row.missing.join(', ') }) : '';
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
      if (row.phase) return row.phase;
      if (row.cmd) return t('discover.list.doing.answered', { cmd: row.cmd });
      return row.planned === null ? t('discover.list.doing.recognised') : t('discover.list.doing.planned');
    case 'failed': {
      const reason = reasonFor(row.failure ?? '');
      return reason.charAt(0).toUpperCase() + reason.slice(1);
    }
    case 'planned':
      return t('discover.list.doing.plannedOnly');
    case 'another':
      return t('discover.list.doing.anotherOf', { device: row.anotherOf ?? '' });
    case 'skipped':
      // Stopped on: what it had answered is kept, where it had answered
      // anything. That its system is known says nothing: a device read
      // before is opened as what it was then.
      if (row.failure === STOPPED) return t(row.answered ?? Boolean(row.system) ? 'discover.list.doing.stoppedKept' : 'discover.list.doing.stoppedEarly');
      return t('discover.list.doing.unfinished');
    default:
      return [unreadSaid(row.unread), refusedSaid(row)].filter(Boolean).join('. ');
  }
}

/** Commands answered, failed and still to come, as one bar. */
function Bar({ row }: { row: DiscoverDeviceRow }) {
  // A device that was only planned was asked none of its commands: it has
  // a plan to count and no progress through it.
  if (row.state === 'planned') {
    return row.planned === null ? null : <span className="cv-crawl-bar-count" data-planned={row.planned}>{t('discover.list.plannedCount', { count: row.planned })}</span>;
  }
  const p = rowProgress(row);
  if (!p) return null;
  const said = t(p.refused > 0 ? 'discover.list.barRefused' : 'discover.list.bar', { done: p.done, refused: p.refused, failed: p.failed, remaining: p.remaining });
  const share = (n: number) => `${(n / p.total) * 100}%`;
  return (
    <>
      <span
        className="cv-crawl-bar"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={p.total}
        aria-valuenow={p.done + p.refused + p.failed}
        aria-label={said}
        title={said}
        data-done={p.done}
        data-refused={p.refused}
        data-failed={p.failed}
        data-remaining={p.remaining}
      >
        {p.done > 0 && <span className="is-done" style={{ width: share(p.done) }} />}
        {p.refused > 0 && <span className="is-refused" style={{ width: share(p.refused) }} />}
        {p.failed > 0 && <span className="is-failed" style={{ width: share(p.failed) }} />}
      </span>
      <span className="cv-crawl-bar-count">{t(p.refused > 0 ? 'discover.list.barCountRefused' : 'discover.list.barCount', { asked: p.done + p.refused + p.failed, total: p.total, refused: p.refused })}</span>
    </>
  );
}

const Row = memo(function Row({ row }: { row: DiscoverDeviceRow }) {
  const now = doing(row);
  return (
    <div className={`cv-device-row${now ? ' is-telling' : ''}`} role="row" data-state={row.state} data-address={row.address}>
      <span role="cell" data-cell="address" className="cv-mono" title={row.address}>{row.address}</span>
      <span role="cell" data-cell="name" title={row.name}>{row.name ?? ''}</span>
      <span role="cell" data-cell="system" title={platformName(row.system)}>{platformName(row.system) ?? ''}</span>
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
  // And by state: the chips of the heading, several at once.
  const [chosen, setChosen] = useState<ReadonlySet<DiscoverRowState>>(() => new Set());
  const chips = useMemo(() => discoverStateChips(counts, chosen), [counts, chosen]);
  const toggleState = (state: DiscoverRowState) =>
    setChosen((prev) => {
      const next = new Set(prev);
      if (!next.delete(state)) next.add(state);
      return next;
    });
  const rows = useMemo(() => {
    const inState = rowsInStates(all, chosen);
    return q ? inState.filter((r) => [r.address, r.name ?? '', r.system ?? '', platformName(r.system) ?? '', stateLabel(r.state), doing(r)].some((v) => v.toLowerCase().includes(q))) : inState;
  }, [all, chosen, q]);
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
        <span className="cv-state-chips" data-field="discover-device-counts">
          {chips.map((c) => {
            const state = stateLabel(c.state).toLowerCase();
            return (
              <button key={c.state} type="button" className={`cv-chip ${c.on ? 'is-on' : ''}`} data-state={c.state} aria-pressed={c.on}
                title={t(c.on ? 'discover.list.chipOff' : 'discover.list.chipOn', { state })}
                // A press on a chip is not a press on the heading: the list stays open.
                onClick={(e) => { e.preventDefault(); toggleState(c.state); }}>
                {t('discover.list.count', { count: c.count, state })}
              </button>
            );
          })}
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
      {all.length > 0 && rows.length === 0 && <p className="cv-help" data-hint="discover-devices-filtered">{t('discover.list.noneShown')}</p>}
    </details>
  );
}
