import { useState } from 'react';

import { t } from '../i18n';
import { checkRowsInOrder, needsTypedNameIn } from '../lib/changes';
import { clock } from '../lib/investigations';
import { ipc, type Change, type ChangeBlastRadius, type ChangeCheckPlan, type ChangeCheckRow, type ChangeChecks as Checks, type ChangeDiffLine, type ChangeReading, type ChangeTarget, type ChangeUnknownReach } from '../lib/ipc';
import { ChromeIcon } from './chromeIcons';

/**
 * A change's checks on one device: before the push, the plan (what will be
 * read right before the push and again after it, and why those commands);
 * after it, each command's two readings compared fact by fact, the
 * regressions first. Every row says which device answered which command
 * and when, by Corelens's own clock.
 */
export function ChangeChecks({ target }: { target: ChangeTarget }) {
  if (target.checks) return <CheckResults checks={target.checks} />;
  if (target.checkPlan) return <CheckPlan plan={target.checkPlan} />;
  return null;
}

/** A diff as the dialog shows it: each line with its mark. */
export function ChangeDiff({ lines }: { lines: ChangeDiffLine[] }) {
  if (lines.length === 0) return <p className="cv-help">{t('changes.noDiff')}</p>;
  return (
    <pre className="cv-mono cv-change-diff" data-field="change-diff">
      {lines.map((d, i) => (
        <span key={i} className={d.mark === '+' ? 'is-add' : d.mark === '-' ? 'is-del' : ''}>
          {d.mark}
          {d.text}
          {'\n'}
        </span>
      ))}
    </pre>
  );
}

/** Why a reach cannot be assessed, in words. */
function unknownWhy(u: ChangeUnknownReach | null | undefined): string {
  switch (u?.reason) {
    case 'not_mapped':
      return t('changes.reach.why.not_mapped');
    case 'not_collected':
      return t('changes.reach.why.not_collected', { table: u.table ?? '' });
    case 'not_in_run':
      return t('changes.reach.why.not_in_run');
    case 'no_run':
      return t('changes.reach.why.no_run');
    default:
      return t('changes.reach.why.other');
  }
}

function verdictWords(verdict: string | undefined): string {
  switch (verdict) {
    case 'unchanged':
      return t('changes.reach.verdict.unchanged');
    case 'changed':
      return t('changes.reach.verdict.changed');
    case 'stops':
      return t('changes.reach.verdict.stops');
    default:
      return t('changes.reach.verdict.unknown');
  }
}

/** An object the lines touch, as the impact names it: its kind and what names it. */
function objectWords(object: Record<string, unknown>): string {
  const kind = typeof object.kind === 'string' ? object.kind : '';
  const rest = Object.entries(object)
    .filter(([k]) => k !== 'kind')
    .map(([, v]) => (Array.isArray(v) ? v.join(', ') : String(v)))
    .join(' ');
  return `${kind} ${rest}`.trim();
}

/**
 * What a change reaches, before it is approved: the run it was worked out
 * from and whether that run still describes the device; every device that
 * will be logged in to, at the address dialled, with the read-only
 * commands sent there; the devices it reaches that will not be read, and
 * why; what cannot be assessed; the flows of interest re-traced. Names in
 * it were read from devices and are shown as data.
 */
