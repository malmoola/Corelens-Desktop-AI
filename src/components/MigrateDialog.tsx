/**
 * The migration assistant: a firewall's policy from a collection run,
 * translated for another vendor for the engineer to review.
 *
 * The source firewall is picked from a run, the target vendor (Cisco ASA,
 * FortiOS, PAN-OS or Juniper SRX) and the map of its zones to the target's
 * interfaces, or to its zones for PAN-OS and SRX, given, and Corelens writes the
 * text in Rust from what the run collected. Three tabs: the text, what did
 * not map (each with why and the rows it rests on), and where the text and
 * its source decide differently in Corelens's model.
 *
 * The text is copied or exported, never sent: there is no button that
 * proposes it to a device, and every place it is shown says it is untested
 * on a device. The report exports as Markdown with its citations.
 */
import { useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { handleChip } from '../lib/cite';
import { saveExport, slug } from '../lib/exports';
import { runName, runNameOf } from '../lib/runName';
import { ipc, type CollectionRunSummary, type MigrateSource, type Migration, type MigrationCite, type MigrationDecision, type MigrationFlow } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { useStore } from '../state/store';
import { ShowInFolder, useWrittenPath } from './ShowInFolder';

type Tab = 'text' | 'not-mapped' | 'differences';

const errorText = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** The targets a translation can be written for, as the vendors name their products. */
export const TARGET_LABELS: Record<string, string> = { asa: 'Cisco ASA', fortios: 'FortiOS', panos: 'PAN-OS', srx: 'Juniper SRX' };

/** Whether a target's rules name zones, so the map gives a zone for each source zone. */
export function mapsToZones(target: string): boolean {
  return target === 'panos' || target === 'srx';
}

/** The runs a firewall can be translated from, newest first. */
export function translatableRuns(runs: CollectionRunSummary[]): CollectionRunSummary[] {
  return runs.filter((r) => !r.planOnly && r.devices > 0 && r.status !== 'running').sort((a, b) => b.startedMs - a.startedMs);
}

/** A flow class in words: `tcp/443 from 10.0.0.0 (inside) to …`. */
export function flowService(f: MigrationFlow): string {
  if (f.protocol === 6 && f.port !== null) return `tcp/${f.port}`;
  if (f.protocol === 17 && f.port !== null) return `udp/${f.port}`;
  if (f.protocol === 1) return 'icmp';
  return `protocol ${f.protocol}`;
}

function decision(d: MigrationDecision): string {
  return d.rule ? t('migrate.decision', { verdict: d.verdict, rule: d.rule }) : d.verdict;
}

function Cites({ cites }: { cites: MigrationCite[] }) {
  if (cites.length === 0) return null;
  return (
    <span className="cv-migrate-cites">
      {cites.map((c) => (
        <span key={c.handle} className="cv-cite-chip" data-hint="migrate-cite" data-handle={c.handle} title={`${c.command} on ${c.device}${c.when ? ` at ${c.when}` : ''}`}>
          {handleChip(c.handle)}
        </span>
      ))}
    </span>
  );
}

/** The Collect tab's way in: a line of help and the button that opens the dialog. */
export function MigrateSection({ runs }: { runs: CollectionRunSummary[] }) {
  const [open, setOpen] = useState(false);
  const usable = translatableRuns(runs);
  return (
    <section data-region="migrate">
      <h3>{t('migrate.title')}</h3>
      <p className="cv-help">{usable.length ? t('migrate.help') : t('migrate.noRuns')}</p>
      <button type="button" className="cv-btn" data-action="migrate-open" disabled={usable.length === 0} onClick={() => setOpen(true)}>
        {t('migrate.open')}
      </button>
      {open && <MigrateDialog runs={usable} onClose={() => setOpen(false)} />}
    </section>
  );
}

export function MigrateDialog({ runs, onClose }: { runs: CollectionRunSummary[]; onClose: () => void }) {
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const [runId, setRunId] = useState<string>(runs[0]?.id ?? '');
  const [sources, setSources] = useState<MigrateSource[] | null>(null);
  const [device, setDevice] = useState('');
  const [target, setTarget] = useState('');
  const [map, setMap] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [result, setResult] = useState<Migration | null>(null);
  const [tab, setTab] = useState<Tab>('text');
  const [note, setNote] = useState<string | null>(null);
  const [written, keepWritten] = useWrittenPath(note);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.stopPropagation();
      onClose();
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [onClose]);

  useEffect(() => {
    if (!runId) return;
    let live = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect -- starts a read from the backend when its inputs change; clearing or marking busy first is intended
    setSources(null);
    setResult(null);
    ipc
      .migrateSources(runId)
      .then((found) => {
        if (!live) return;
        setSources(found);
        const first = found[0];
        setDevice(first?.device ?? '');
        setTarget(first?.targets[0] ?? '');
        setMap({});
      })
      .catch((e) => live && setProblem(errorText(e)));
    return () => {
      live = false;
    };
  }, [runId]);

  const source = useMemo(() => sources?.find((s) => s.device === device) ?? null, [sources, device]);
  const mapped = Object.fromEntries(Object.entries(map).map(([k, v]) => [k, v.trim()]).filter(([, v]) => v !== ''));
  const ready = !!source && !!target && Object.keys(mapped).length > 0 && !busy;

  const translate = async () => {
    if (!source) return;
    setBusy(true);
    setProblem(null);
    setNote(null);
    try {
      setResult(await ipc.migrateTranslate(runId, source.device, target, mapped));
      setTab('text');
    } catch (e) {
      setResult(null);
      setProblem(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const save = async (name: string, content: string, mime: string) => {
    try {
      const path = await saveExport(name, content, mime, exportFolder);
      if (path) {
        const line = t('migrate.saved', { path });
        keepWritten(line, path);
        setNote(line);
      }
    } catch (e) {
      setProblem(errorText(e));
    }
  };

  const copy = (text: string) => {
    void navigator.clipboard?.writeText(text).then(
      () => setNote(t('migrate.copied')),
      (e: unknown) => setProblem(errorText(e)),
    );
  };

  const e = result?.equivalence ?? null;
  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-migrate" role="dialog" aria-modal="true" aria-label={t('migrate.title')} data-region="migrate-dialog">
        <h2>{t('migrate.title')}</h2>
        <p>{t('migrate.help')}</p>
        <div className="cv-migrate-form">
          <label className="cv-field">
            <span>{t('migrate.run')}</span>
            <select className="cv-input" data-field="migrate-run" value={runId} onChange={(ev) => setRunId(ev.target.value)}>
              {runs.map((r) => (
                <option key={r.id} value={r.id}>
                  {t('migrate.runOption', { run: runName(r.startedMs), how: r.source === 'import' ? t('asbuilt.imported') : t('asbuilt.live', { seed: r.seed }) })}
                </option>
              ))}
            </select>
          </label>
          {sources && sources.length === 0 && <p className="cv-help" data-hint="migrate-no-sources">{t('migrate.noSources')}</p>}
          {sources && sources.length > 0 && (
            <>
              <label className="cv-field">
                <span>{t('migrate.source')}</span>
                <select
                  className="cv-input"
                  data-field="migrate-source"
                  value={device}
                  onChange={(ev) => {
                    const next = sources.find((s) => s.device === ev.target.value);
                    setDevice(ev.target.value);
                    setTarget(next?.targets[0] ?? '');
                    setMap({});
                    setResult(null);
                  }}
                >
                  {sources.map((s) => (
                    <option key={s.device} value={s.device}>
                      {t('migrate.sourceOption', { name: s.name, vendor: s.vendor, rules: t('migrate.rules', { count: s.rules }) })}
                    </option>
                  ))}
                </select>
              </label>
              <label className="cv-field">
                <span>{t('migrate.target')}</span>
                <select className="cv-input" data-field="migrate-target" value={target} onChange={(ev) => { setTarget(ev.target.value); setResult(null); }}>
                  {(source?.targets ?? []).map((x) => (
                    <option key={x} value={x}>{TARGET_LABELS[x] ?? x}</option>
                  ))}
                </select>
              </label>
            </>
          )}
        </div>
        {source && (
          <section data-region="migrate-map">
            <h3>{t('migrate.map')}</h3>
            <p className="cv-help">{mapsToZones(target) ? t('migrate.mapHelpZones') : t('migrate.mapHelp')}</p>
            <table className="cv-tr-table">
              <thead>
                <tr><th>{t('migrate.zone')}</th><th>{mapsToZones(target) ? t('migrate.targetZone') : t('migrate.interface')}</th></tr>
              </thead>
              <tbody>
                {source.zones.map((z) => (
                  <tr key={z}>
                    <td className="cv-mono">{z}</td>
                    <td>
                      <input
                        className="cv-input cv-mono"
                        data-field="migrate-map"
                        data-zone={z}
                        aria-label={`${mapsToZones(target) ? t('migrate.targetZone') : t('migrate.interface')}: ${z}`}
                        spellCheck={false}
                        value={map[z] ?? ''}
                        onChange={(ev) => setMap({ ...map, [z]: ev.target.value })}
                      />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
        )}
        {problem && <p className="cv-problem" data-hint="migrate-problem">{problem}</p>}
        <div className="cv-modal-actions">
          <button type="button" className="cv-btn" data-action="migrate-close" onClick={onClose}>{t('migrate.close')}</button>
          <button type="button" className="cv-btn cv-btn-start" data-action="migrate-translate" disabled={!ready} onClick={() => void translate()}>
            {busy ? t('migrate.translating') : t('migrate.translate')}
          </button>
        </div>
        {result && (
          <section data-region="migrate-result">
            <p className="cv-migrate-untested" data-hint="migrate-untested">{result.untested}</p>
            <p className="cv-help" data-hint="migrate-statement">{result.statement}</p>
            <p className="cv-help" data-hint="migrate-times">{t('migrate.times', { run: runNameOf(result.run.id, runs, t('timeline.earlierRun')), times: result.run.times })}</p>
            {result.withheld.length > 0 && (
              <ul className="cv-migrate-withheld" data-region="migrate-withheld">
                {result.withheld.map((w) => <li key={w}>{w}</li>)}
              </ul>
            )}
            <div className="cv-tabs" role="tablist">
              <button type="button" role="tab" data-tab="text" aria-selected={tab === 'text'} className={tab === 'text' ? 'is-active' : ''} onClick={() => setTab('text')}>{t('migrate.tabText')}</button>
              <button type="button" role="tab" data-tab="not-mapped" aria-selected={tab === 'not-mapped'} className={tab === 'not-mapped' ? 'is-active' : ''} onClick={() => setTab('not-mapped')}>{t('migrate.tabNotMapped', { count: result.notMapped.length })}</button>
              <button type="button" role="tab" data-tab="differences" aria-selected={tab === 'differences'} className={tab === 'differences' ? 'is-active' : ''} onClick={() => setTab('differences')}>{t('migrate.tabDifferences', { count: e?.differences.length ?? 0 })}</button>
            </div>
            {tab === 'text' && (
              <div data-region="migrate-text-tab">
                {result.text ? <pre className="cv-migrate-text cv-mono" data-region="migrate-text">{result.text}</pre> : <p className="cv-help">{t('migrate.textWithheld')}</p>}
                {result.assumptions.length > 0 && (
                  <>
                    <h3>{t('migrate.assumptions')}</h3>
                    <ul data-region="migrate-assumptions">
                      {result.assumptions.map((a, i) => <li key={i}>{a.text} <Cites cites={a.cites} /></li>)}
                    </ul>
                  </>
                )}
              </div>
            )}
            {tab === 'not-mapped' && (
              <div data-region="migrate-not-mapped">
                {result.notMapped.length === 0 ? <p className="cv-help">{t('migrate.allMapped')}</p> : (
                  <ul>
                    {result.notMapped.map((g, i) => (
                      <li key={i} data-code={g.code}>
                        <strong>{g.subject}</strong> <span className="cv-mono">[{g.code}]</span> {g.reason} <Cites cites={g.cites} />
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            )}
            {tab === 'differences' && (
              <div data-region="migrate-differences">
                {!e ? <p className="cv-help">{t('migrate.comparisonWithheld')}</p> : (
                  <>
                    <p className="cv-help" data-hint="migrate-compared">
                      {t('migrate.compared', { compared: e.compared, cap: e.cap, equal: e.equal, differences: e.differences.length, undetermined: e.undetermined })}
                      {e.capped ? ` ${t('migrate.capped')}` : ''}
                    </p>
                    {e.byRule.length === 0 && <p className="cv-help">{t('migrate.noDifferences')}</p>}
                    {e.byRule.map((r) => (
                      <div key={r.rule ?? ''} data-region="migrate-rule" data-rule={r.rule ?? ''}>
                        <h3>{r.rule ?? t('migrate.defaultRule')} <Cites cites={r.cites} /></h3>
                        <ul>
                          {r.flows.map((f, i) => {
                            const d = e.differences.find((x) => x.flow.from === f.from && x.flow.to === f.to && x.flow.src === f.src && x.flow.dst === f.dst && x.flow.protocol === f.protocol && x.flow.port === f.port);
                            return (
                              <li key={i} className="cv-mono">
                                {t('migrate.flow', { service: flowService(f), src: f.src, from: f.from, dst: f.dst, to: f.to, source: d ? decision(d.source) : '', target: d ? decision(d.target) : '' })}
                              </li>
                            );
                          })}
                        </ul>
                      </div>
                    ))}
                    {e.shadowed.length > 0 && (
                      <>
                        <h3>{t('migrate.shadowed')}</h3>
                        <ul data-region="migrate-shadowed">
                          {e.shadowed.map((x) => <li key={x.rule}><strong>{x.rule}</strong> ({x.kind}): {x.reason} <Cites cites={x.cites} /></li>)}
                        </ul>
                      </>
                    )}
                    <h3>{t('migrate.nat')}</h3>
                    <ul data-region="migrate-nat">
                      {e.nat.map((x, i) => <li key={i} data-outcome={x.outcome}><strong>{x.subject}</strong> ({x.outcome}): {x.detail} <Cites cites={x.cites} /></li>)}
                    </ul>
                    {e.notSampled.length > 0 && (
                      <>
                        <h3>{t('migrate.notSampled')}</h3>
                        <ul>{e.notSampled.map((x) => <li key={x}>{x}</li>)}</ul>
                      </>
                    )}
                    {e.unread.length > 0 && (
                      <>
                        <h3>{t('migrate.unread')}</h3>
                        <ul>{e.unread.map((x) => <li key={x} className="cv-mono">{x}</li>)}</ul>
                      </>
                    )}
                    <h3>{t('migrate.limits')}</h3>
                    <ul data-region="migrate-limits">{e.limits.map((x) => <li key={x}>{x}</li>)}</ul>
                  </>
                )}
              </div>
            )}
            <div className="cv-modal-actions">
              <button type="button" className="cv-btn" data-action="migrate-copy" disabled={!result.text} onClick={() => copy(result.text)}>{t('migrate.copy')}</button>
              <button type="button" className="cv-btn" data-action="migrate-export-text" disabled={!result.text} onClick={() => void save(`${slug(result.name)}-to-${result.target}.txt`, result.text, 'text/plain')}>{t('migrate.exportText')}</button>
              <button type="button" className="cv-btn" data-action="migrate-export-report" onClick={() => void save(`${slug(result.name)}-to-${result.target}-migration.md`, result.markdown, 'text/markdown')}>{t('migrate.exportReport')}</button>
            </div>
            {note && <p className="cv-help" data-hint="migrate-note">{note}<ShowInFolder path={written} /></p>}
          </section>
        )}
      </div>
    </div>
  );
}
