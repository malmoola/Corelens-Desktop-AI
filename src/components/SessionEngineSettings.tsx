/**
 * Settings → Session engines, always shown: the switch that lets the Rust
 * session engine be used (off by default; a person's click turns it on,
 * or the start-up variable), which engine carries each OS's sessions
 * (the Python sidecar unless chosen otherwise), whether the Rust engine's
 * session for that OS has met a real device, and the compare period — the
 * runs that compared the two engines, per OS — with its export and Clear.
 * Nothing here contacts a device.
 */
import { useCallback, useEffect, useState } from 'react';

import { t } from '../i18n';
import { ipc, type OsEngine, type SessionEngineSwitch, type ShadowPeriodLine } from '../lib/ipc';
import { publishSessionEngineSwitch, useSessionEngineSwitchState } from '../lib/sessionEngineSwitch';
import { saveExport } from '../lib/exports';
import { useStore } from '../state/store';

const when = (ms: number) => (ms > 0 ? new Date(ms).toLocaleDateString() : '');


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
};

export function SessionEnginesView(p: SessionEnginesViewProps) {
  const { sw, rows, period } = p;
  const environment = rows?.some((r) => r.environment) ?? false;
  return (
    <section id="settings-engines" data-settings-section="engines" className="cv-settings-block" data-region="session-engines" data-switch={sw.on ? 'on' : 'off'}>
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
        <table className="cv-tr-table" data-region="session-engine-list">
          <thead><tr><th>{t('settings.engineOs')}</th><th>{t('settings.engineChoice')}</th><th>{t('settings.engineRustSession')}</th></tr></thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.os} data-os={r.os} data-engine={r.engine}>
                <td>{r.vendor} {r.name}</td>
                <td>
                  <select className="cv-input" data-field="session-engine" aria-label={`${t('settings.engineChoice')}: ${r.vendor} ${r.name}`} value={r.engine} disabled={!sw.on || r.environment}
                    onChange={(e) => p.onChoose(r, e.target.value === 'rust' ? 'rust' : 'sidecar')}>
                    <option value="sidecar">{t('settings.engineSidecar')}</option>
                    <option value="rust">{t('settings.engineRust')}</option>
                  </select>
                  {r.engine === 'rust' && r.rustSession !== 'lab' && (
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
  const fail = (e: unknown) => setProblem(e instanceof Error ? e.message : String(e));

  const loadEngines = useCallback(() => {
    void ipc.sessionEngines().then(setRows).catch((e: unknown) => { setRows([]); fail(e); });
  }, []);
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
    // Shown at once as clicked; the backend's answer then stands, and on a
    // refusal what the backend holds is asked again.
    publishSessionEngineSwitch({ ...sw, on, setting: on });
    void ipc.sessionEngineSwitchSet(on).then(publishSessionEngineSwitch)
      .catch((e: unknown) => { fail(e); void ipc.sessionEngineSwitch().then(publishSessionEngineSwitch).catch(() => {}); })
      .finally(() => setSwitching(false));
  };

  const choose = (row: OsEngine, engine: 'sidecar' | 'rust') => {
    setProblem(null);
    // The catalog's own engine is no choice to keep.
    void ipc.sessionEngineSet(row.os, engine === row.catalog ? null : engine).then(setRows).catch(fail);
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
      onClearAsk={() => { setNote(null); setConfirming(true); }} onClearYes={clearAll} onClearNo={() => setConfirming(false)} />
  );
}
