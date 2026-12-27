import { useEffect, useMemo, useState } from 'react';

import { t } from '../i18n';
import { approvable, decision, extrasMissing, heldProposals, initiallyTicked, isHeld, missing, nextInReview, nextToOpen, secondsLeft, standsInFor } from '../lib/changes';
import { ipc, type Change } from '../lib/ipc';
import { saveExport, slug } from '../lib/exports';
import { ChangeRequestFields, ChangeRequestShown, requestTouched, startingRequest } from './ChangeRequest';
import { useStore } from '../state/store';
import { TargetCard } from './ChangeTarget';
import { ApproverField } from './AdminPolicy';
import { ShowInFolder } from './ShowInFolder';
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
 * change through its push and verification, its heading saying what was
 * decided, until it is closed; closing a fix plan's step goes on to the
 * plan's next step still waiting.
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
  const order = useStore((s) => s.planOrder);
  const openApproval = useStore((s) => s.openApproval);
  const [shown, setShown] = useState<string | null>(null);
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(() => new Set());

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
    // eslint-disable-next-line react-hooks/set-state-in-effect -- local state follows a prop or store value and is reset when it changes
    if (asked) setShown(asked);
    else if (!shown && toOpen) setShown(toOpen);
  }, [asked, toOpen, shown]);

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
    // Reviewing a fix plan goes on to its first step still waiting, in the
    // plan's order.
    const next = change.source === 'diagnose' && change.status !== 'pending' ? nextInReview(changes, order, change.id) : null;
    setShown(next?.id ?? null);
    openApproval(next?.id ?? null);
  };
  const open = (id: string) => {
    setShown(id);
    openApproval(id);
  };
  return <Dialog key={change.id} change={change} changes={changes} byItself={byItself} onClose={close} onOpen={open} />;
}

