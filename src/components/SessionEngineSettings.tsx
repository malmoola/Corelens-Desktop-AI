/**
 * Settings → Session engines, always shown: the switch that lets the Rust
 * session engine be used (off by default; a person's click turns it on,
 * or the start-up variable), which engine carries each OS's sessions
 * (the Python sidecar unless chosen otherwise), whether the Rust engine's
 * session for that OS has met a real device, and the compare period — the
 * runs that compared the two engines, per OS — with its export and Clear.
 * Several OSes, ticked or all of them, can be moved to the Rust engine or
 * back to each catalog's own in one change. Nothing here contacts a device.
 */
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';

import { t } from '../i18n';
import { ipc, type OsEngine, type SessionEngineSwitch, type ShadowPeriodLine } from '../lib/ipc';
import { publishSessionEngineSwitch, useSessionEngineSwitchState } from '../lib/sessionEngineSwitch';
import { saveExport } from '../lib/exports';
import { useStore } from '../state/store';
import { useSettingsSection } from './settingsSection';

const when = (ms: number) => (ms > 0 ? new Date(ms).toLocaleDateString() : '');

/** An engine's name in an OS's list, marked as the default where the OS's catalog names it. */
const engineLabel = (engine: 'sidecar' | 'rust', catalog: 'sidecar' | 'rust') => {
  const name = t(engine === 'rust' ? 'settings.engineRust' : 'settings.engineSidecar');
  return engine === catalog ? t('settings.engineDefault', { engine: name }) : name;
};

/**
 * A read that may be started again before its last answer is in: only the
 * answer of the latest start is applied, so an earlier read served after it
 * cannot put back what the backend held before.
 */
export function latestRead<T>(read: () => Promise<T>, apply: (v: T) => void, failed: (e: unknown) => void): () => void {
  let latest = 0;
  return () => {
    const mine = ++latest;
    read().then((v) => { if (mine === latest) apply(v); }, (e: unknown) => { if (mine === latest) failed(e); });
  };
}

export type EngineSwitchIo = {
  publish: (s: SessionEngineSwitch) => void;
  set: (on: boolean) => Promise<SessionEngineSwitch>;
  read: () => Promise<SessionEngineSwitch>;
  reloadEngines: () => void;
  fail: (e: unknown) => void;
};

/**
 * Turn the switch: shown at once as clicked, then the backend's answer
 * stands (on a refusal, what the backend holds is asked again), and the
 * engine list is asked again only once the write is answered, since a list
 * read started earlier may have been served before the write.
 */
export function changeEngineSwitch(sw: SessionEngineSwitch, on: boolean, io: EngineSwitchIo): Promise<void> {
  io.publish({ ...sw, on, setting: on });
  return io.set(on)
    .then(io.publish, (e: unknown) => { io.fail(e); return io.read().then(io.publish, () => {}); })
    .finally(io.reloadEngines);
}

/** A change to several OSes at once: to the Rust engine, or back to each
 *  catalog's own. */
export type BulkTarget = 'rust' | 'default';

/**
 * The OSes a change to several at once would move, in the list's order:
 * those in `scope` (every OS when null) whose kept choice is not what the
 * change would keep. A choice equal to the catalog's own is never kept,
 * the same rule a single choice and the backend follow.
 */
export function bulkChanges(rows: OsEngine[], scope: ReadonlySet<string> | null, target: BulkTarget): string[] {
  return rows
    .filter((r) => scope === null || scope.has(r.os))
    .filter((r) => {
      const want = target === 'default' || r.catalog === 'rust' ? null : 'rust';
      return (r.chosen ?? null) !== want;
    })
    .map((r) => r.os);
}

export type BulkIo = {
  setMany: (oses: string[], engine: 'rust' | null) => Promise<OsEngine[]>;
  reload: () => void;
  fail: (e: unknown) => void;
};

/**
 * Send a change to several OSes as one, which the backend takes whole or
 * refuses whole; whatever the answer, the list is read again once it is
 * in, since a list read started earlier may have been served before it.
 * True when the change was taken.
 */
export function applyBulk(oses: string[], engine: 'rust' | null, io: BulkIo): Promise<boolean> {
  return io.setMany(oses, engine)
    .then(() => true, (e: unknown) => { io.fail(e); return false; })
    .finally(io.reload);
}

/** A change to the Rust engine waiting for its confirmation. */
export type BulkAsk = { oses: string[]; unverified: number };

