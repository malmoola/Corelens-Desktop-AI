import { timesNow } from './useTimes';
import { t } from '../i18n';
import { confirmTimerView, type ConfirmTimerOutcome } from '../lib/changes';
import { clock } from '../lib/investigations';
import type { Change, ChangeTarget } from '../lib/ipc';

/** A time of day to the second, written the way the Times setting says.
 *  The setting is the application's, changed only on the start screen, so
 *  it is read when the dialog is drawn. */
function at(ms: number): string {
  return timesNow().clock(ms);
}

/**
 * A device's own confirm timer for a change. Before the push, how long the
 * device will be given and what follows its deadline; once it runs, the
 * deadline Rust froze for it, when Corelens reads the device back by
 * itself, and until when a confirm or a keep can still go out; after it,
 * what the read-back found. Every time shown comes from the record. The
 * countdown only counts: reaching zero here does nothing, and the device
 * is what Rust reads back.
 */
export function ConfirmTimer({ target, keep = null, now }: { target: ChangeTarget; keep?: Change | null; now: number }) {
  const view = confirmTimerView(target, keep, now);
  if (view.phase === 'none') return null;
  return (
    <div className={`cv-change-timer is-${view.phase}`} data-region="confirm-timer" data-phase={view.phase}>
      {view.phase === 'planned' && (
        <>
          <p className="cv-change-clock" data-hint="timer-planned">
            {t('changes.timer.planned', { count: view.minutes })} <code className="cv-mono">{view.command}</code>
          </p>
          <p className="cv-help" data-hint="timer-planned-after">
            {view.readBackGraceMs != null ? t('changes.timer.plannedReadBack', { count: Math.round(view.readBackGraceMs / 1000) }) : t('changes.timer.plannedReadBackUnknown')}{' '}
            {t('changes.timer.plannedDecide', { count: Math.round(view.decisionMs / 60000) })} {t('changes.timer.plannedMargin', { count: Math.round(view.marginMs / 1000) })}
          </p>
        </>
      )}
      {view.phase === 'counting' && (
        <>
          <p className="cv-change-clock" data-hint="timer-deadline">
            {t('changes.timer.deadline', { time: at(view.deadlineMs), left: clock(view.leftMs) })}
          </p>
          <p className="cv-help" data-hint="timer-read-back">
            {view.readBackAtMs != null ? t('changes.timer.readBackAt', { time: at(view.readBackAtMs) }) : t('changes.timer.noReadBack')}
          </p>
          {view.keepUntilMs != null ? (
            <p className="cv-help" data-hint="timer-keep-until">
              {t('changes.timer.keepUntil', { time: at(view.keepUntilMs), left: clock(view.keepUntilMs - now) })}
            </p>
          ) : (
            view.confirmCutoffMs != null &&
            target.status === 'running' && (
              <p className="cv-help" data-hint="timer-confirm-by">
                {t('changes.timer.confirmBy', { time: at(view.confirmCutoffMs) })}
              </p>
            )
          )}
        </>
      )}
      {view.phase === 'due' && (
        <>
          <p className="cv-change-clock" data-hint="timer-deadline">
            {t('changes.timer.due', { time: at(view.deadlineMs) })}
          </p>
          <p className="cv-help" data-hint="timer-read-back">
            {view.readBackAtMs == null
              ? t('changes.timer.noReadBack')
              : view.readBackLeftMs != null && view.readBackLeftMs > 0
                ? t('changes.timer.readBackIn', { time: at(view.readBackAtMs), left: clock(view.readBackLeftMs) })
                : t('changes.timer.readingBack', { time: at(view.readBackAtMs) })}
          </p>
        </>
      )}
      {view.phase === 'settled' && (
        <p className={`cv-change-message is-${view.status === 'verifyFailed' ? 'warn' : 'ok'}`} data-hint="timer-outcome" data-outcome={view.status} data-found={view.outcome}>
          {settledWords(view.outcome)}
        </p>
      )}
    </div>
  );
}

function settledWords(outcome: ConfirmTimerOutcome): string {
  switch (outcome) {
    case 'rolledBackByDevice':
      return t('changes.timer.outcome.rolledBackByDevice');
    case 'rolledBack':
      return t('changes.timer.outcome.rolledBack');
    case 'stillChanged':
      return t('changes.timer.outcome.stillChanged');
    case 'unknown':
      return t('changes.timer.outcome.unknown');
    case 'confirmed':
      return t('changes.timer.outcome.confirmed');
    case 'kept':
      return t('changes.timer.outcome.kept');
    default:
      return t('changes.timer.outcome.settled');
  }
}
