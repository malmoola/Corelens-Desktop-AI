import { t } from '../i18n';
import { canPlanRollback, canReadBack, deviceStateShown, heldForComparison, slotKey, tone, typedReason } from '../lib/changes';
import { placeText } from '../lib/devicePort';
import { type Change, type ChangeRollbackMechanism, type ChangeTarget, type ChangeTrial } from '../lib/ipc';
import { BlastRadius } from './BlastRadius';
import { ChangeChecks, ChangeDiff, HeldChoice } from './ChangeChecks';
import { ChromeIcon } from './chromeIcons';
import { ConfirmTimer } from './ConfirmTimer';
import { WhatUndoes } from './WhatUndoes';

export function TargetCard({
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
  values = {},
  onValue = () => undefined,
  accepted = false,
  onAccept = () => undefined,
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
  /** Secrets typed for the lines that wait for one, by `slotKey`. */
  values?: Record<string, string>;
  onValue?: (key: string, v: string) => void;
  /** Whether the engineer ticked that this change cannot be undone by Corelens. */
  accepted?: boolean;
  onAccept?: (on: boolean) => void;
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
        <span className="cv-help" data-field="change-place">
          {placeText(target.address, target.port)} · {target.platformName}
        </span>
        <span className={`cv-change-risk is-${target.assessment.class}`} data-hint="change-risk">
          {t(`changes.risk.${target.assessment.class}`)}
        </span>
        {!pending && <span className={`cv-change-tstatus is-${tone(target.status)}`}>{heldForComparison(target) ? t('changes.target.heldForComparison') : t(`changes.target.${target.status}`)}</span>}
      </div>
      <p className="cv-help">{target.assessment.summary}</p>
      {why && (
        <div className="cv-change-hard" role="note" data-region={why === 'cutsOff' ? 'change-hard-block' : 'change-high-risk'}>
          <p>
            <ChromeIcon name="alert" /> {why === 'cutsOff' ? t('changes.hardTitle') : why === 'keeps' ? t('changes.keepTitle') : change.kind === 'command' ? t('changes.highCommand') : t('changes.highTitle')}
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
      <SecretValues target={target} pending={pending} values={values} onValue={onValue} />
      {target.undo && (
        <div className={`cv-change-hard${target.undo.automatic ? ' is-quiet' : ''}`} role="note" data-region="change-undo-plan" data-automatic={target.undo.automatic ? 'true' : 'false'}>
          <p>
            {!target.undo.automatic && <ChromeIcon name="alert" />} <strong>{target.undo.automatic ? t('changes.undoPlan.title') : t('changes.undoPlan.cannot')}</strong>
          </p>
          <p className="cv-help" data-hint="change-undo-how">
            {target.undo.how}
          </p>
          {target.undo.lines.length > 0 && (
            <pre className="cv-mono cv-change-commands" data-field="change-undo-lines">
              {target.undo.lines.join('\n')}
            </pre>
          )}
          {pending && !target.undo.automatic && (
            <label className="cv-check">
              <input type="checkbox" data-field="change-accept-irreversible" checked={accepted} onChange={(e) => onAccept(e.target.checked)} />
              <span>{t('changes.undoPlan.accept')}</span>
            </label>
          )}
        </div>
      )}
      {(target.typed?.length ?? 0) > 0 && (
        <>
          <h3>{t('changes.typed')}</h3>
          <ol className="cv-mono cv-change-typed" data-region="change-typed">
            {target.typed?.map((l, i) => (
              <li key={i} className={`is-${l.kind}`} data-kind={l.kind}>
                <span className="cv-change-typed-kind">{t(`changes.typedKind.${l.kind}`)}</span>
                <code>{l.text}</code>
              </li>
            ))}
          </ol>
          <p className="cv-help">{t('changes.typedHint')}</p>
        </>
      )}
      {target.trial && <Trial trial={target.trial} />}
      {change.kind !== 'command' && (
        <>
          <h3>{target.actual.length ? t('changes.actualDiff') : target.predictedIsModel ? t('changes.predictedDiff') : t('changes.asTyped')}</h3>
          <ChangeDiff lines={target.actual.length ? target.actual : target.predicted} />
        </>
      )}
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
      <WhatWasSent target={target} />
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
          <pre className="cv-mono cv-ai-result">{(target.readBack ?? []).map((e) => `> ${e.command}\n${e.output}`).join('\n\n')}</pre>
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

/** A password field for each line that waits for a secret the engineer
 *  types: never shown back, never kept by the page beyond the decision. */
function SecretValues({ target, pending, values, onValue }: { target: ChangeTarget; pending: boolean; values: Record<string, string>; onValue: (key: string, v: string) => void }) {
  const slots = target.secretSlots ?? [];
  if (slots.length === 0) return null;
  return (
    <div className="cv-change-hard is-quiet" role="note" data-region="change-secret-values">
      <p>
        <strong>{t('changes.secret.title')}</strong>
      </p>
      <p className="cv-help">{pending ? t('changes.secret.hint') : t('changes.secret.done')}</p>
      {pending &&
        slots.map((line) => (
          <label key={line} className="cv-field">
            <span>
              {t('changes.secret.forLine', { line: line + 1 })} <code className="cv-mono">{target.commands[line]}</code>
            </span>
            <input
              className="cv-input"
              type="password"
              data-field="change-secret-value"
              data-line={line}
              autoComplete="new-password"
              spellCheck={false}
              value={values[slotKey(target.seq, line)] ?? ''}
              onChange={(e) => onValue(slotKey(target.seq, line), e.target.value)}
            />
          </label>
        ))}
    </div>
  );
}

/** After a push that did not go as planned, or a command sent: the state the device is in,
 *  in plain words, and the lines sent with the device's own replies, as
 *  the assistant is given them. */
function WhatWasSent({ target }: { target: ChangeTarget }) {
  const status = target.status;
  const failed = deviceStateShown(status);
  if (!failed && status !== 'commandSent') return null;
  const sent = target.push.filter((e) => e.command.trim() !== '');
  return (
    <section data-region="change-sent" data-target-status={target.status}>
      {failed && (
        <p className="cv-help" data-hint="change-device-state">
          <strong>{t('changes.deviceStateLabel')}</strong> {heldForComparison(target) ? t('changes.deviceState.heldForComparison') : t(`changes.deviceState.${status}`)}
        </p>
      )}
      {sent.length > 0 && (
        <details className="cv-change-readback" open>
          <summary>{t('changes.sentLog', { count: sent.length })}</summary>
          <pre className="cv-mono cv-ai-result">{sent.map((e) => `> ${e.command}${e.output.trim() ? `\n${e.output}` : ''}`).join('\n')}</pre>
        </details>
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

/** The device's own diff of the change's lines, from its candidate
 *  configuration at proposal, or why there is none. */
function Trial({ trial }: { trial: ChangeTrial }) {
  return (
    <section data-region="change-trial">
      <h3>{t('changes.trial')}</h3>
      {trial.note ? (
        <p className="cv-help" data-hint="change-trial-not-run">
          {t('changes.trialNotRun', { why: trial.note })}
        </p>
      ) : (
        <>
          <p className="cv-help">{t('changes.trialHint', { command: trial.command })}</p>
          <pre className="cv-mono cv-change-diff" data-field="change-trial-diff">
            {trial.diff}
          </pre>
        </>
      )}
      {trial.exchanges.length > 0 && (
        <details className="cv-change-readback">
          <summary>{t('changes.trialLog', { count: trial.exchanges.length })}</summary>
          <pre className="cv-mono cv-ai-result">{trial.exchanges.map((e) => `> ${e.command}\n${e.output}`).join('\n\n')}</pre>
        </details>
      )}
    </section>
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
