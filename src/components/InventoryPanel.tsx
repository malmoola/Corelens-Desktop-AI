/**
 * The Inventory screen: every device in the project in one table, filtered
 * with the same grammar as the register and the dock, sorted by any column,
 * the software each model runs counted above it, and the rows shown
 * exported as they are shown. The lifecycle table the screen used to be is
 * a section below it, read the same way as before.
 */
import { useEffect, useMemo, useState } from 'react';

import { baselineVerdicts, judgeBaselinesNow } from '../lib/baselines';
import { saveExport, slug } from '../lib/exports';
import { confirmInApp } from '../lib/ask';
import { ipc, isDesktop, type ReleaseChecked } from '../lib/ipc';
import { releaseAsk, releaseSaid } from '../lib/releaseCheck';
import { problemText } from '../lib/problem';
import { useKept } from '../lib/keptState';
import {
  INVENTORY_COLUMNS,
  filterInventory,
  inventoryCsv,
  inventoryRows,
  inventoryWorkbook,
  modelVersions,
  parseInventoryQuery,
  sortInventory,
  type InventoryColumn,
} from '../lib/inventoryTable';
import type { LifecycleRow, LifecycleState } from '../lib/lifecycle';
import { formatTime } from '../lib/timeFormat';
import { useStore } from '../state/store';
import { t, type MessageKey } from '../i18n';
import { ChromeIcon } from './chromeIcons';
import { ConnectedDevices } from './ConnectedDevices';
import { checkAdvisories } from './AdvisoryCheck';
import { LifecyclePanel } from './LifecyclePanel';
import { DrawnDevice } from './ShowOnDiagram';

// A stable empty list, so the selector's result compares equal render to render.
const NO_ROWS: LifecycleRow[] = [];

const XLSX = 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet';

/** The Inventory screen: the project's network devices, or what is plugged into them. */
export function InventoryPanel() {
  const projectId = useStore((s) => s.meta?.id ?? null);
  const [view, setView] = useState<'network' | 'connected'>('network');
  return (
    <>
      <div className="cv-inventory-views" role="tablist" aria-label={t('inventory.views')}>
        {(['network', 'connected'] as const).map((v) => (
          <button
            key={v}
            type="button"
            role="tab"
            aria-selected={view === v}
            className={`cv-chip${view === v ? ' is-on' : ''}`}
            data-view={v}
            onClick={() => setView(v)}
          >
            {t(v === 'network' ? 'inventory.viewNetwork' : 'inventory.viewConnected')}
          </button>
        ))}
      </div>
      {view === 'connected' && projectId ? <ConnectedDevices projectId={projectId} /> : <NetworkInventory />}
    </>
  );
}

