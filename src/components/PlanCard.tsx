import { useEffect, useState } from 'react';

import { t } from '../i18n';
import { confirmInApp } from '../lib/ask';
import { ipc, type Plan, type PlanStep } from '../lib/ipc';
import { keepKeyboardIn } from '../lib/keptKeyboard';
import { namesToType, partsOf, planReport, remindsToCloseAccess, secretLabel } from '../lib/plan';
import { saveExport } from '../lib/exports';
import { useStore } from '../state/store';
import { ApproverField } from './AdminPolicy';
import { ShowInFolder } from './ShowInFolder';

const PAUSE_KEPT = 'corelens.plan.pause';
const pauseKept = () => {
  try {
    return localStorage.getItem(PAUSE_KEPT) !== 'no';
  } catch {
    return true;
  }
};

/** What a plan is worth opening for by itself: its approval, the review of
 *  a part, and a step that failed. */
const CALLS = ['pending', 'review', 'stopped', 'repair'];

/**
 * The card of a plan: a whole job over several devices, approved once.
 *
 * It shows every step in the parts the job is run in, with the exact lines,
 * what is checked and expected, the way back and where in the engineer's
 * document it comes from. The engineer types the secrets, the names of the
 * devices a line could cut off, and says whether each part waits for a
 * review. Then it follows the run, and offers to stop it, to go on after a
 * part, and to take what was done back.
 */
