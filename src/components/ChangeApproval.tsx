import { useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { approvable, canPlanRollback, canReadBack, decision, heldProposals, initiallyTicked, isHeld, missing, nextPending, nextToOpen, secondsLeft, standsInFor, tone, typedReason } from '../lib/changes';
import { ipc, type Change, type ChangeRollbackMechanism, type ChangeTarget } from '../lib/ipc';
import { saveExport, slug } from '../lib/exports';
import { ChangeRequestFields, ChangeRequestShown, requestTouched, startingRequest } from './ChangeRequest';
import { useStore } from '../state/store';
import { BlastRadius } from './BlastRadius';
import { ChangeChecks, ChangeDiff, HeldChoice } from './ChangeChecks';
import { ChromeIcon } from './chromeIcons';
import { ConfirmTimer } from './ConfirmTimer';
import { WhatUndoes } from './WhatUndoes';
import { keepKeyboardIn } from '../lib/keptKeyboard';

/**
 * Where a proposed configuration change is decided — the only place.
 *
 * A proposal from an MCP client or the chat arrives on `corelens://change`
 * and opens this dialog: per device the exact commands, the predicted
 * diff against its running configuration, the risk, and the rollback the
 * platform offers. A high-risk device needs its name typed. Approve per
 * device or all at once with the whole list in view; Deny, or let the
 * clock run out, and nothing is sent. Once decided, the dialog follows the
 * change through its push and verification.
 *
 * A rollback and a keep are proposals of their own, shown here like any
 * other: a rollback names its one mechanism and what else it would undo,
 * a keep always needs the device's name typed. Nothing is ticked for the
 * engineer on either, nor on any proposal that opened the dialog by
 * itself. A rollback that restores a whole configuration also says what
 * the device is asked first, its own preview of the restore, and once
 * read, what that showed. Plan rollback on a device asks Rust for a
 * rollback proposal and opens it; it reads and changes nothing on the
 * device.
 *
 * Each device shows its check plan before approval and, after the push,
 * its checks before and after, the regressions first. A change Corelens
 * held, because its checks did not let it confirm, opens the dialog by
 * itself as a proposal does: the rollback and keep Corelens raised about
 * it are offered on the held device, with nothing chosen, beside its
 * checks and the device's own timer. Put away to decide later, it does not
 * open again until something new is proposed about it.
 */
/**
 * Close takes the focus when it is drawn, so that the keyboard is on it
 * once a change is decided and not on whatever comes first in the dialog,
 * without the dialog scrolling down to it: a record opened to be read
 * opens at its top. Kept here, outside the component, so that it is the
 * same function at every draw and is called once, when the button appears.
 */
const focusWithoutScrolling = (button: HTMLButtonElement | null) => {
  button?.focus({ preventScroll: true });
};

export function ChangeApproval() {
  const changes = useStore((s) => s.aiChanges);
  const apply = useStore((s) => s.applyAiChange);
  const asked = useStore((s) => s.approvalOpen);
  const openApproval = useStore((s) => s.openApproval);
  const [shown, setShown] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(() => new Set());
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    // Removed even when it arrives after cleanup (React mounts twice in
    // development), so no change is reported twice.
    let stop: (() => void) | undefined;
    let gone = false;
    void ipc.changeList(50).then((all) => all.forEach(apply)).catch(() => undefined);
    void ipc.onChange((c) => apply(c)).then((s) => {
      if (gone) s();
      else stop = s;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, [apply]);

  // A new proposal, or a change held after its push, takes the dialog
  // unless one is already being looked at.
  const toOpen = nextToOpen(changes, dismissed);
  useEffect(() => {
    if (asked) setShown(asked);
    else if (!shown && toOpen) setShown(toOpen);
  }, [asked, toOpen, shown]);

  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, []);

  const change = shown ? changes[shown] : undefined;
  if (!change) return null;
  // Opened by the engineer (a fix plan's review, a rollback asked for), or
  // by itself on a proposal that arrived.
  const byItself = asked !== change.id;
  const close = () => {
    // A held change put away is decided later, from the change record or
    // by the clock: the proposals it shows do not take the dialog again.
    const later = standsInFor(changes, change);
    if (later.length > 0) setDismissed(new Set([...dismissed, ...later]));
    // Reviewing a fix plan goes on to its next step still waiting.
    const next = change.source === 'diagnose' && change.status !== 'pending' ? nextPending(changes, true) : null;
    setShown(next?.id ?? null);
    openApproval(next?.id ?? null);
  };
  const open = (id: string) => {
    setShown(id);
    openApproval(id);
  };
  return <Dialog key={change.id} change={change} changes={changes} now={now} byItself={byItself} onClose={close} onOpen={open} />;
}

function Dialog({ change, changes, now, byItself, onClose, onOpen }: { change: Change; changes: Record<string, Change>; now: number; byItself: boolean; onClose: () => void; onOpen: (id: string) => void }) {
  const [ticked, setTicked] = useState<Set<number>>(() => initiallyTicked(change, byItself));
  const [typed, setTyped] = useState<Record<number, string>>({});
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [edit, setEdit] = useState(() => startingRequest(change));
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const pending = change.status === 'pending';
  const ok = useMemo(() => approvable(change, ticked, typed), [change, ticked, typed]);
  const stillToType = missing(change, ticked, typed);
  const allTicked = new Set(change.targets.map((t) => t.seq));
  const allOk = approvable(change, allTicked, typed);
  const held = change.targets.map((target) => (isHeld(target.status) ? heldProposals(changes, change.id, target.seq) : { rollback: null, keep: null }));
  const stillHeld = held.some((h) => h.rollback || h.keep);

  const decide = async (approve: number[]) => {
    setBusy(true);
    setProblem(null);
    try {
      const d = decision(approve, typed);
      const asked = approve.length > 0 && change.kind === 'change' && (requestTouched(change, edit) || change.request?.ticket || change.request?.changeType || change.request?.window) ? edit : null;
      await ipc.changeDecide(change.id, d.approve, d.typed, approve.length === 0 ? t('changes.deniedNote') : null, asked);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const onDevice = async (seq: number, act: (id: string, seq: number) => Promise<Change>) => {
    setBusy(true);
    setProblem(null);
    try {
      const got = await act(change.id, seq);
      useStore.getState().applyAiChange(got);
      // Plan rollback gives back the rollback it proposed, which is opened.
      if (got.id !== change.id) onOpen(got.id);
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const exportRecord = async (format: 'json' | 'pdf') => {
    setBusy(true);
    setProblem(null);
    try {
      const bytes = await ipc.changeRecordExport(change.id, format);
      await saveExport(`${slug(projectName)}-change-record-${change.id}.${format}`, bytes, format === 'json' ? 'application/json' : 'application/pdf');
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const recordable = change.kind === 'change' && !['pending', 'timedOut', 'withdrawn'].includes(change.status);

  const toggle = (seq: number, on: boolean) => {
    const next = new Set(ticked);
    if (on) next.add(seq);
    else next.delete(seq);
    setTicked(next);
  };

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog" role="dialog" aria-modal="true" aria-label={t('changes.title')} data-region="change-approval" data-change={change.id} data-status={change.status} data-held={stillHeld ? 'true' : undefined}>
        <div className="cv-change-head">
          <h2>{stillHeld ? t('changes.titleHeld') : change.kind === 'save' ? t('changes.titleSave') : change.kind === 'rollback' ? t('changes.titleRollback') : change.kind === 'keep' ? t('changes.titleKeep') : t('changes.title')}</h2>
          {pending && (
            <span className="cv-change-clock" data-hint="change-deadline">
              {t('changes.deadline', { seconds: secondsLeft(change, now) })}
            </span>
          )}
        </div>
        <p className="cv-change-reason" data-field="change-reason">
          <strong>{t('changes.reason')}</strong> {change.reason}
        </p>
        <p className="cv-help" data-hint="change-from">{t('changes.from', { proposer: change.proposer, id: change.id })}</p>
        {change.parent && (
          <p className="cv-help" data-hint="change-about">
            {t('changes.about', { id: change.parent.id, device: change.parent.seq + 1 })}
          </p>
        )}
        {!pending && <p className={`cv-change-status is-${change.status}`} data-hint="change-status">{t(`changes.status.${change.status}`)}{change.note ? ` — ${change.note}` : ''}</p>}
        {change.targets.some((tg) => tg.safetyNet?.verifiedAgainstHardware !== true) && <p className="cv-help cv-change-sim">{t('changes.simulatorOnly')}</p>}
        {pending && change.kind === 'change' ? <ChangeRequestFields change={change} edit={edit} onEdit={setEdit} /> : <ChangeRequestShown change={change} />}
        <div className="cv-change-targets">
          {change.targets.map((target, i) => (
            <TargetCard
              key={target.seq}
              change={change}
              target={target}
              held={held[i] ?? { rollback: null, keep: null }}
              now={now}
              pending={pending}
              ticked={ticked.has(target.seq)}
              typed={typed[target.seq] ?? ''}
              busy={busy}
              onTick={(on) => toggle(target.seq, on)}
              onType={(v) => setTyped({ ...typed, [target.seq]: v })}
              onPlanRollback={() => void onDevice(target.seq, ipc.changePlanRollback)}
              onReadBack={() => void onDevice(target.seq, ipc.changeReadBack)}
            />
          ))}
        </div>
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        {pending && stillToType.length > 0 && <p className="cv-help cv-change-type-hint">{t('changes.typeToApprove', { devices: stillToType.join(', ') })}</p>}
        <div className="cv-modal-actions">
          {pending ? (
            <>
              <button type="button" className="cv-btn is-danger" data-action="change-deny" disabled={busy} onClick={() => void decide([])}>
                {t('changes.deny')}
              </button>
              {change.targets.length > 1 && (
                <button type="button" className="cv-btn" data-action="change-approve-all" disabled={busy || allOk.length !== change.targets.length} onClick={() => void decide(allOk)}>
                  {t('changes.approveAll', { count: change.targets.length })}
                </button>
              )}
              <button type="button" className="cv-btn cv-btn-primary" data-action="change-approve" disabled={busy || ok.length === 0} onClick={() => void decide(ok)}>
                {change.targets.length > 1 ? t('changes.approveSelected', { count: ok.length }) : t('changes.approve')}
              </button>
            </>
          ) : (
            <>
              {recordable && (
                <>
                  <button type="button" className="cv-btn" data-action="change-record-json" disabled={busy} title={t('changes.record.hint')} onClick={() => void exportRecord('json')}>
                    {t('changes.record.json')}
                  </button>
                  <button type="button" className="cv-btn" data-action="change-record-pdf" disabled={busy} title={t('changes.record.hint')} onClick={() => void exportRecord('pdf')}>
                    {t('changes.record.pdf')}
                  </button>
                </>
              )}
              <button type="button" className="cv-btn" data-action="change-close" ref={focusWithoutScrolling} onClick={onClose}>
                {stillHeld ? t('changes.held.decideLater') : t('changes.close')}
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

function TargetCard({
  change,
  target,
  held,
  now,
  pending,
  ticked,
  typed,
  busy,
  onTick,
  onType,
  onPlanRollback,
  onReadBack,
}: {
  change: Change;
  target: ChangeTarget;
  held: { rollback: Change | null; keep: Change | null };
  now: number;
  pending: boolean;
  ticked: boolean;
  typed: string;
  busy: boolean;
  onTick: (on: boolean) => void;
  onType: (v: string) => void;
  onPlanRollback: () => void;
  onReadBack: () => void;
}) {
  const why = typedReason(target, change);
  return (
    <section className={`cv-change-target is-${target.assessment.class}`} data-device={target.device} data-target-status={target.status}>
      <div className="cv-change-target-head">
        {pending ? (
          <label className="cv-check">
            <input type="checkbox" data-field="change-tick" checked={ticked} onChange={(e) => onTick(e.target.checked)} />
            <strong>{target.device}</strong>
          </label>
        ) : (
          <strong>{target.device}</strong>
        )}
        <span className="cv-help">
          {target.address} · {target.platformName}
        </span>
        <span className={`cv-change-risk is-${target.assessment.class}`} data-hint="change-risk">
          {t(`changes.risk.${target.assessment.class}`)}
        </span>
        {!pending && <span className={`cv-change-tstatus is-${tone(target.status)}`}>{t(`changes.target.${target.status}`)}</span>}
      </div>
      <p className="cv-help">{target.assessment.summary}</p>
      {why && (
        <div className="cv-change-hard" role="note" data-region={why === 'cutsOff' ? 'change-hard-block' : 'change-high-risk'}>
          <p>
            <ChromeIcon name="alert" /> {why === 'cutsOff' ? t('changes.hardTitle') : why === 'keeps' ? t('changes.keepTitle') : t('changes.highTitle')}
          </p>
          {why === 'cutsOff' && (
            <ul>
              {target.assessment.hardBlocks.map((h, i) => (
                <li key={i}>
                  <code>{h.command}</code> — {h.risk}
                </li>
              ))}
            </ul>
          )}
          {pending && (
            <label className="cv-field">
              <span>{t('changes.typeName', { device: target.device })}</span>
              <input className="cv-input" data-field="change-typed" value={typed} autoComplete="off" spellCheck={false} onChange={(e) => onType(e.target.value)} placeholder={target.device} />
            </label>
          )}
        </div>
      )}
      <BlastRadius target={target} />
      {target.mechanism && <Mechanism mechanism={target.mechanism} failed={target.failedMechanisms ?? []} />}
      {target.preview && <Preview command={target.preview} target={target} />}
      {(target.alsoUndoes?.length ?? 0) > 0 && (
        <div className="cv-change-hard" role="note" data-region="change-also-undoes">
          <p>
            <ChromeIcon name="alert" /> {t('changes.alsoUndoes')}
          </p>
          <ChangeDiff lines={target.alsoUndoes ?? []} />
        </div>
      )}
      <h3>{t('changes.commands')}</h3>
      <pre className="cv-mono cv-change-commands" data-field="change-commands">{target.commands.join('\n')}</pre>
      {target.touchesSecret && (
        <p className="cv-help cv-change-sim" data-hint="change-touches-secret">
          {t('changes.touchesSecret', { mark: '<removed-by-corelens>' })}
        </p>
      )}
      <h3>{target.actual.length ? t('changes.actualDiff') : target.predictedIsModel ? t('changes.predictedDiff') : t('changes.asTyped')}</h3>
      <ChangeDiff lines={target.actual.length ? target.actual : target.predicted} />
      {target.verifyCommands.length > 0 && (
        <>
          <h3>{t('changes.verifyWith')}</h3>
          <ul className="cv-change-verify" data-region="change-verify">
            {target.verifyCommands.map((command, i) => {
              const rating = target.verifyRatings[i];
              return (
                <li key={i}>
                  <code className="cv-mono">{command}</code>
                  {rating && (
                    <span className={`cv-change-rating is-${rating}`} data-hint="verify-rating" title={t(`changes.ratingHint.${rating}`)}>
                      {t(`changes.rating.${rating}`)}
                    </span>
                  )}
                </li>
              );
            })}
          </ul>
          <p className="cv-help">{t('changes.verifyAfter')}</p>
        </>
      )}
      <WhatUndoes target={target} />
      {!(held.rollback || held.keep) && <ConfirmTimer target={target} now={now} />}
      {target.message && <p className={`cv-change-message is-${tone(target.status)}`} data-hint="change-message">{target.message}</p>}
      {(held.rollback || held.keep) && <HeldChoice target={target} rollback={held.rollback} keep={held.keep} now={now} />}
      <ChangeChecks target={target} />
      {target.verification.length > 0 && (
        <ul className="cv-change-checks">
          {target.verification.map((v, i) => (
            <li key={i} className={v.ok ? 'is-ok' : 'is-bad'}>
              <details>
                <summary>
                  <ChromeIcon name={v.ok ? 'check' : 'x'} /> <code>{v.command}</code>
                </summary>
                <pre className="cv-mono cv-ai-result">{v.output}</pre>
              </details>
            </li>
          ))}
        </ul>
      )}
      {(target.readBack?.length ?? 0) > 0 && (
        <details className="cv-change-readback" data-region="change-read-back">
          <summary>{t('changes.readBackLog', { count: target.readBack?.length ?? 0 })}</summary>
          {target.readBack?.map((e, i) => (
            <pre key={i} className="cv-mono cv-ai-result">
              {`> ${e.command}\n${e.output}`}
            </pre>
          ))}
        </details>
      )}
      {canReadBack(target.status) && (
        <button type="button" className="cv-btn" data-action="change-read-back" disabled={busy} title={t('changes.readBackHint')} onClick={onReadBack}>
          {t('changes.readBack')}
        </button>
      )}
      {canPlanRollback(target.status, change.kind) && !held.rollback && (
        <button type="button" className="cv-btn is-danger" data-action="change-plan-rollback" disabled={busy} title={t('changes.planRollbackHint')} onClick={onPlanRollback}>
          {t('changes.planRollback')}
        </button>
      )}
    </section>
  );
}

function Mechanism({ mechanism, failed }: { mechanism: ChangeRollbackMechanism; failed: ChangeRollbackMechanism[] }) {
  return (
    <>
      <p className="cv-help" data-hint="change-mechanism" data-mechanism={mechanism}>
        <strong>{t('changes.mechanism')}</strong> {t(`changes.mechanismName.${mechanism}`)}
      </p>
      {failed.length > 0 && <p className="cv-help">{t('changes.failedBefore', { mechanisms: failed.map((m) => t(`changes.mechanismName.${m}`)).join('; ') })}</p>}
    </>
  );
}

/** What a whole-configuration restore asks the device first, and once
 *  that was read, the device's reply as the record keeps it. */
function Preview({ command, target }: { command: string; target: ChangeTarget }) {
  const reply = target.rollback.find((e) => e.command === command);
  return (
    <>
      <p className="cv-help" data-hint="change-preview">
        <strong>{t('changes.preview')}</strong> <code className="cv-mono">{command}</code> {t('changes.previewHint')}
      </p>
      {reply && (
        <details className="cv-change-readback" data-region="change-preview-reply">
          <summary>{t('changes.previewReply')}</summary>
          <pre className="cv-mono cv-ai-result">{reply.output}</pre>
        </details>
      )}
    </>
  );
}
