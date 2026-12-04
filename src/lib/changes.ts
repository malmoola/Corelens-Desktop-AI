/**
 * The approval dialog's rules, out of the component: which devices can be
 * approved as the engineer has filled the dialog in, how a status reads,
 * and which proposal to show first.
 *
 * Rust checks the typed names again before it approves anything
 * (`check_confirmations`); this is what keeps the button honest.
 */
import type { Change, ChangeTarget, ChangeTargetStatus } from './ipc';

/** Whether this device's lines need its name typed to approve: every
 *  high-risk device, and every one with a hard block. */
export function needsTypedName(t: ChangeTarget): boolean {
  return t.assessment.class === 'high' || t.assessment.hardBlocks.length > 0;
}

/** Whether approving this device of `change` needs its name typed: every
 *  keep, whatever its risk, and otherwise as `needsTypedName` says, which
 *  takes in every rollback that restores a whole configuration. Rust holds
 *  the same rule (`needs_typed_name_in`). */
export function needsTypedNameIn(change: Change, t: ChangeTarget): boolean {
  return change.kind === 'keep' || needsTypedName(t);
}

/** Why the name has to be typed: lines that can cut the device off, lines
 *  that can stop traffic through it, or a change kept although its checks
 *  failed; null where a tick is enough. */
export function typedReason(t: ChangeTarget, change?: Change): 'cutsOff' | 'stopsTraffic' | 'keeps' | null {
  if (t.assessment.hardBlocks.length > 0) return 'cutsOff';
  if (change?.kind === 'keep') return 'keeps';
  return t.assessment.class === 'high' ? 'stopsTraffic' : null;
}

/** The devices ticked when the dialog opens: none for a rollback or a
 *  keep, and none when the dialog opened by itself on a new proposal;
 *  otherwise those a tick alone approves. */
export function initiallyTicked(change: Change, openedByItself: boolean): Set<number> {
  if (openedByItself || change.kind === 'rollback' || change.kind === 'keep') return new Set();
  return new Set(change.targets.filter((t) => !needsTypedNameIn(change, t)).map((t) => t.seq));
}

/** The seqs that may be approved as the dialog stands: ticked, and typed
 *  where the device needs it. */
export function approvable(change: Change, ticked: Set<number>, typed: Record<number, string>): number[] {
  return change.targets.filter((t) => ticked.has(t.seq) && (!needsTypedNameIn(change, t) || (typed[t.seq] ?? '').trim() === t.device)).map((t) => t.seq);
}

/** What the engineer still has to do before "Approve" does anything. */
export function missing(change: Change, ticked: Set<number>, typed: Record<number, string>): string[] {
  return change.targets.filter((t) => ticked.has(t.seq) && needsTypedNameIn(change, t) && (typed[t.seq] ?? '').trim() !== t.device).map((t) => t.device);
}

/** The args `change_decide` takes: the approved seqs and, in the same
 *  order, the name typed for each. */
export function decision(approve: number[], typed: Record<number, string>): { approve: number[]; typed: string[] } {
  return { approve, typed: approve.map((seq) => (typed[seq] ?? '').trim()) };
}

/** The proposal waiting longest, which the dialog shows first. A
 *  diagnosis's fix plan does not take the dialog by itself — the engineer
 *  is reading its report and opens the plan with "Review fix plan" — so
 *  its steps are left out unless `diagnose` is asked for. */
export function nextPending(changes: Record<string, Change>, diagnose = false): Change | null {
  return (
    Object.values(changes)
      .filter((c) => c.status === 'pending' && (c.source === 'diagnose') === diagnose)
      .sort((a, b) => a.createdMs - b.createdMs)[0] ?? null
  );
}

/** Seconds left before a proposal counts as denied. */
export function secondsLeft(change: Change, nowMs: number): number {
  return Math.max(0, Math.round((change.deadlineMs - nowMs) / 1000));
}

/** Whether a device can be read back: it is waiting on its own confirm timer. */
export function canReadBack(status: ChangeTargetStatus): boolean {
  return status === 'deviceRollingBack';
}

/** Whether a rollback of a device of a change can be planned from the
 *  window: Plan rollback asks Rust for a rollback proposal, which waits
 *  for approval. Only a configuration change is rolled back; a rollback or
 *  a keep is not. */
export function canPlanRollback(status: ChangeTargetStatus, kind: Change['kind'] = 'change'): boolean {
  if (kind !== 'change') return false;
  return status === 'verifyFailed' || status === 'verified' || status === 'deviceRollingBack' || status === 'rollbackFailed' || status === 'kept';
}

/** The tone a status is drawn in. */
export function tone(status: ChangeTargetStatus): 'ok' | 'warn' | 'bad' | 'quiet' {
  switch (status) {
    case 'verified':
    case 'rolledBack':
    case 'saved':
    case 'kept':
      return 'ok';
    case 'verifyFailed':
    case 'deviceRollingBack':
    case 'running':
      return 'warn';
    case 'pushFailed':
    case 'rollbackFailed':
    case 'keepFailed':
    case 'saveFailed':
      return 'bad';
    default:
      return 'quiet';
  }
}
