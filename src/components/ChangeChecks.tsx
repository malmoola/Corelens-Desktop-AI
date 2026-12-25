import { timesNow } from './useTimes';
import { useState } from 'react';

import { t } from '../i18n';
import { checkRowsInOrder, needsTypedNameIn } from '../lib/changes';
import { placeText } from '../lib/devicePort';
import { clock } from '../lib/investigations';
import { ipc, type Change, type ChangeCheckPlan, type ChangeCheckRow, type ChangeChecks as Checks, type ChangeDiffLine, type ChangeReading, type ChangeTarget } from '../lib/ipc';
import { ChromeIcon } from './chromeIcons';
import { ConfirmTimer } from './ConfirmTimer';
import { ApproverField } from './AdminPolicy';
import { startingRequest } from './ChangeRequest';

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

/** A time of day to the second, written the way the Times setting says.
 *  The setting is the application's, changed only on the start screen, so
 *  it is read when the dialog is drawn. */
function at(ms: number): string {
  return timesNow().clock(ms);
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
      {plan.gates.from === 'run' && <p className="cv-help" data-hint="check-plan-gates" data-run={plan.gates.run}>{t('changes.checks.gatesFromRun', { when: timesNow().when(plan.gates.finishedMs, false) })}</p>}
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
        {t('changes.checks.cite', { device: row.device, address: placeText(row.address, row.port), command: row.command, before: readAt(row.before), after: readAt(row.after) })}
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
                  <span className="cv-help">{t(`changes.checks.moved.${m.change === 'new' || m.change === 'lost' || m.change === 'absent' || m.change === 'unprinted' ? m.change : 'changed'}`)}</span>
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
  const [approver, setApprover] = useState('');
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
      const named = approver.trim() ? { ...startingRequest(chosen), approver: approver.trim() } : null;
      await ipc.changeDecide(chosen.id, [chosenTarget.seq], [typeIt ? typed.trim() : ''], null, named);
    });
  const denyAll = () => run(async () => {
    for (const c of open) await ipc.changeDecide(c.id, [], [], t('changes.deniedNote'));
  });

  return (
    <div className="cv-change-held" role="group" aria-label={t('changes.held.title', { device: target.device })} data-region="change-held" data-device={target.device}>
      <p className="cv-change-held-title">
        <ChromeIcon name="alert" /> {t('changes.held.title', { device: target.device })}
      </p>
      {target.confirmByMs != null ? <ConfirmTimer target={target} keep={keep} now={now} /> : <p className="cv-help" data-hint="held-no-timer">{keep ? t('changes.held.noTimerKeep') : t('changes.held.noTimer')}</p>}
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
      {chosen && <ApproverField value={approver} onChange={setApprover} />}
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
