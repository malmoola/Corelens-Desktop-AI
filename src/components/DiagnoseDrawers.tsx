/**
 * The drawer for what a diagnosis on the map marks: a hop of a path, with
 * every check, the command and time each was read from, the finding's
 * evidence lines and the parsed rows the checks read; or the findings on a
 * device or a link. Everything shown that came from a device is text,
 * quoted as the report has it with secrets already removed.
 */
import { Said } from './Said';
import { timesNow } from './useTimes';
import { useMemo } from 'react';

import { t } from '../i18n';
import { topCause } from '../lib/diagnose';
import { restampEvidence } from '../lib/stamps';
import { hopEvidence, hopNodeOnPage, nodeIdsByName } from '../lib/diagnosisOverlay';
import type { DiagnoseFinding } from '../lib/ipc';
import { activePage } from '../lib/pages';
import { useStore } from '../state/store';

/** When an answer was read, written the way the Times setting says, or
 *  that it was not recorded. The setting is the application's, changed only
 *  on the start screen, so it is read when this is drawn. */
const when = (ms: number | null | undefined) => (ms && ms > 0 ? timesNow().when(ms) : t('diagnose.drawer.notRecorded'));

/** Lines of evidence, one under the other. */
const evidenceText = (lines: string[]) => lines.map((l) => restampEvidence(l, timesNow().when)).join('\n');

/** Selects a device on the canvas: the one given, or the first of a name. */
function SelectDevice({ name, nodeId }: { name: string; nodeId?: string | null }) {
  const page = useStore((s) => activePage(s.doc));
  const select = useStore((s) => s.select);
  const id = useMemo(() => (nodeId !== undefined ? nodeId : (nodeIdsByName(page.nodes)(name)[0] ?? null)), [page.nodes, name, nodeId]);
  return id ? (
    <button type="button" className="cv-btn cv-btn-small" data-action="diagnosis-select-device" onClick={() => select(id, null)}>
      {t('drawer.selectOnCanvas')}
    </button>
  ) : (
    <span className="cv-help">{t('drawer.notDrawn')}</span>
  );
}

function Gone() {
  return <p className="cv-help">{t('diagnose.drawer.gone')}</p>;
}

/** One finding: what it says, its evidence lines, and where it was read. */
function FindingBlock({ f }: { f: DiagnoseFinding }) {
  const cites = f.cites && f.cites.length > 0 ? f.cites.map((c) => ({ device: c.device, command: c.command, atMs: c.atMs, collected: !!c.collected })) : [{ device: f.device, command: f.command ?? '', atMs: f.askedMs ?? 0, collected: false }];
  return (
    <li className={`cv-diag-drawer-finding is-${f.severity}`} data-finding={f.id} data-severity={f.severity}>
      <strong>{f.title}</strong> <span className="cv-help">({f.severity}, {f.layer})</span>
      <p><Said text={f.says} /></p>
      {f.evidence.length > 0 && <pre className="cv-mono" data-hint="diagnosis-evidence">{evidenceText(f.evidence)}</pre>}
      <ul className="cv-help" data-hint="diagnosis-read-from">
        {cites.map((c, i) => (
          <li key={i}>
            {t('diagnose.drawer.readFrom', { device: c.device, command: c.command || t('diagnose.drawer.notRecorded'), time: when(c.atMs) })}
            {c.collected && <> ({t('diagnose.citeCollected')})</>}
          </li>
        ))}
      </ul>
    </li>
  );
}