export function PlanCard() {
  const [plans, setPlans] = useState<Record<string, Plan>>({});
  const [shown, setShown] = useState<string | null>(null);
  // Put away at the state it was in then; a later state opens it again.
  const [dismissed, setDismissed] = useState<Record<string, string>>({});
  const asked = useStore((s) => s.planOpen);

  useEffect(() => {
    let stop: (() => void) | undefined;
    let gone = false;
    const apply = (p: Plan) => setPlans((all) => ({ ...all, [p.id]: p }));
    void ipc.planList(20).then((all) => all.forEach(apply)).catch(() => undefined);
    void ipc.onPlan(apply).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, []);

  const toOpen = Object.values(plans)
    .filter((p) => CALLS.includes(p.status) && dismissed[p.id] !== p.status)
    .sort((a, b) => b.createdMs - a.createdMs)[0]?.id ?? null;
  useEffect(() => {
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a store value and is reset when it changes
    if (asked) setShown(asked);
    else if (!shown && toOpen) setShown(toOpen);
  }, [asked, toOpen, shown]);

  const plan = shown ? plans[shown] : undefined;
  if (!plan) return null;
  const close = () => {
    setDismissed({ ...dismissed, [plan.id]: plan.status });
    setShown(null);
    if (asked) useStore.setState({ planOpen: null });
  };
  return <Dialog key={plan.id} plan={plan} onClose={close} onUpdate={(p) => setPlans((all) => ({ ...all, [p.id]: p }))} />;
}

function Lines({ title, lines, field }: { title: string; lines: string[]; field: string }) {
  if (lines.length === 0) return null;
  return (
    <div data-field={field}>
      <span className="cv-help">{title}</span>
      <pre className="cv-mono">{lines.join('\n')}</pre>
    </div>
  );
}

function StepView({ step, n, open }: { step: PlanStep; n: number; open: boolean }) {
  return (
    <li data-step={n} data-status={step.status} className={`cv-plan-step is-${step.status}`}>
      <details open={open}>
        <summary>
          <strong>{t('plan.step', { n, device: step.target, title: step.title })}</strong>{' '}
          <span className="cv-chip">{t(`plan.kind.${step.kind}`)}</span>{' '}
          <span className="cv-chip" data-field="plan-step-status">{t(`plan.stepStatus.${step.status}`)}</span>
          {step.repair && <span className="cv-chip">{t('plan.repair')}</span>}
        </summary>
        <Lines title={t('plan.lines')} lines={step.commands} field="plan-lines" />
        {step.warnings.map((w, i) => (
          <p key={i} className="cv-help cv-update-problem" data-hint="plan-warning">{t('plan.warning', { command: w.command, risk: w.risk })}</p>
        ))}
        {step.transport === 'ssh' && <p className="cv-help" data-field="plan-transport">{t('plan.transport.ssh', { device: step.target, port: step.sshPort ?? 22 })}</p>}
        {(step.transport === 'https' || step.transport === 'http') && <p className={step.transport === 'http' ? 'cv-help cv-update-problem' : 'cv-help'} data-field="plan-transport">{t(`plan.transport.${step.transport}`, { device: step.target })}</p>}
        <Lines title={t('plan.check')} lines={step.check} field="plan-check" />
        {step.expect.length > 0 && <p className="cv-help">{t('plan.expect', { texts: step.expect.join(' · ') })}</p>}
        {step.kind === 'windows' && (step.undo.length > 0
          ? <Lines title={t('plan.undo')} lines={step.undo} field="plan-undo" />
          : <p className="cv-help">{t('plan.noUndo', { why: step.undo_note })}</p>)}
        {step.kind === 'config' && <p className="cv-help">{t('plan.undoChange')}</p>}
        {step.kind === 'certificate' && <p className="cv-help">{t('plan.undoCertificate')}</p>}
        {step.kind === 'command' && <p className="cv-help">{t('plan.undoCommand')}</p>}
        {step.login && <p className="cv-help" data-field="plan-login">{t('plan.login', { name: step.login })}</p>}
        {step.save_as && <p className="cv-help" data-field="plan-save-as">{t('plan.saveAs', { name: step.save_as })}</p>}
        <p className="cv-help">{t('plan.source', { source: step.source })}</p>
        {step.message && <p className={step.status === 'failed' || step.status === 'undoFailed' ? 'cv-help cv-update-problem' : 'cv-help'} data-field="plan-message">{step.message}</p>}
        {step.before && <details><summary>{t('plan.before')}</summary><pre className="cv-mono">{step.before}</pre></details>}
        {step.output && <details><summary>{t('plan.output')}</summary><pre className="cv-mono">{step.output}</pre></details>}
      </details>
    </li>
  );
}

function Dialog({ plan, onClose, onUpdate }: { plan: Plan; onClose: () => void; onUpdate: (p: Plan) => void }) {
  const [names, setNames] = useState<Record<string, string>>({});
  const [secrets, setSecrets] = useState<Record<string, string>>({});
  const [approver, setApprover] = useState('');
  const [pause, setPause] = useState(pauseKept);
  const [note, setNote] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [written, setWritten] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [stopping, setStopping] = useState(false);
  const exportFolder = useStore((s) => s.settings.exportFolder);

  // A repair with lines not approved before waits as the plan did.
  const repair = plan.status === 'repair';
  const pending = plan.status === 'pending' || repair;
  const toRun = repair ? plan.steps.filter((s) => s.repair && s.status === 'pending').length : plan.steps.length;
  const running = plan.status === 'running';
  const toType = namesToType(plan);
  const parts = partsOf(plan);
  const done = plan.steps.filter((s) => s.status === 'done').length;
  const ready = plan.slots.every((s) => (secrets[s.name] ?? '') !== '') && toType.every((d) => (names[d] ?? '').trim() === d);

  const act = async (what: () => Promise<Plan | void>) => {
    setBusy(true);
    setProblem(null);
    try {
      const now = await what();
      if (now) onUpdate(now);
      setSecrets({});
      setNote('');
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const decide = (approve: boolean) =>
    act(() => ipc.planDecide(plan.id, approve, toType.map((d) => names[d] ?? ''), approve ? plan.slots.map((s) => ({ name: s.name, value: secrets[s.name] ?? '' })) : [], pause && parts.length > 1, null, approver.trim() || null));
  const keepPause = (on: boolean) => {
    setPause(on);
    try {
      localStorage.setItem(PAUSE_KEPT, on ? 'yes' : 'no');
    } catch {
      // Not kept; the tick still holds for this plan.
    }
  };
  const takeBack = async () => {
    if (!(await confirmInApp(t('plan.undoAsk'), { yes: t('plan.undoYes'), no: t('ask.keep'), danger: true }))) return;
    await act(() => ipc.planUndo(plan.id));
  };
  const save = () =>
    act(async () => {
      setWritten(await saveExport(`${plan.id}.md`, planReport(plan), 'text/markdown', exportFolder));
    });
  const askRepair = () => {
    useStore.getState().askAi(null, t('plan.askRepairText', { id: plan.id }));
    onClose();
  };
  // Taken back but for a step that could not be: it can be tried again.
  const ended = ['done', 'stopped', 'interrupted', 'review'].includes(plan.status) || plan.steps.some((s) => s.status === 'undoFailed');
  const something = plan.steps.some((s) => s.sent && ['done', 'failed', 'undoFailed'].includes(s.status));

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog" role="dialog" aria-modal="true" aria-label={t('plan.title')} data-region="plan-card" data-plan={plan.id} data-status={plan.status}>
        <div className="cv-change-head"><h2>{repair ? t('plan.repairTitle') : pending ? t('plan.title') : plan.title}</h2></div>
        {pending && <p className="cv-change-reason"><strong>{plan.title}</strong></p>}
        <p className="cv-change-reason"><strong>{t('changes.reason')}</strong> {plan.reason}</p>
        <p className="cv-help">{t('apiChange.from', { proposer: plan.proposer, id: plan.id })}</p>
        <p className="cv-change-status" role="status" data-field="plan-status">
          {t(`plan.status.${plan.status}`)} {!pending && t('plan.progress', { done, total: plan.steps.length })}
        </p>
        {plan.note && <p className="cv-help" data-field="plan-note">{plan.note}</p>}
        {remindsToCloseAccess(plan) && <p className="cv-help" data-hint="plan-close-access">{t('plan.closeAccess')}</p>}
        {pending && <p className="cv-help">{t(repair ? 'plan.repairLead' : 'plan.lead')}</p>}
        {plan.constraints.length > 0 && (
          <div data-region="plan-constraints"><h3>{t('plan.constraints')}</h3><ul>{plan.constraints.map((c, i) => <li key={i}>{c}</li>)}</ul></div>
        )}

        {parts.map((part) => (
          <section key={part.no} data-part={part.no}>
            <h3>{t('plan.part', { n: part.no + 1, total: parts.length })}{part.name ? `: ${part.name}` : ''}</h3>
            <ol className="cv-plan-steps" data-region="plan-steps">
              {part.steps.map(({ step, n }) => <StepView key={n} step={step} n={n} open={(pending && (!repair || (step.repair && step.status === 'pending'))) || step.status === 'failed' || step.status === 'running'} />)}
            </ol>
          </section>
        ))}
        {plan.decisions.length > 0 && (
          <details data-region="plan-decisions" open={plan.status === 'review'}><summary>{t('plan.decisions')}</summary><ul>{plan.decisions.map((d, i) => <li key={i}>{d}</li>)}</ul></details>
        )}

        {pending && plan.slots.length > 0 && (
          <div className="cv-change-hard is-quiet" role="note" data-region="plan-secrets">
            <p><strong>{t('changes.secret.title')}</strong></p>
            <p className="cv-help">{t('plan.secretHint')}</p>
            {plan.slots.map((s) => (
              <label key={s.name} className="cv-field">
                <span>{secretLabel(s)}</span>
                <input className="cv-input" type="password" data-field="plan-secret" data-name={s.name} autoComplete="new-password" spellCheck={false}
                  value={secrets[s.name] ?? ''} onChange={(e) => setSecrets({ ...secrets, [s.name]: e.target.value })} />
              </label>
            ))}
          </div>
        )}
        {pending && toType.map((d) => (
          <label key={d} className="cv-field">
            <span>{t('plan.typeName', { name: d })}</span>
            <input type="text" className="cv-input" data-field="plan-name" data-name={d} autoComplete="off" spellCheck={false} value={names[d] ?? ''} onChange={(e) => setNames({ ...names, [d]: e.target.value })} />
          </label>
        ))}
        {pending && !repair && parts.length > 1 && (
          <label className="cv-check" title={t('plan.pauseHint')}>
            <input type="checkbox" data-field="plan-pause" checked={pause} onChange={(e) => keepPause(e.target.checked)} />
            {t('plan.pause')}
          </label>
        )}
        {pending && <ApproverField value={approver} onChange={setApprover} />}
        {plan.status === 'review' && (
          <label className="cv-field">
            <span>{t('plan.reviewNote')}</span>
            <input type="text" className="cv-input" data-field="plan-review-note" value={note} maxLength={400} onChange={(e) => setNote(e.target.value)} />
          </label>
        )}
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        {written && !problem && <p className="cv-help" role="status">{t('changes.saved', { path: written })} <ShowInFolder path={written} /></p>}

        <div className="cv-modal-actions">
          {pending && (
            <>
              <button type="button" className="cv-btn is-danger" data-action="plan-deny" disabled={busy} onClick={() => void decide(false)}>{t('changes.deny')}</button>
              <button type="button" className="cv-btn cv-btn-primary" data-action="plan-approve" disabled={busy || !ready} onClick={() => void decide(true)}>{t(repair ? 'plan.approveRepair' : 'plan.approve', { count: toRun })}</button>
            </>
          )}
          {!pending && <button type="button" className="cv-btn" data-action="plan-save" disabled={busy} onClick={() => void save()}>{t('plan.save')}</button>}
          {ended && something && <button type="button" className="cv-btn is-danger" data-action="plan-undo" disabled={busy} onClick={() => void takeBack()}>{t('plan.takeBack')}</button>}
          {(running || plan.status === 'review') && (
            <button type="button" className="cv-btn" data-action="plan-stop" disabled={busy || stopping} title={t('plan.stopHint')} onClick={() => { setStopping(running); void act(() => ipc.planStop(plan.id)); }}>
              {stopping && running ? t('plan.stopping') : t('plan.stop')}
            </button>
          )}
          {plan.status === 'review' && (
            <button type="button" className="cv-btn cv-btn-primary" data-action="plan-continue" disabled={busy} onClick={() => void act(() => ipc.planContinue(plan.id, note.trim() || null))}>{t('plan.continue')}</button>
          )}
          {plan.status === 'stopped' && plan.steps.some((s) => s.status === 'failed') && (
            <button type="button" className="cv-btn" data-action="plan-ask-repair" onClick={askRepair}>{t('plan.askRepair')}</button>
          )}
          <button type="button" className="cv-btn" data-action="plan-close" data-escape onClick={onClose}>{pending ? t('plan.later') : t('plan.close')}</button>
        </div>
      </div>
    </div>
  );
}