function Dialog({ change, changes, byItself, onClose, onOpen }: { change: Change; changes: Record<string, Change>; byItself: boolean; onClose: () => void; onOpen: (id: string) => void }) {
  // The clock a countdown is read against. It ticks here, while a change is
  // open, and not in the component above, which is there all the time: that
  // one was drawn again every second with nothing to show.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, []);
  const [ticked, setTicked] = useState<Set<number>>(() => initiallyTicked(change, byItself));
  const [typed, setTyped] = useState<Record<number, string>>({});
  // Secrets typed for the lines that wait for one: held in this dialog
  // alone, sent with the decision and cleared once it is taken.
  const [values, setValues] = useState<Record<string, string>>({});
  const [accepted, setAccepted] = useState<Set<number>>(() => new Set());
  const [problem, setProblem] = useState<string | null>(null);
  // Where the last file saved from here went: the window's own line about
  // it is behind this dialog.
  const [written, setWritten] = useState<string | null>(null);
  const exportFolder = useStore((s) => s.settings.exportFolder);
  const [busy, setBusy] = useState(false);
  const [edit, setEdit] = useState(() => startingRequest(change));
  const [approver, setApprover] = useState('');
  const projectName = useStore((s) => s.meta?.name ?? 'project');
  const pending = change.status === 'pending';
  const extras = useMemo(() => ({ values, accepted }), [values, accepted]);
  const ok = useMemo(() => approvable(change, ticked, typed, extras), [change, ticked, typed, extras]);
  const stillToType = missing(change, ticked, typed);
  const stillOwed = extrasMissing(change, ticked, extras);
  const allTicked = new Set(change.targets.map((t) => t.seq));
  const allOk = approvable(change, allTicked, typed, extras);
  const held = change.targets.map((target) => (isHeld(target.status) ? heldProposals(changes, change.id, target.seq) : { rollback: null, keep: null }));
  const stillHeld = held.some((h) => h.rollback || h.keep);
  // The question while it waits for the engineer (or a held device of it
  // does); once decided, what it is and what became of it.
  const question = change.kind === 'save' ? t('changes.titleSave') : change.kind === 'rollback' ? t('changes.titleRollback') : change.kind === 'keep' ? t('changes.titleKeep') : change.kind === 'command' ? t('changes.titleCommand') : t('changes.title');
  const title = stillHeld ? t('changes.titleHeld') : pending ? question : t('changes.titleDecided', { what: t(`changes.kind.${change.kind}`), status: t(`changes.status.${change.status}`) });

  const decide = async (approve: number[]) => {
    setBusy(true);
    setProblem(null);
    try {
      const d = decision(approve, typed, change, extras);
      const asked = approve.length > 0 && change.kind === 'change' && (requestTouched(change, edit) || change.request?.ticket || change.request?.changeType || change.request?.window) ? edit : null;
      // A second approver named goes with the request, which carries it.
      const sent = approve.length > 0 && approver.trim() ? { ...(asked ?? startingRequest(change)), approver: approver.trim() } : asked;
      await ipc.changeDecide(change.id, d.approve, d.typed, approve.length === 0 ? t('changes.deniedNote') : null, sent, d.values, d.irreversible);
      setValues({});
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
      setWritten(await saveExport(`${slug(projectName)}-change-record-${change.id}.${format}`, bytes, format === 'json' ? 'application/json' : 'application/pdf', exportFolder));
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };
  const recordable = change.kind === 'change' && !['pending', 'timedOut', 'withdrawn'].includes(change.status);
  // A proposal as a document to carry out by hand: nothing is sent, and the
  // ledger records the download.
  const downloadProposal = async () => {
    setBusy(true);
    setProblem(null);
    try {
      const bytes = await ipc.proposalDownload(change.id, 'md');
      setWritten(await saveExport(`${slug(projectName)}-proposal-${change.id}.md`, bytes, 'text/markdown', exportFolder));
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const toggle = (seq: number, on: boolean) => {
    const next = new Set(ticked);
    if (on) next.add(seq);
    else next.delete(seq);
    setTicked(next);
  };

  return (
    <div className="cv-modal-backdrop" role="presentation">
      <div ref={keepKeyboardIn} className="cv-modal cv-change-dialog" role="dialog" aria-modal="true" aria-label={title} data-region="change-approval" data-change={change.id} data-status={change.status} data-held={stillHeld ? 'true' : undefined}>
        <div className="cv-change-head">
          <h2 data-hint="change-title">{title}</h2>
          {pending && (
            <span className="cv-change-clock" data-hint="change-deadline">
              {t('changes.deadline', { seconds: secondsLeft(change, now) })}
            </span>
          )}
        </div>
        <p className="cv-change-reason" data-field="change-reason">
          <strong>{t('changes.reason')}</strong> {change.reason}
        </p>
        <p className="cv-help" data-hint="change-from">{t(change.kind === 'command' ? 'changes.fromCommand' : 'changes.from', { proposer: change.proposer, id: change.id })}</p>
        {change.parent && (
          <p className="cv-help" data-hint="change-about">
            {t('changes.about', { id: change.parent.id, device: change.parent.seq + 1 })}
          </p>
        )}
        {!pending && <p className={`cv-change-status is-${change.status}`} data-hint="change-status">{t(`changes.status.${change.status}`)}{change.note ? ` — ${change.note}` : ''}</p>}
        {change.kind !== 'command' && change.targets.some((tg) => tg.safetyNet?.verifiedAgainstHardware !== true) && <p className="cv-help cv-change-sim">{t('changes.simulatorOnly')}</p>}
        {pending && change.kind === 'change' ? <ChangeRequestFields change={change} edit={edit} onEdit={setEdit} /> : <ChangeRequestShown change={change} />}
        {pending && <ApproverField value={approver} onChange={setApprover} />}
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
              values={values}
              onValue={(key, v) => setValues({ ...values, [key]: v })}
              accepted={accepted.has(target.seq)}
              onAccept={(on) => {
                const next = new Set(accepted);
                if (on) next.add(target.seq);
                else next.delete(target.seq);
                setAccepted(next);
              }}
              onPlanRollback={() => void onDevice(target.seq, ipc.changePlanRollback)}
              onReadBack={() => void onDevice(target.seq, ipc.changeReadBack)}
            />
          ))}
        </div>
        {problem && <p className="cv-help cv-update-problem" role="alert">{problem}</p>}
        {written && !problem && <p className="cv-help" role="status" data-hint="change-saved">{t('changes.saved', { path: written })} <ShowInFolder path={written} /></p>}
        {pending && stillToType.length > 0 && <p className="cv-help cv-change-type-hint">{t('changes.typeToApprove', { devices: stillToType.join(', ') })}</p>}
        {pending && stillOwed.length > 0 && (
          <p className="cv-help cv-change-type-hint" data-hint="change-extras-owed">
            {t('changes.extrasToApprove', { devices: stillOwed.join(', ') })}
          </p>
        )}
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
              {change.kind === 'change' && (
                <button type="button" className="cv-btn" data-action="change-download-proposal" disabled={busy} title={t('changes.downloadHint')} onClick={() => void downloadProposal()}>
                  {t('changes.downloadProposal')}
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
              <button type="button" className="cv-btn" data-action="change-close" data-escape ref={focusWithoutScrolling} onClick={onClose}>
                {stillHeld ? t('changes.held.decideLater') : t('changes.close')}
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