export function DiagnoseHopDrawer({ runId, leg, hop }: { runId: string; leg: number; hop: number }) {
  const report = useStore((s) => (s.diagnosis?.report.id === runId ? s.diagnosis.report : null));
  const ev = useMemo(() => (report ? hopEvidence(report, leg, hop) : null), [report, leg, hop]);
  // The device the map marks for this hop, which among several of one name
  // is the one linked to the hops either side.
  const page = useStore((s) => activePage(s.doc));
  const nodeId = useMemo(() => (report ? hopNodeOnPage(page, report, leg, hop) : null), [page, report, leg, hop]);
  if (!report || !ev) return <Gone />;
  const tables = [...new Set(ev.rows.map((r) => r.table))];
  return (
    <div className="cv-drawer-diagnosis" data-region="diagnosis-hop" data-hop={`${leg}:${hop}`} data-state={ev.state}>
      <h2 className="cv-inspector-title">{t('diagnose.drawer.hopTitle', { n: hop + 1, device: ev.device })}</h2>
      <p className={`cv-diag-drawer-state is-${ev.state}`} data-hint="diagnosis-hop-state">{t(`diagnose.map.state.${ev.state}`)}</p>
      <SelectDevice name={ev.device} nodeId={nodeId} />
      <div className="cv-drawer-facts">
        <div className="cv-drawer-fact"><span className="cv-help">{t('diagnose.drawer.inPort')}</span> <span className="cv-mono">{ev.inPort || '—'}</span></div>
        <div className="cv-drawer-fact"><span className="cv-help">{t('diagnose.drawer.outPort')}</span> <span className="cv-mono">{ev.outPort || '—'}</span></div>
        {leg > 0 && <div className="cv-drawer-fact"><span className="cv-help">{t('diagnose.drawer.leg')}</span> <span>{leg + 1}</span></div>}
      </div>
      <section className="cv-section">
        <h3>{t('diagnose.drawer.checks')}</h3>
        {ev.checks.length === 0 ? (
          <p className="cv-help">{t('diagnose.drawer.noChecks')}</p>
        ) : (
          <ul className="cv-diag-drawer-checks" data-region="diagnosis-hop-checks">
            {ev.checks.map((c, i) => (
              <li key={i} data-verdict={c.verdict}>
                <span className={`cv-diag-verdict is-${c.verdict}`}>{t(`diagnose.drawer.verdict.${c.verdict}`)}</span> <strong>{c.what}</strong>: <Said text={c.detail} />
                <div className="cv-help" data-hint="diagnosis-check-source">
                  {t('diagnose.drawer.asked', { command: c.command ?? t('diagnose.drawer.notRecorded'), time: when(c.askedMs) })}
                  {c.collected && <> ({t('diagnose.citeCollected')})</>}
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>
      {ev.evidence.length > 0 && (
        <section className="cv-section">
          <h3>{t('diagnose.drawer.evidence')}</h3>
          <pre className="cv-mono" data-hint="diagnosis-evidence">{evidenceText(ev.evidence)}</pre>
        </section>
      )}
      {tables.length > 0 && (
        <section className="cv-section" data-region="diagnosis-hop-rows">
          <h3>{t('diagnose.drawer.rows')}</h3>
          {tables.map((table) => {
            const rows = ev.rows.filter((r) => r.table === table).map((r) => r.row);
            const cols = [...new Set(rows.flatMap((r) => Object.keys(r)))];
            return (
              <div key={table} className="cv-diag-drawer-table" data-table={table}>
                <h4 className="cv-mono">{table}</h4>
                <table className="cv-table">
                  <thead>
                    <tr>{cols.map((c) => <th key={c}>{c}</th>)}</tr>
                  </thead>
                  <tbody>
                    {rows.map((r, i) => (
                      <tr key={i}>{cols.map((c) => <td key={c} className="cv-mono">{r[c] ?? ''}</td>)}</tr>
                    ))}
                  </tbody>
                </table>
              </div>
            );
          })}
        </section>
      )}
      {ev.others.length > 0 && (
        <section className="cv-section">
          <h3>{t('diagnose.drawer.otherFindings', { count: ev.others.length })}</h3>
          <ul className="cv-diag-drawer-findings" data-region="diagnosis-hop-others">
            {ev.others.map((f) => <FindingBlock key={f.id} f={f} />)}
          </ul>
        </section>
      )}
    </div>
  );
}

export function DiagnoseFindingDrawer({ runId, findings }: { runId: string; findings: string[] }) {
  const report = useStore((s) => (s.diagnosis?.report.id === runId ? s.diagnosis.report : null));
  const list = useMemo(() => (report ? findings.map((id) => report.findings.find((f) => f.id === id)).filter((f): f is DiagnoseFinding => Boolean(f)) : []), [report, findings]);
  if (!report || list.length === 0) return <Gone />;
  const devices = [...new Set(list.map((f) => f.device))];
  const top = topCause(report);
  const isCause = top ? list.some((f) => top.findings[0] === f.id) : false;
  return (
    <div className="cv-drawer-diagnosis" data-region="diagnosis-findings">
      <h2 className="cv-inspector-title">{list[0]!.title}</h2>
      {isCause && top && <p className="cv-help" data-hint="diagnosis-top-cause">{t('diagnose.drawer.topCause', { title: top.title, confidence: Math.round(top.confidence * 100) })}</p>}
      {devices.map((d) => (
        <div key={d} className="cv-drawer-fact">
          <span>{d}</span> <SelectDevice name={d} />
        </div>
      ))}
      <ul className="cv-diag-drawer-findings">
        {list.map((f) => <FindingBlock key={f.id} f={f} />)}
      </ul>
    </div>
  );
}
