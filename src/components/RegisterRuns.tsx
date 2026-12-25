/**
 * The register and the runs the project keeps.
 *
 * Three things, each opened from the register's bar and each changing
 * nothing until a person says so:
 *
 * - **From a kept run** plans what a crawl, a collection run or a ping sweep
 *   saw into the register (the newest by default, any kept one by choice),
 *   and adds it as one change that one Undo takes back.
 * - **Check against kept runs** reads every kept run and reports held
 *   addresses answering with another MAC, addresses two MACs answered for
 *   in one run, and held addresses none of the last runs that could have
 *   heard them did. A report: nothing is released or rewritten.
 * - **Compare sweeps** sets a kept sweep against the one before it of the
 *   same subnets: what is new, what is gone, what answers with another MAC.
 */
import { useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { saveExport, slug } from '../lib/exports';
import { entriesOf, type IpamBlock } from '../lib/ipam';
import type { IngestPlan } from '../lib/ipamIngest';
import { asEntry, planIngestOf } from '../lib/ipamIngest';
import { reconcile, type ObservedRun, type Reconciled, type RunKind } from '../lib/ipamSightings';
import { ipc } from '../lib/ipc';
import { keepSightings, listKeptRuns, observedRuns, sightingsOf, type KeptRun } from '../lib/keptRuns';
import { compareSweeps, previousSweep, sweepChangesCsv, type SweepChange, type SweepChangeRow } from '../lib/sweepCompare';
import { formatTime } from '../lib/timeFormat';
import { useStore } from '../state/store';

export type RunsMode = 'ingest' | 'check' | 'compare';

/** A problem, or a line that went well and, where it names a file written, that file. */
type Say = (message: string | null, ok?: string, path?: string) => void;

const kindWord = (k: RunKind) => t(`ipam.runKind.${k}`);
const changeWord = (c: SweepChange) => t(`ipam.compareChange.${c}`);
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** How many rows of each list are drawn; the rest are counted in the title. */
const SHOWN = 50;

export function RegisterRuns({ mode, blocks, say, onClose }: {
  mode: RunsMode;
  blocks: readonly IpamBlock[];
  say: Say;
  onClose: () => void;
}) {
  const timeFormat = useStore((s) => s.settings.timeFormat);
  const when = (ms: number) => formatTime(ms, timeFormat, false);
  const [runs, setRuns] = useState<KeptRun[] | null>(null);

  useEffect(() => {
    const meta = useStore.getState().meta;
    if (!meta) return;
    let live = true;
    void listKeptRuns(meta.id)
      .then((r) => { if (live) setRuns(r); })
      .catch((e: unknown) => say(message(e)));
    return () => { live = false; };
  }, [mode, say]);

  const label = (r: KeptRun) => {
    const text = t('ipam.runOption', { kind: kindWord(r.kind), when: r.named, label: r.label });
    return r.complete ? text : t('ipam.runStopped', { run: text });
  };

  return (
    <div className={`cv-lab-panel cv-register-runs cv-register-runs-${mode}`}>
      {runs === null ? null : runs.length === 0 ? (
        <p className="cv-help">{t('ipam.noKeptRuns')}</p>
      ) : mode === 'ingest' ? (
        <IngestFromRun runs={runs} label={label} say={say} onClose={onClose} />
      ) : mode === 'check' ? (
        <CheckRuns blocks={blocks} when={when} say={say} />
      ) : (
        <CompareSweeps runs={runs} label={label} when={when} say={say} />
      )}
      <button type="button" className="cv-btn cv-btn-small" onClick={onClose}>
        {t('ipam.importDiscard')}
      </button>
    </div>
  );
}

function IngestFromRun({ runs, label, say, onClose }: {
  runs: KeptRun[];
  label: (r: KeptRun) => string;
  say: Say;
  onClose: () => void;
}) {
  const [runId, setRunId] = useState(runs[0]!.id);
  // The plan of the run it was made from; another run chosen shows nothing
  // until its own plan is ready.
  const [planned, setPlanned] = useState<{ runId: string; plan: IngestPlan } | null>(null);
  const plan = planned?.runId === runId ? planned.plan : null;

  useEffect(() => {
    const run = runs.find((r) => r.id === runId);
    if (!run) return;
    let live = true;
    void sightingsOf(run)
      .then((sightings) => {
        if (live) setPlanned({ runId: run.id, plan: planIngestOf(sightings, entriesOf(useStore.getState().doc.ipam)) });
      })
      .catch((e: unknown) => say(message(e)));
    return () => { live = false; };
  }, [runId, runs, say]);

  const apply = () => {
    if (!plan) return;
    // All of them as one change: one Undo takes the ingest back.
    const { added, refused } = useStore.getState().addIpamEntries(plan.candidates.map(asEntry), t('ipam.ingestStep'));
    onClose();
    say(null, refused ? t('ipam.importedSome', { added, refused }) : t('ipam.ingestedAll', { count: added }));
  };

  return (
    <>
      <label className="cv-field">
        <span>{t('ipam.ingestRun')}</span>
        <select className="cv-input cv-ingest-run" value={runId} onChange={(e) => setRunId(e.target.value)}>
          {runs.map((r) => <option key={r.id} value={r.id}>{label(r)}</option>)}
        </select>
      </label>
      {plan && (
        <>
          <p className="cv-ingest-ready">{t('ipam.ingestReady', { count: plan.candidates.length })}</p>
          {plan.alreadyHeld > 0 && <p className="cv-help">{t('ipam.ingestHeld', { count: plan.alreadyHeld })}</p>}
          {plan.skipped.length > 0 && (
            <p className="cv-help">
              {t('ipam.ingestSkipped', { list: plan.skipped.map((s) => `${s.value} (${s.why})`).join(', ') })}
            </p>
          )}
          <ul className="cv-help cv-ingest-list">
            {plan.candidates.slice(0, 8).map((c) => (
              <li key={c.address}>{c.address}: {c.label} ({c.seenOn})</li>
            ))}
          </ul>
          <button type="button" className="cv-btn cv-btn-start cv-ingest-apply" onClick={apply}
            disabled={plan.candidates.length === 0}>
            {t('ipam.ingestApply')}
          </button>
        </>
      )}
    </>
  );
}

function CheckRuns({ blocks, when, say }: {
  blocks: readonly IpamBlock[];
  when: (ms: number) => string;
  say: Say;
}) {
  const [quietAfter, setQuietAfter] = useState(3);
  const ipam = useStore((s) => s.doc.ipam);
  // The kept runs are read once, when the check is opened; the register
  // edited or the count changed is checked again against what was read.
  const [observed, setObserved] = useState<{ key: string; runs: ObservedRun[] } | null>(null);

  useEffect(() => {
    const meta = useStore.getState().meta;
    if (!meta) return;
    let live = true;
    void observedRuns(meta.id)
      .then((read) => { if (live) setObserved(read); })
      .catch((e: unknown) => say(message(e)));
    return () => { live = false; };
  }, [say]);

  const subnets = useMemo(() => blocks.map((b) => b.cidr), [blocks]);
  const found = useMemo((): Reconciled | null =>
    (observed ? reconcile(entriesOf(ipam), observed.runs, { quietAfter, subnets }) : null),
  [observed, ipam, quietAfter, subnets]);
  // What the filter's seen: reads, for this project while it is open.
  useEffect(() => {
    if (found && observed) keepSightings(found, observed.key);
  }, [found, observed]);

  if (!found) return null;
  const nothing = !found.macMismatches.length && !found.twoMacs.length && !found.quiet.length;
  return (
    <>
      <p className="cv-check-read">{t('ipam.checkRead', { count: found.runsRead })}</p>
      <p className="cv-help">{t('ipam.checkNote')}</p>
      <label className="cv-field cv-field-narrow">
        <span>{t('ipam.checkQuietAfter')}</span>
        <input className="cv-input cv-check-quiet-after" type="number" min={1} max={10} value={quietAfter}
          onChange={(e) => setQuietAfter(Math.min(10, Math.max(1, Number(e.target.value) || 1)))} />
      </label>
      {nothing && <p className="cv-help cv-check-nothing">{t('ipam.checkNothing')}</p>}
      {found.macMismatches.length > 0 && (
        <section className="cv-check-macs">
          <strong>{t('ipam.checkMacTitle', { count: found.macMismatches.length })}</strong>
          <table className="cv-table">
            <thead><tr>
              <th>{t('ipam.colAddress')}</th><th>{t('ipam.colName')}</th><th>{t('ipam.colHeldFor')}</th>
              <th>{t('ipam.colHeard')}</th><th>{t('ipam.colWhere')}</th><th>{t('ipam.colWhen')}</th>
            </tr></thead>
            <tbody>
              {found.macMismatches.slice(0, SHOWN).map((m) => (
                <tr key={m.address}>
                  <td>{m.address}</td><td>{m.label}</td><td>{m.expected}</td>
                  <td>{m.seen}</td><td>{m.seenOn}</td><td className="cv-help">{when(m.at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
      {found.twoMacs.length > 0 && (
        <section className="cv-check-two">
          <strong>{t('ipam.checkTwoTitle', { count: found.twoMacs.length })}</strong>
          <table className="cv-table">
            <thead><tr>
              <th>{t('ipam.colAddress')}</th><th>{t('ipam.colMacs')}</th><th>{t('ipam.colWhere')}</th><th>{t('ipam.colWhen')}</th>
            </tr></thead>
            <tbody>
              {found.twoMacs.slice(0, SHOWN).map((m) => (
                <tr key={m.address}>
                  <td>{m.address}</td><td>{m.macs.join(', ')}</td><td>{m.seenOn.join(', ')}</td>
                  <td className="cv-help">{when(m.at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
      {found.quiet.length > 0 && (
        <section className="cv-check-quiet">
          <strong>{t('ipam.checkQuietTitle', { count: found.quiet.length, runs: t('plural.run', { count: quietAfter }) })}</strong>
          <table className="cv-table">
            <thead><tr>
              <th>{t('ipam.colAddress')}</th><th>{t('ipam.colName')}</th><th>{t('ipam.colHeldAs')}</th><th>{t('ipam.colLastHeard')}</th>
            </tr></thead>
            <tbody>
              {found.quiet.slice(0, SHOWN).map((q) => (
                <tr key={q.address}>
                  <td>{q.address}</td><td>{q.label}</td><td>{t(`ipam.kind.${q.kind}`)}</td>
                  <td className="cv-help">{q.lastSeen ? when(q.lastSeen.at) : t('ipam.never')}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
    </>
  );
}

function CompareSweeps({ runs, label, when, say }: {
  runs: KeptRun[];
  label: (r: KeptRun) => string;
  when: (ms: number) => string;
  say: Say;
}) {
  const sweeps = useMemo(
    () => runs.filter((r) => r.kind === 'sweep' && r.complete).map((r) => ({ ...r, takenAt: r.at, subnets: r.subnets ?? [] })),
    [runs],
  );
  const [sweepId, setSweepId] = useState(sweeps[0]?.id ?? '');
  const before = useMemo(() => {
    const of = sweeps.find((s) => s.id === sweepId);
    return of ? previousSweep(sweeps, of) : null;
  }, [sweeps, sweepId]);
  const [compared, setCompared] = useState<{ key: string; against: number; rows: SweepChangeRow[] } | null>(null);
  const key = `${before?.id ?? ''}>${sweepId}`;
  const rows = before === null ? 'none' : compared?.key === key ? compared : null;
  const exportFolder = useStore((s) => s.settings.exportFolder);

  useEffect(() => {
    if (!before) return;
    let live = true;
    void Promise.all([ipc.sweepRunHosts(before.id), ipc.sweepRunHosts(sweepId)])
      .then(([a, b]) => {
        if (live) setCompared({ key: `${before.id}>${sweepId}`, against: before.at, rows: compareSweeps(a, b) });
      })
      .catch((e: unknown) => say(message(e)));
    return () => { live = false; };
  }, [before, sweepId, say]);

  if (sweeps.length === 0) return <p className="cv-help">{t('ipam.noSweeps')}</p>;
  const save = (changes: SweepChangeRow[]) => {
    const name = `${slug(useStore.getState().meta?.name ?? 'sweep')}-sweep-changes.csv`;
    void saveExport(name, sweepChangesCsv(changes), 'text/csv', exportFolder)
      .then((path) => { if (path) say(null, t('ipam.compareExported', { path }), path); })
      .catch((e: unknown) => say(message(e)));
  };

  return (
    <>
      <label className="cv-field">
        <span>{t('ipam.compareSweep')}</span>
        <select className="cv-input cv-compare-sweep" value={sweepId} onChange={(e) => setSweepId(e.target.value)}>
          {sweeps.map((r) => <option key={r.id} value={r.id}>{label(r)}</option>)}
        </select>
      </label>
      {rows === 'none' && <p className="cv-help cv-compare-none">{t('ipam.noPreviousSweep')}</p>}
      {rows && rows !== 'none' && (
        <>
          <p className="cv-help cv-compare-against">{t('ipam.compareAgainst', { when: when(rows.against) })}</p>
          {rows.rows.length === 0 ? (
            <p className="cv-help">{t('ipam.compareNothing')}</p>
          ) : (
            <>
              <table className="cv-table cv-compare-rows">
                <thead><tr>
                  <th>{t('ipam.colAddress')}</th><th>{t('ipam.colChange')}</th><th>{t('ipam.colMacBefore')}</th>
                  <th>{t('ipam.colMacAfter')}</th><th>{t('ipam.colName')}</th>
                </tr></thead>
                <tbody>
                  {rows.rows.map((r) => (
                    <tr key={r.ip} className={`is-${r.change}`}>
                      <td>{r.ip}</td><td>{changeWord(r.change)}</td><td>{r.macBefore ?? ''}</td>
                      <td>{r.macAfter ?? ''}</td><td>{r.hostname ?? ''}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <button type="button" className="cv-btn cv-btn-small cv-compare-export" onClick={() => save(rows.rows)}>
                {t('ipam.compareExport')}
              </button>
            </>
          )}
        </>
      )}
    </>
  );
}