export function ChangeReach({ target }: { target: ChangeTarget }) {
  const b: ChangeBlastRadius | null | undefined = target.blastRadius;
  if (!b) return null;
  const logins = target.checkPlan?.neighbours ?? b.neighbours.filter((n) => n.read && n.address).map((n) => ({ device: n.device, address: n.address ?? '', steps: n.steps }));
  const notRead = b.neighbours.filter((n) => !n.read);
  const dependents = b.objects.flatMap((o) => o.dependents);
  const unknownObjects = b.objects.filter((o) => !o.known);
  const staleness = b.staleness;
  return (
    <div className="cv-change-plan" data-region="change-reach" data-raised={b.raised.join(' ')}>
      <h3>{t('changes.reach.title')}</h3>
      <p className="cv-help">{t('changes.reach.hint')}</p>
      {b.run ? <p className="cv-help" data-hint="reach-run">{t('changes.reach.run', { run: b.run.id, when: new Date(b.run.finishedMs).toLocaleString() })}</p> : <p className="cv-change-message is-warn" data-hint="reach-run">{t('changes.reach.noRun')}</p>}
      {staleness.state === 'stale' && <p className="cv-change-message is-warn" data-hint="reach-stale">{t('changes.reach.stale', { count: staleness.lines })}</p>}
      {staleness.state === 'notKept' && <p className="cv-help" data-hint="reach-stale">{t('changes.reach.notKept')}</p>}
      {staleness.state === 'notInRun' && <p className="cv-help" data-hint="reach-stale">{t('changes.reach.notInRun')}</p>}
      {logins.length > 0 && (
        <div data-region="change-reach-logins">
          <h4>{t('changes.reach.loginsTitle')}</h4>
          <ul className="cv-change-verify">
            {logins.map((n, i) => (
              <li key={i} data-device={n.device} data-address={n.address}>
                <span>{t('changes.reach.login', { device: n.device, address: n.address })}</span>{' '}
                {n.steps.map((s, j) => (
                  <code key={j} className="cv-mono">
                    {s.command}
                  </code>
                ))}
              </li>
            ))}
          </ul>
        </div>
      )}
      {notRead.length > 0 && (
        <div data-region="change-reach-not-read">
          <h4>{t('changes.reach.notReadTitle')}</h4>
          <ul className="cv-change-verify">
            {notRead.map((n, i) => (
              <li key={i} data-device={n.device}>
                {t('changes.reach.notRead', { device: n.device, why: n.why ?? '' })}
              </li>
            ))}
          </ul>
        </div>
      )}
      {dependents.length > 0 && (
        <details className="cv-change-readback" data-region="change-reach-dependents">
          <summary>{t('changes.reach.dependents')}</summary>
          <ul className="cv-change-verify">
            {dependents.map((d, i) => (
              <li key={i}>{t('changes.reach.dependent', { device: d.device, kind: d.kind, subject: d.subject, command: d.cite.command, time: at(d.cite.ranMs) })}</li>
            ))}
          </ul>
        </details>
      )}
      {(b.unknownLines.length > 0 || unknownObjects.length > 0) && (
        <div data-region="change-reach-unknown">
          <h4>{t('changes.reach.unknownTitle')}</h4>
          <ul className="cv-change-verify">
            {b.unknownLines.map((l, i) => (
              <li key={`l${i}`}>{t('changes.reach.unknownLine', { line: l.line, why: unknownWhy(l.unknown) })}</li>
            ))}
            {unknownObjects.map((o, i) => (
              <li key={`o${i}`}>{t('changes.reach.unknownObject', { object: objectWords(o.object), why: unknownWhy(o.unknown) })}</li>
            ))}
          </ul>
        </div>
      )}
      {b.flows.length > 0 && (
        <div data-region="change-reach-flows">
          <h4>{t('changes.reach.flowsTitle')}</h4>
          <ul className="cv-change-verify">
            {b.flows.map((f, i) => (
              <li key={i} data-verdict={f.verdict ?? 'unknown'}>
                {t('changes.reach.flow', { from: f.flow?.from ?? '', to: f.flow?.to ?? '', verdict: verdictWords(f.verdict) })}
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}

/** A time to the second, as the dialog shows it. */
function at(ms: number): string {
  return new Date(ms).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
}

function weightLabel(weight: string): string {
  return weight === 'light' || weight === 'heavy' || weight === 'probe' ? t(`changes.rating.${weight}`) : weight;
}

function CheckPlan({ plan }: { plan: ChangeCheckPlan }) {
  return (
    <div className="cv-change-plan" data-region="change-check-plan">
      <h3>{t('changes.checks.planTitle')}</h3>
      {plan.steps.length === 0 ? (
        <p className="cv-help" data-hint="check-plan-empty">{t('changes.checks.planEmpty')}</p>
      ) : (
        <ul className="cv-change-verify">
          {plan.steps.map((s, i) => (
            <li key={i} data-compared={s.compared ? 'facts' : 'text'}>
              <code className="cv-mono">{s.command}</code>
              <span className={`cv-change-rating is-${s.weight}`} data-hint="check-weight">{weightLabel(s.weight)}</span>
              <span className="cv-help">{s.compared ? t('changes.checks.comparesTables', { tables: s.tables.join(', ') }) : t('changes.checks.readAsText')}</span>
            </li>
          ))}
        </ul>
      )}
      <p className="cv-help">{t('changes.checks.planHint')}</p>
      {plan.gates.from === 'run' && <p className="cv-help" data-hint="check-plan-gates">{t('changes.checks.gatesFromRun', { run: plan.gates.run, when: new Date(plan.gates.finishedMs).toLocaleString() })}</p>}
      {plan.note && <p className="cv-help" data-hint="check-plan-note">{plan.note}</p>}
      {plan.leftOut.length > 0 && (
        <details className="cv-change-readback">
          <summary>{t('changes.checks.leftOut', { count: plan.leftOut.length })}</summary>
          <ul className="cv-change-verify">
            {plan.leftOut.map((l, i) => (
              <li key={i}>
                <code className="cv-mono">{l.command}</code> <span className="cv-help">{l.why}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

function CheckResults({ checks }: { checks: Checks }) {
  const rows = checkRowsInOrder(checks);
  return (
    <div className="cv-change-plan" data-region="change-checks" data-verdict={checks.verdict}>
      <h3>{t('changes.checks.title')}</h3>
      <p className={`cv-change-message is-${checks.verdict === 'clean' ? 'ok' : 'warn'}`} data-hint="check-verdict">
        {checks.verdict === 'clean' ? t('changes.checks.clean') : [checks.regressions > 0 ? t('changes.checks.regressed', { count: checks.regressions }) : null, checks.notCompared > 0 ? t('changes.checks.notCompared', { count: checks.notCompared }) : null, checks.rows.length === 0 ? t('changes.checks.noneRead') : null].filter(Boolean).join(' ')}
      </p>
      <ul className="cv-change-check-rows">
        {rows.map((r, i) => (
          <CheckRowView key={i} row={r} />
        ))}
      </ul>
    </div>
  );
}

function readAt(r: ChangeReading | null): string {
  if (!r) return t('changes.checks.notRead');
  return r.status === 'ok' ? at(r.ranMs) : t('changes.checks.readStatus', { time: at(r.ranMs), status: r.status });
}

function CheckRowView({ row }: { row: ChangeCheckRow }) {
  const regressions = row.moved.filter((m) => !m.expected).length;
  const kind = regressions > 0 ? 'regressed' : row.compared === 'facts' ? (row.moved.length > 0 ? 'expected' : 'same') : row.compared;
  const why = row.before?.why ?? row.after?.why ?? null;
  return (
    <li className={`cv-change-check-row is-${kind}`} data-row={kind} data-command={row.command}>
      <div className="cv-change-check-head">
        <ChromeIcon name={kind === 'regressed' || kind === 'notCaptured' ? 'alert' : kind === 'text' ? 'eye' : 'check'} />
        <code className="cv-mono">{row.command}</code>
        <span className="cv-help">
          {kind === 'regressed'
            ? t('changes.checks.rowRegressed', { count: regressions })
            : kind === 'notCaptured'
              ? t('changes.checks.rowNotCaptured')
              : kind === 'text'
                ? t('changes.checks.rowText')
                : kind === 'expected'
                  ? t('changes.checks.rowExpected', { count: row.moved.length })
                  : t('changes.checks.rowSame')}
        </span>
      </div>
      <p className="cv-help cv-change-cite" data-hint="check-cite">
        {t('changes.checks.cite', { device: row.device, address: row.address, command: row.command, before: readAt(row.before), after: readAt(row.after) })}
      </p>
      {why && <p className="cv-help">{why}</p>}
      {row.moved.length > 0 && (
        <table className="cv-change-facts">
          <thead>
            <tr>
              <th>{t('changes.checks.colFact')}</th>
              <th>{t('changes.checks.colBefore')}</th>
              <th>{t('changes.checks.colAfter')}</th>
            </tr>
          </thead>
          <tbody>
            {row.moved.map((m, i) => (
              <tr key={i} className={m.expected ? 'is-expected' : 'is-regression'} data-fact={m.expected ? 'expected' : 'regression'}>
                <td>
                  <span className={`cv-change-rating ${m.expected ? '' : 'is-bad'}`}>{m.expected ? t('changes.checks.expected') : t('changes.checks.regression')}</span> {m.table} <code className="cv-mono">{m.key}</code>{' '}
                  <span className="cv-help">{t(`changes.checks.moved.${m.change === 'new' || m.change === 'lost' ? m.change : 'changed'}`)}</span>
                </td>
                <td className="cv-mono">{m.change === 'new' ? '—' : m.columns.length ? m.columns.map((c) => `${c.column}: ${c.before}`).join('\n') : t('changes.checks.present')}</td>
                <td className="cv-mono">{m.change === 'lost' ? '—' : m.columns.length ? m.columns.map((c) => `${c.column}: ${c.after}`).join('\n') : t('changes.checks.present')}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {row.compared === 'text' && (
        <details className="cv-change-readback">
          <summary>{t('changes.checks.showReplies')}</summary>
          <pre className="cv-mono cv-ai-result">{`${t('changes.checks.colBefore')}\n${row.before?.output ?? ''}\n\n${t('changes.checks.colAfter')}\n${row.after?.output ?? ''}`}</pre>
        </details>
      )}
    </li>
  );
}

/**
 * A held device: the push left it changed and its checks did not let
 * Corelens confirm it. Corelens raised a rollback, and on a device waiting
 * on its own timer a keep beside it; each is a proposal of its own, and
 * this is where they are decided. Nothing is chosen for the engineer; a
 * keep needs the device's name typed, and so does a rollback that restores
 * a whole configuration. Rust checks both again.
 */
export function HeldChoice({ target, rollback, keep, now }: { target: ChangeTarget; rollback: Change | null; keep: Change | null; now: number }) {
  const [choice, setChoice] = useState<'rollback' | 'keep' | null>(null);
  const [typed, setTyped] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const chosen = choice === 'rollback' ? rollback : choice === 'keep' ? keep : null;
  const chosenTarget = chosen?.targets[0];
  const typeIt = chosen && chosenTarget ? needsTypedNameIn(chosen, chosenTarget) : false;
  const ready = !!chosen && !!chosenTarget && (!typeIt || typed.trim() === chosenTarget.device);
  const open = [rollback, keep].filter((c): c is Change => !!c);

  const run = async (what: () => Promise<unknown>) => {
    setBusy(true);
    setProblem(null);
    try {
      await what();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const approve = () =>
    run(async () => {
      if (!chosen || !chosenTarget) return;
      await ipc.changeDecide(chosen.id, [chosenTarget.seq], [typeIt ? typed.trim() : ''], null);
    });
  const denyAll = () => run(async () => {
    for (const c of open) await ipc.changeDecide(c.id, [], [], t('changes.deniedNote'));
  });

  return (
    <div className="cv-change-held" role="group" aria-label={t('changes.held.title', { device: target.device })} data-region="change-held" data-device={target.device}>
      <p className="cv-change-held-title">
        <ChromeIcon name="alert" /> {t('changes.held.title', { device: target.device })}
      </p>
      {target.confirmByMs != null ? (
        <p className="cv-change-clock" data-hint="held-timer">
          {t('changes.held.timer', { time: at(target.confirmByMs), left: clock(target.confirmByMs - now) })}
        </p>
      ) : (
        <p className="cv-help" data-hint="held-no-timer">{t('changes.held.noTimer')}</p>
      )}
      {rollback && (
        <label className="cv-change-held-option" data-option="rollback" data-change={rollback.id}>
          <input type="radio" name={`held-${target.device}-${target.seq}`} data-field="held-choice" value="rollback" checked={choice === 'rollback'} disabled={busy} onChange={() => { setChoice('rollback'); setTyped(''); }} />
          <span>
            <strong>{t('changes.held.rollBackNow')}</strong>
            {rollback.targets[0]?.mechanism && <> — {t(`changes.mechanismName.${rollback.targets[0].mechanism}`)}</>}
            <span className="cv-help" data-hint="held-deadline"> {t('changes.held.decideBy', { time: at(rollback.deadlineMs), left: clock(rollback.deadlineMs - now) })}</span>
            {(rollback.targets[0]?.alsoUndoes?.length ?? 0) > 0 && <span className="cv-help"> {t('changes.held.alsoUndoes', { count: rollback.targets[0]?.alsoUndoes?.length ?? 0 })}</span>}
          </span>
        </label>
      )}
      {keep && (
        <label className="cv-change-held-option" data-option="keep" data-change={keep.id}>
          <input type="radio" name={`held-${target.device}-${target.seq}`} data-field="held-choice" value="keep" checked={choice === 'keep'} disabled={busy} onChange={() => { setChoice('keep'); setTyped(''); }} />
          <span>
            <strong>{t('changes.held.keep')}</strong>
            <span className="cv-help" data-hint="held-keep-until"> {t('changes.held.keepUntil', { time: at(keep.deadlineMs), left: clock(keep.deadlineMs - now) })}</span>
            {keep.targets[0] && <span className="cv-help"> {keep.targets[0].assessment.summary}</span>}
          </span>
        </label>
      )}
      {chosen && chosenTarget && typeIt && (
        <label className="cv-field">
          <span>{choice === 'keep' ? t('changes.keepTitle') : t('changes.highTitle')}</span>
          <span>{t('changes.typeName', { device: chosenTarget.device })}</span>
          <input className="cv-input" data-field="held-typed" value={typed} autoComplete="off" spellCheck={false} onChange={(e) => setTyped(e.target.value)} placeholder={chosenTarget.device} />
        </label>
      )}
      {choice === 'rollback' && rollback && chosenTarget && (
        <div className="cv-change-plan" data-region="held-rollback-lines">
          <p className="cv-help">{t('changes.held.rollbackSends')}</p>
          <pre className="cv-mono cv-change-commands">{chosenTarget.commands.join('\n')}</pre>
          {(chosenTarget.alsoUndoes?.length ?? 0) > 0 && (
            <div className="cv-change-hard" role="note" data-region="held-also-undoes">
              <p>
                <ChromeIcon name="alert" /> {t('changes.alsoUndoes')}
              </p>
              <ChangeDiff lines={chosenTarget.alsoUndoes ?? []} />
            </div>
          )}
        </div>
      )}
      {chosen && (
        <p className="cv-help">
          {t('changes.held.details', { id: chosen.id })}
        </p>
      )}
      {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
      <div className="cv-row">
        <button type="button" className="cv-btn is-danger" data-action="held-deny" disabled={busy} onClick={() => void denyAll()}>
          {open.length > 1 ? t('changes.held.denyBoth') : t('changes.deny')}
        </button>
        <button type="button" className="cv-btn cv-btn-primary" data-action="held-approve" disabled={busy || !ready} onClick={() => void approve()}>
          {choice === 'keep' ? t('changes.held.approveKeep') : choice === 'rollback' ? t('changes.held.approveRollback') : t('changes.approve')}
        </button>
      </div>
      {!chosen && <p className="cv-help">{t('changes.held.chooseOne')}</p>}
    </div>
  );
}