/** What the section shows; the state and the backend calls are the caller's. */
export type SessionEnginesViewProps = {
  sw: SessionEngineSwitch;
  rows: OsEngine[] | null;
  period: ShadowPeriodLine[];
  problem: string | null;
  note: string | null;
  confirming: boolean;
  /** Whether a change of the switch is on its way to the backend. */
  switching?: boolean;
  onSwitch: (on: boolean) => void;
  onChoose: (row: OsEngine, engine: 'sidecar' | 'rust') => void;
  onExport: () => void;
  onClearAsk: () => void;
  onClearYes: () => void;
  onClearNo: () => void;
  /** The OSes ticked for a change to several at once. */
  ticked: ReadonlySet<string>;
  bulkAsk: BulkAsk | null;
  bulkNote: string | null;
  /** Whether a change to several OSes is on its way to the backend. */
  bulking?: boolean;
  onTick: (os: string, on: boolean) => void;
  onTickAll: (on: boolean) => void;
  onBulk: (target: BulkTarget) => void;
  onBulkYes: () => void;
  onBulkNo: () => void;
};

export function SessionEnginesView(p: SessionEnginesViewProps) {
  const section = useSettingsSection();
  const { sw, rows, period } = p;
  const environment = rows?.some((r) => r.environment) ?? false;
  // Nothing is chosen while the switch is off, while the start-up variable
  // puts every OS on the Rust engine, or while a change is on its way.
  const locked = !sw.on || environment || p.switching === true || p.bulking === true;
  // While the Rust question is open the ticks are held, so what it names
  // is what its answer sends.
  const tickLocked = locked || p.bulkAsk !== null;
  const list = rows ?? [];
  const tickedCount = list.filter((r) => p.ticked.has(r.os)).length;
  const allTicked = list.length > 0 && tickedCount === list.length;
  // Several OSes on an unverified Rust session: said once, above the list.
  const unverifiedRust = list.filter((r) => r.engine === 'rust' && r.rustSession !== 'lab').length;
  const unverifiedOnce = unverifiedRust > 1;
  let bulkControls: ReactNode;
  if (p.bulkAsk) {
    bulkControls = (
      <span data-region="engine-bulk-confirm">
        {t('settings.engineBulkConfirmRust', { count: p.bulkAsk.oses.length, unverified: p.bulkAsk.unverified })}{' '}
        <button type="button" className="cv-btn is-danger" data-action="engine-bulk-yes" disabled={locked} onClick={p.onBulkYes}>{t('settings.engineBulkConfirmYes')}</button>
        <button type="button" className="cv-btn" onClick={p.onBulkNo}>{t('settings.engineBulkConfirmNo')}</button>
      </span>
    );
  } else {
    bulkControls = (
      <>
        <button type="button" className="cv-btn" data-action="engine-bulk-rust" disabled={locked} onClick={() => p.onBulk('rust')}>{t('settings.engineBulkRust')}</button>
        <button type="button" className="cv-btn" data-action="engine-bulk-default" disabled={locked} onClick={() => p.onBulk('default')}>{t('settings.engineBulkDefault')}</button>
      </>
    );
  }
  return (
    <section {...section('engines')} className="cv-settings-block" data-region="session-engines" data-switch={sw.on ? 'on' : 'off'}>
      <h2>{t('settings.engines')}</h2>
      {/* The switch first: off, the default, nothing below changes how a
          collection runs. Set by the start-up variable, it is shown on and
          cannot be turned off here. */}
      <label className="cv-check">
        <input type="checkbox" data-field="session-engine-switch" checked={sw.on} disabled={sw.variable !== null || p.switching === true}
          onChange={(e) => p.onSwitch(e.target.checked)} />{' '}
        {t('settings.engineSwitch')}
      </label>
      {sw.variable !== null && <p className="cv-help" data-hint="engine-switch-variable">{t('settings.engineSwitchVariable', { value: sw.variable })}</p>}
      <p className="cv-help">{t('settings.enginesHint')}</p>
      {!sw.on && <p className="cv-help" data-hint="engines-off">{t('settings.engineSwitchOff')}</p>}
      {environment && <p className="cv-help" data-hint="engines-environment">{t('settings.enginesEnvironment')}</p>}
      {rows && rows.length > 0 && (
        <div className="cv-row cv-engine-bulk" data-region="session-engine-bulk">
          <span>{tickedCount > 0 ? t('settings.engineBulkScopeTicked', { count: tickedCount }) : t('settings.engineBulkScopeAll')}</span>
          {bulkControls}
          {p.bulkNote && <span className="cv-help" data-hint="engine-bulk-note">{p.bulkNote}</span>}
        </div>
      )}
      {unverifiedOnce && <p className="cv-help" data-hint="engines-unverified-many">{t('settings.engineUnverifiedMany', { count: unverifiedRust })}</p>}
      {rows && rows.length > 0 && (
        <table className="cv-tr-table" data-region="session-engine-list">
          <thead>
            <tr>
              <th className="cv-engine-tick">
                {/* Some ticked, not all: the box shows it as neither. */}
                <input type="checkbox" data-field="session-engine-tick-all" aria-label={t('settings.engineBulkTickAll')} checked={allTicked} disabled={tickLocked}
                  ref={(el) => { if (el) el.indeterminate = tickedCount > 0 && !allTicked; }}
                  onChange={(e) => p.onTickAll(e.target.checked)} />
              </th>
              <th>{t('settings.engineOs')}</th><th>{t('settings.engineChoice')}</th><th>{t('settings.engineRustSession')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.os} data-os={r.os} data-engine={r.engine}>
                <td className="cv-engine-tick">
                  <input type="checkbox" data-field="session-engine-tick" aria-label={t('settings.engineBulkTick', { name: `${r.vendor} ${r.name}` })} checked={p.ticked.has(r.os)} disabled={tickLocked}
                    onChange={(e) => p.onTick(r.os, e.target.checked)} />
                </td>
                <td>{r.vendor} {r.name}</td>
                <td>
                  <select className="cv-input" data-field="session-engine" aria-label={`${t('settings.engineChoice')}: ${r.vendor} ${r.name}`} value={r.engine} disabled={!sw.on || r.environment || p.bulking === true}
                    onChange={(e) => p.onChoose(r, e.target.value === 'rust' ? 'rust' : 'sidecar')}>
                    <option value="sidecar">{engineLabel('sidecar', r.catalog)}</option>
                    <option value="rust">{engineLabel('rust', r.catalog)}</option>
                  </select>
                  {!unverifiedOnce && r.engine === 'rust' && r.rustSession !== 'lab' && (
                    <p className="cv-field-hint" data-hint="engine-unverified">{t('settings.engineUnverifiedChosen', { name: `${r.vendor} ${r.name}` })}</p>
                  )}
                </td>
                <td data-verification={r.rustSession}>{r.rustSession === 'lab' ? t('settings.rustSessionLab') : t('settings.rustSessionUnverified')}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {/* The runs already compared stay readable, exportable and clearable
          whatever the switch says. */}
      <h3>{t('settings.comparePeriod')}</h3>
      <p className="cv-help">{t('settings.comparePeriodHint')}</p>
      {period.length === 0 ? <p className="cv-help" data-hint="period-none">{t('settings.comparePeriodNone')}</p> : (
        <table className="cv-tr-table" data-region="compare-period">
          <thead>
            <tr>
              <th>{t('settings.engineOs')}</th><th>{t('settings.periodRuns')}</th><th>{t('settings.periodClean')}</th><th>{t('settings.periodMismatched')}</th>
              <th>{t('settings.periodFailed')}</th><th>{t('settings.periodDevices')}</th><th>{t('settings.periodCommands')}</th><th>{t('settings.periodSpan')}</th>
            </tr>
          </thead>
          <tbody>
            {period.map((l) => (
              <tr key={l.os} data-os={l.os} className={l.mismatchedRuns > 0 ? 'is-warning' : ''}>
                <td>{l.os}</td><td>{l.runs}</td><td>{l.cleanRuns}</td><td>{l.mismatchedRuns}</td><td>{l.failedRuns}</td><td>{l.devices}</td><td>{l.commands}</td>
                <td>{when(l.firstMs)} – {when(l.lastMs)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <div className="cv-row">
        <button type="button" className="cv-btn" data-action="session-shadow-export" disabled={period.length === 0} onClick={p.onExport}>{t('settings.periodExport')}</button>
        {!p.confirming ? (
          <button type="button" className="cv-btn is-danger" data-action="session-shadow-clear" disabled={period.length === 0} onClick={p.onClearAsk}>{t('settings.periodClear')}</button>
        ) : (
          <span data-region="session-shadow-clear-confirm">
            {t('settings.periodClearConfirm')}{' '}
            <button type="button" className="cv-btn is-danger" data-action="session-shadow-clear-yes" onClick={p.onClearYes}>{t('settings.periodClearYes')}</button>
            <button type="button" className="cv-btn" onClick={p.onClearNo}>{t('settings.periodClearNo')}</button>
          </span>
        )}
      </div>
      {p.note && <p className="cv-help" data-hint="session-shadow-note">{p.note}</p>}
      {p.problem && <p className="cv-problem">{p.problem}</p>}
    </section>
  );
}

export function SessionEngineSettings() {
  const sw = useSessionEngineSwitchState();
  const [rows, setRows] = useState<OsEngine[] | null>(null);
  const [period, setPeriod] = useState<ShadowPeriodLine[]>([]);
  const [problem, setProblem] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [switching, setSwitching] = useState(false);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [bulkAsk, setBulkAsk] = useState<BulkAsk | null>(null);
  const [bulkNote, setBulkNote] = useState<string | null>(null);
  const [bulking, setBulking] = useState(false);
  const fail = (e: unknown) => setProblem(e instanceof Error ? e.message : String(e));

  const loadEngines = useMemo(() => latestRead(() => ipc.sessionEngines(), setRows, (e: unknown) => { setRows([]); fail(e); }), []);
  const load = useCallback(() => {
    loadEngines();
    void ipc.sessionShadowReport().then(setPeriod).catch(() => setPeriod([]));
  }, [loadEngines]);
  useEffect(load, [load]);
  // Each OS's engine follows the switch, so the list is asked again when it changes.
  useEffect(loadEngines, [loadEngines, sw.on]);

  const setSwitch = (on: boolean) => {
    setProblem(null);
    setSwitching(true);
    void changeEngineSwitch(sw, on, {
      publish: publishSessionEngineSwitch,
      set: (v) => ipc.sessionEngineSwitchSet(v),
      read: () => ipc.sessionEngineSwitch(),
      reloadEngines: loadEngines,
      fail,
    }).finally(() => setSwitching(false));
  };

  const choose = (row: OsEngine, engine: 'sidecar' | 'rust') => {
    setProblem(null);
    // The catalog's own engine is no choice to keep.
    void ipc.sessionEngineSet(row.os, engine === row.catalog ? null : engine).then(setRows).catch(fail);
  };

  const tick = (os: string, on: boolean) => {
    setBulkNote(null);
    setTicked((was) => {
      const next = new Set(was);
      if (on) next.add(os); else next.delete(os);
      return next;
    });
  };
  const tickAll = (on: boolean) => {
    setBulkNote(null);
    setTicked(on ? new Set((rows ?? []).map((r) => r.os)) : new Set());
  };

  const sendBulk = (oses: string[], engine: 'rust' | null) => {
    setProblem(null);
    setBulkAsk(null);
    setBulking(true);
    void applyBulk(oses, engine, {
      setMany: (o, e) => ipc.sessionEngineSetMany(o, e),
      reload: loadEngines,
      fail,
    }).then((ok) => {
      if (!ok) return;
      setBulkNote(t('settings.engineBulkDone', { count: oses.length }));
      setTicked(new Set());
    }).finally(() => setBulking(false));
  };

  // Every OS when none is ticked; the Rust engine only after a question
  // where any of them has a Rust session that has not met a device.
  const bulk = (target: BulkTarget) => {
    setProblem(null);
    const list = rows ?? [];
    const oses = bulkChanges(list, ticked.size > 0 ? ticked : null, target);
    if (oses.length === 0) { setBulkNote(t('settings.engineBulkNothing')); return; }
    setBulkNote(null);
    if (target === 'rust') {
      const unverified = list.filter((r) => oses.includes(r.os) && r.rustSession !== 'lab').length;
      if (unverified > 0) { setBulkAsk({ oses, unverified }); return; }
    }
    sendBulk(oses, target === 'rust' ? 'rust' : null);
  };

  const exportAll = () => {
    setProblem(null);
    void ipc.sessionShadowExport()
      .then((text) => saveExport(`session-comparisons-${new Date().toISOString().slice(0, 10)}.json`, text, 'application/json', useStore.getState().settings.exportFolder))
      .catch(fail);
  };

  const clearAll = () => {
    setProblem(null);
    setConfirming(false);
    void ipc.sessionShadowClear().then((n) => { setNote(t('settings.periodCleared', { count: n })); load(); }).catch(fail);
  };

  return (
    <SessionEnginesView sw={sw} rows={rows} period={period} problem={problem} note={note} confirming={confirming} switching={switching}
      onSwitch={setSwitch} onChoose={choose} onExport={exportAll}
      onClearAsk={() => { setNote(null); setConfirming(true); }} onClearYes={clearAll} onClearNo={() => setConfirming(false)}
      ticked={ticked} bulkAsk={bulkAsk} bulkNote={bulkNote} bulking={bulking}
      onTick={tick} onTickAll={tickAll} onBulk={bulk}
      onBulkYes={() => { if (bulkAsk) sendBulk(bulkAsk.oses, 'rust'); }} onBulkNo={() => setBulkAsk(null)} />
  );
}