function NetworkInventory() {
  const pages = useStore((s) => s.doc.pages);
  const lifecycle = useStore((s) => s.doc.lifecycle) ?? NO_ROWS;
  const meta = useStore((s) => s.meta);
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const [query, setQuery] = useState('');
  // One model chosen from the counts above the table, by its vendor-and-model key.
  const [picked, setPicked] = useState<string | null>(null);
  const [sort, setSort] = useState<{ key: InventoryColumn; dir: 1 | -1 }>({ key: 'label', dir: 1 });
  const [problem, setProblem] = useState<string | null>(null);
  const today = new Date().toISOString().slice(0, 10);
  // Each device against its group's golden configurations, judged as the
  // screen opens: a backup or a collection since may have changed them.
  const [verdicts] = useKept(baselineVerdicts);
  useEffect(() => {
    if (isDesktop) void judgeBaselinesNow();
  }, []);

  const rows = useMemo(() => inventoryRows({ pages }, lifecycle, today, verdicts ?? []), [pages, lifecycle, today, verdicts]);
  const models = useMemo(() => modelVersions(rows), [rows]);
  const terms = useMemo(() => parseInventoryQuery(query), [query]);
  // A chosen model that is no longer on the project chooses nothing.
  const model = picked !== null && models.some((m) => m.key === picked) ? picked : null;
  const shown = useMemo(
    () => sortInventory(filterInventory(rows, terms, model), sort.key, sort.dir),
    [rows, terms, model, sort],
  );

  const projectId = meta?.id ?? null;
  const [releases, setReleases] = useState<ReleaseChecked[]>([]);
  const [asking, setAsking] = useState(false);
  const [notAsked, setNotAsked] = useState<{ target: string; why: string }[]>([]);
  useEffect(() => {
    let live = true;
    void ipc.releaseChecks().then((r) => { if (live) setReleases(r ?? []); }).catch(() => { if (live) setReleases([]); });
    return () => { live = false; };
  }, [projectId]);
  const asks = useMemo(() => shown.map(releaseAsk).filter((a) => a !== null), [shown]);
  const askReleases = async () => {
    if (!(await confirmInApp(t('releaseCheck.ask', { count: asks.length }), { yes: t('releaseCheck.askYes'), no: t('ask.cancel') }))) return;
    setAsking(true);
    setProblem(null);
    setNotAsked([]);
    try {
      setNotAsked(await ipc.releaseCheck(asks));
    } catch (e) {
      setProblem(problemText(e));
    } finally {
      setReleases(await ipc.releaseChecks().catch(() => []));
      setAsking(false);
    }
  };
  const newest = (address: string) => {
    const c = address ? releases.find((r) => r.address === address) : undefined;
    return c ? releaseSaid(c, formatTime(c.checkedMs, timeFormat, false)) : null;
  };

  const save = (name: string, content: string | Uint8Array, mime: string) => {
    setProblem(null);
    void saveExport(name, content, mime, exportFolder)
      .then((path) => { if (path) useStore.getState().setStatusMessage(t('inventory.exported', { path }), path); })
      .catch((e: unknown) => setProblem(e instanceof Error ? e.message : String(e)));
  };
  const base = `${slug(meta?.name ?? 'project')}-inventory`;

  const heading = (key: InventoryColumn) => {
    const label = t(`inventory.col.${key}` as MessageKey);
    const on = sort.key === key;
    return (
      <th key={key} aria-sort={on ? (sort.dir === 1 ? 'ascending' : 'descending') : undefined}>
        <button
          type="button"
          className="cv-th-sort"
          data-column={key}
          title={t('inventory.sortBy', { column: label })}
          onClick={() => setSort((s) => ({ key, dir: s.key === key ? (s.dir === 1 ? -1 : 1) : 1 }))}
        >
          {label}{on ? <ChromeIcon name={sort.dir === 1 ? 'chevron-up' : 'chevron-down'} size={11} /> : null}
        </button>
      </th>
    );
  };

  return (
    <div className="cv-compare cv-inventory" data-region="inventory">
      <p className="cv-help">{t('inventory.help')}</p>
      {rows.length === 0 ? (
        <p className="cv-help" data-region="inventory-empty">{t('inventory.none')}</p>
      ) : (
        <>
          {models.length > 0 && (
            <section className="cv-inventory-models" aria-label={t('inventory.models')} data-region="inventory-models">
              <h3 className="cv-inventory-head">{t('inventory.models')}</h3>
              <ul>
                {models.map((m) => {
                  // The devices whose release is known and is not the usual one.
                  const differ = m.usual ? m.versions.filter((v) => v.release && v.release !== m.usual).reduce((n, v) => n + v.count, 0) : 0;
                  return (
                    <li key={m.key} data-model={m.model}>
                      <button
                        type="button"
                        className={`cv-chip${model === m.key ? ' is-on' : ''}`}
                        aria-pressed={model === m.key}
                        title={t(model === m.key ? 'inventory.modelAll' : 'inventory.modelFilter', { model: m.model })}
                        onClick={() => setPicked(model === m.key ? null : m.key)}
                      >
                        {[m.vendor, m.model].filter(Boolean).join(' ')} <b>{m.devices}</b>
                      </button>
                      <span className="cv-inventory-releases">
                        {m.versions
                          .map((v) => (v.release ? t('inventory.release', { release: v.release, count: v.count }) : t('inventory.noVersion', { count: v.count })))
                          .join(', ')}
                      </span>
                      {differ > 0 && m.usual && (
                        <span className="cv-inventory-drift">{t('inventory.differ', { count: differ, usual: m.usual })}</span>
                      )}
                    </li>
                  );
                })}
              </ul>
            </section>
          )}
          <div className="cv-discover-actions cv-inventory-bar">
            <input
              className="cv-input cv-inventory-filter"
              type="search"
              value={query}
              autoComplete="off"
              spellCheck={false}
              aria-label={t('inventory.filter')}
              placeholder={t('inventory.filter')}
              onChange={(e) => setQuery(e.target.value)}
            />
            {(query || model) && (
              <button type="button" className="cv-btn cv-btn-small" onClick={() => { setQuery(''); setPicked(null); }}>{t('inventory.clearFilter')}</button>
            )}
            <span className="cv-help" data-region="inventory-count">{t('inventory.shown', { shown: shown.length, count: rows.length })}</span>
            <button type="button" className="cv-btn cv-btn-small" title={t('inventory.exportTitle')} disabled={shown.length === 0}
              onClick={() => save(`${base}.csv`, inventoryCsv(shown), 'text/csv')}>{t('inventory.exportCsv')}</button>
            <button type="button" className="cv-btn cv-btn-small" title={t('inventory.exportTitle')} disabled={shown.length === 0}
              onClick={() => save(`${base}.xlsx`, inventoryWorkbook(shown), XLSX)}>{t('inventory.exportXlsx')}</button>
            {isDesktop && (
              <button type="button" className="cv-btn cv-btn-small" data-action="advisories-all" title={t('advisories.checkAllHint')} disabled={shown.length === 0}
                onClick={() => checkAdvisories(shown.map((r) => ({ key: r.nodeId, label: r.label, vendor: r.vendor, model: r.model, software: r.software })))}>
                {t('advisories.checkAll')}
              </button>
            )}
            {isDesktop && (
              <button type="button" className="cv-btn cv-btn-small" data-action="release-check" title={t('releaseCheck.checkHint')} disabled={asking || asks.length === 0}
                onClick={() => void askReleases()}>
                {asking ? t('releaseCheck.asking') : t('releaseCheck.check')}
              </button>
            )}
          </div>
          <p className="cv-help">{t('inventory.filterHint')}</p>
          {problem && <p className="cv-discover-problem">{problem}</p>}
          {notAsked.map((n) => <p key={n.target} className="cv-discover-problem" data-hint="release-not-asked">{t('releaseCheck.failed', n)}</p>)}
          {shown.length === 0 ? (
            <p className="cv-help" data-region="inventory-nomatch">{t('inventory.noMatch')}</p>
          ) : (
            <div className="cv-table-scroll">
              <table className="cv-table cv-compare-table cv-inventory-table">
                <thead><tr>{INVENTORY_COLUMNS.map(heading)}{releases.length > 0 && <th>{t('releaseCheck.column')}</th>}</tr></thead>
                <tbody>
                  {shown.map((r) => {
                    const said = newest(r.address);
                    return (
                    <tr key={r.nodeId} data-node={r.nodeId} data-drift={r.drift ? 'yes' : undefined} data-state={r.lifecycle}>
                      <td><DrawnDevice nodeId={r.nodeId} name={r.label} /></td>
                      <td className="cv-mono">{r.address}</td>
                      <td>{r.vendor}</td>
                      <td className="cv-mono cv-wrap-cell">{r.model}</td>
                      <td className="cv-mono">{r.serial}</td>
                      <td className="cv-mono" title={r.software || undefined}>
                        {r.release}
                        {r.drift && r.usual && (
                          <span className="cv-inventory-drift" title={t('inventory.driftTitle', { usual: r.usual })}>{t('inventory.drift')}</span>
                        )}
                      </td>
                      <td>{r.site}</td>
                      <td className="cv-mono">{r.rack}</td>
                      <td className="cv-mono">{r.lastRead ? formatTime(r.lastRead, timeFormat, false) : <span className="cv-help">{t('inventory.notRead')}</span>}</td>
                      <td>{t(`lifecycle.state.${r.lifecycle}` as `lifecycle.state.${LifecycleState}`)}</td>
                      <td data-baseline={r.baselineDiffers === null ? undefined : r.baselineDiffers ? 'differs' : 'matches'}>{r.baseline}</td>
                      {releases.length > 0 && <td data-release={said ? (said.behind ? 'behind' : 'other') : undefined} title={said?.title}>{said?.text}</td>}
                    </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </>
      )}
      <section className="cv-inventory-lifecycle" aria-label={t('inventory.lifecycle')} data-region="inventory-lifecycle">
        <h3 className="cv-inventory-head">{t('inventory.lifecycle')}</h3>
        <LifecyclePanel />
      </section>
    </div>
  );
}
