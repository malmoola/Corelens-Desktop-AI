/**
 * The approval dialog's rules, out of the component: which devices can be
 * approved as the engineer has filled the dialog in, how a status reads,
 * and which proposal to show first.
 *
 * Rust checks the typed names again before it approves anything
 * (`check_confirmations`); this is what keeps the button honest.
 */
import type { Change, ChangeBlastRadius, ChangeCheckRow, ChangeChecks, ChangeMoved, ChangeTarget, ChangeTargetStatus, ChangeUnknownReach } from './ipc';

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

/** What else the dialog holds beside the ticks and the names: the secrets
 *  typed for the lines that wait for one, by `slotKey`, and the devices
 *  ticked as accepted that Corelens cannot undo. */
export interface DialogExtras {
  values: Record<string, string>;
  accepted: ReadonlySet<number>;
}

const NO_EXTRAS: DialogExtras = { values: {}, accepted: new Set() };

/** Where the secret for line `line` of device `seq` is held in the dialog. */
export function slotKey(seq: number, line: number): string {
  return `${seq}:${line}`;
}

/** Whether Corelens said before approval that it cannot undo this
 *  device's change: approving it needs the engineer's own tick. Rust holds
 *  the same rule (`Target::irreversible`). */
export function irreversible(t: ChangeTarget): boolean {
  return t.undo?.automatic === false;
}

/** Whether a device's own extras are given: its tick where its change
 *  cannot be undone, and a value for every line that waits for one. */
function extrasGiven(t: ChangeTarget, extras: DialogExtras): boolean {
  return (!irreversible(t) || extras.accepted.has(t.seq)) && (t.secretSlots ?? []).every((line) => (extras.values[slotKey(t.seq, line)] ?? '') !== '');
}

/** The seqs that may be approved as the dialog stands: ticked, typed
 *  where the device needs it, its secrets typed and its tick that it
 *  cannot be undone given where it needs them. */
export function approvable(change: Change, ticked: Set<number>, typed: Record<number, string>, extras: DialogExtras = NO_EXTRAS): number[] {
  return change.targets.filter((t) => ticked.has(t.seq) && (!needsTypedNameIn(change, t) || (typed[t.seq] ?? '').trim() === t.device) && extrasGiven(t, extras)).map((t) => t.seq);
}

/** What the engineer still has to do before "Approve" does anything. */
export function missing(change: Change, ticked: Set<number>, typed: Record<number, string>): string[] {
  return change.targets.filter((t) => ticked.has(t.seq) && needsTypedNameIn(change, t) && (typed[t.seq] ?? '').trim() !== t.device).map((t) => t.device);
}

/** The ticked devices still waiting for a secret or for the tick that
 *  their change cannot be undone. */
export function extrasMissing(change: Change, ticked: Set<number>, extras: DialogExtras): string[] {
  return change.targets.filter((t) => ticked.has(t.seq) && !extrasGiven(t, extras)).map((t) => t.device);
}

/** The args `change_decide` takes: the approved seqs and, in the same
 *  order, the name typed for each; the secrets typed for the approved
 *  devices' lines and those of them ticked as accepted. */
export function decision(
  approve: number[],
  typed: Record<number, string>,
  change?: Change,
  extras: DialogExtras = NO_EXTRAS,
): { approve: number[]; typed: string[]; values: { seq: number; line: number; value: string }[]; irreversible: number[] } {
  const approved = (change?.targets ?? []).filter((t) => approve.includes(t.seq));
  return {
    approve,
    typed: approve.map((seq) => (typed[seq] ?? '').trim()),
    values: approved.flatMap((t) => (t.secretSlots ?? []).map((line) => ({ seq: t.seq, line, value: extras.values[slotKey(t.seq, line)] ?? '' }))),
    irreversible: approved.filter((t) => irreversible(t) && extras.accepted.has(t.seq)).map((t) => t.seq),
  };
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

/** The fix plan step a review goes on to when `closed` is put away: the
 *  first step of the plan on screen that still waits (`order`: its
 *  proposals in the plan's order), whichever proposal was made first; and
 *  where that plan has none, the proposal of any plan waiting longest. */
export function nextInReview(changes: Record<string, Change>, order: readonly string[], closed: string): Change | null {
  for (const id of order) {
    const c = changes[id];
    if (c && c.id !== closed && c.status === 'pending') return c;
  }
  return nextPending(Object.fromEntries(Object.entries(changes).filter(([id]) => id !== closed)), true);
}

/** Whether a device of a change is held: left changed after its checks
 *  or its push, waiting for the engineer to roll it back or keep it, or
 *  for its own timer. */
export function isHeld(status: ChangeTargetStatus): boolean {
  return status === 'verifyFailed' || status === 'deviceRollingBack';
}

/** Whether a held device is held only because some reads are the
 *  engineer's to compare: every line took effect, every other check was
 *  compared and nothing regressed. Nothing failed; the hold stands until
 *  the engineer keeps the change or rolls it back. Rust decides the same
 *  for its own message. */
export function heldForComparison(target: ChangeTarget): boolean {
  const c = target.checks;
  if (!isHeld(target.status) || !c || c.regressions > 0 || c.rows.length === 0) return false;
  return (
    c.rows.some((r) => r.compared === 'text') &&
    c.rows.every((r) => (r.compared === 'facts' || r.compared === 'text') && r.moved.every((m) => m.expected)) &&
    target.verification.filter((v) => v.command === 'every line took effect').every((v) => v.ok)
  );
}

/** The rollbacks and keeps still waiting for a decision about one device
 *  of a change: what a held device's dialog offers. */
export function heldProposals(changes: Record<string, Change>, parent: string, seq: number): { rollback: Change | null; keep: Change | null } {
  const open = Object.values(changes)
    .filter((c) => c.status === 'pending' && (c.kind === 'rollback' || c.kind === 'keep') && c.parent?.id === parent && c.parent.seq === seq)
    .sort((a, b) => b.createdMs - a.createdMs);
  return { rollback: open.find((c) => c.kind === 'rollback') ?? null, keep: open.find((c) => c.kind === 'keep') ?? null };
}

/** The held change a proposal Corelens raised by itself is about, where
 *  that change is known: its dialog shows the checks and offers the
 *  proposal, so the proposal does not take the dialog on its own. */
function heldParent(changes: Record<string, Change>, c: Change): Change | null {
  if (c.source !== 'corelens' || (c.kind !== 'rollback' && c.kind !== 'keep') || !c.parent) return null;
  const parent = changes[c.parent.id];
  const seq = c.parent.seq;
  return parent && parent.targets.some((t) => t.seq === seq && isHeld(t.status)) ? parent : null;
}

/** What the dialog opens by itself, oldest first: a proposal waiting for a
 *  decision, or, for a rollback or keep Corelens raised about a held
 *  change, that change, whose dialog shows its checks and offers Roll back
 *  now and Keep. A diagnosis's fix plan is left out (as in `nextPending`),
 *  and so is a proposal in `dismissed`: a held change put away to decide
 *  later does not open again until something new is proposed about it. */
export function nextToOpen(changes: Record<string, Change>, dismissed: ReadonlySet<string> = new Set()): string | null {
  const first = Object.values(changes)
    // A plan's steps are decided under the plan's own card.
    .filter((c) => c.status === 'pending' && c.source !== 'diagnose' && c.source !== 'plan' && heldParent(changes, c)?.source !== 'plan' && !dismissed.has(c.id))
    .sort((a, b) => a.createdMs - b.createdMs)[0];
  if (!first) return null;
  return heldParent(changes, first)?.id ?? first.id;
}

/** The proposals a held change's dialog stands in for: put away together
 *  when it is closed to decide later. */
export function standsInFor(changes: Record<string, Change>, held: Change): string[] {
  return Object.values(changes)
    .filter((c) => c.status === 'pending' && heldParent(changes, c)?.id === held.id)
    .map((c) => c.id);
}

/** A device's check rows as the dialog lists them: those where a fact
 *  regressed first, then those not compared, then those read as text, then
 *  the rest; in each row, the regressions before the facts that were
 *  expected to move. */
export function checkRowsInOrder(checks: ChangeChecks): ChangeCheckRow[] {
  const rank = (r: ChangeCheckRow) => (r.moved.some((m) => !m.expected) ? 0 : r.compared === 'notCaptured' ? 1 : r.compared === 'text' ? 2 : 3);
  return checks.rows
    .map((r, i) => ({ r, i }))
    .sort((a, b) => rank(a.r) - rank(b.r) || a.i - b.i)
    .map(({ r }) => ({ ...r, moved: movedInOrder(r.moved) }));
}

/** The facts of a row, regressions first, then by table, keeping the order
 *  they were found in otherwise. */
export function movedInOrder(moved: ChangeMoved[]): ChangeMoved[] {
  return moved
    .map((m, i) => ({ m, i }))
    .sort((a, b) => Number(a.m.expected) - Number(b.m.expected) || a.m.table.localeCompare(b.m.table) || a.i - b.i)
    .map(({ m }) => m);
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

/** Whether a device's card says, in plain words, what state the device is
 *  in and what was sent to it: every outcome that did not go as planned.
 *  Rust says the same to the assistant (`device_state`). */
const STATE_SHOWN = ['pushFailed', 'verifyFailed', 'deviceRollingBack', 'rollbackFailed', 'keepFailed', 'saveFailed', 'commandFailed', 'interrupted'] as const;
export type StateShown = (typeof STATE_SHOWN)[number];
export function deviceStateShown(status: ChangeTargetStatus): status is StateShown {
  return (STATE_SHOWN as readonly string[]).includes(status);
}

/** The tone a status is drawn in. */
export function tone(status: ChangeTargetStatus): 'ok' | 'warn' | 'bad' | 'quiet' {
  switch (status) {
    case 'verified':
    case 'rolledBack':
    case 'saved':
    case 'commandSent':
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
    case 'commandFailed':
      return 'bad';
    default:
      return 'quiet';
  }
}

/**
 * What a device's own confirm timer shows, every time in it from Rust:
 *
 * - `planned`: sized for the push, not started; how long the device will
 *   be given, and what follows its deadline.
 * - `counting`: started; the device's deadline, when Corelens reads it
 *   back by itself, until when a confirm can still be sent, and until when
 *   a keep Corelens proposed can be approved.
 * - `due`: the deadline has passed by this window's clock. Nothing is
 *   assumed and nothing is done from here: the device is what Rust reads
 *   back, when it reads it.
 * - `settled`: the timer no longer counts down; `outcome` says how, from
 *   what Rust recorded: what a read-back after the deadline found, where
 *   one settled it, and never what reads that went out are taken to mean.
 * - `none`: no timer on this device, or a part of a change that has none.
 */
export type ConfirmTimerView =
  | { phase: 'none' }
  | { phase: 'planned'; minutes: number; command: string; decisionMs: number; marginMs: number; readBackGraceMs: number | null }
  | { phase: 'counting'; deadlineMs: number; leftMs: number; confirmCutoffMs: number | null; readBackAtMs: number | null; keepUntilMs: number | null }
  | { phase: 'due'; deadlineMs: number; readBackAtMs: number | null; readBackLeftMs: number | null }
  | { phase: 'settled'; status: ChangeTargetStatus; outcome: ConfirmTimerOutcome };

/** How a settled timer ended, as the countdown words it. */
export type ConfirmTimerOutcome = 'rolledBackByDevice' | 'rolledBack' | 'stillChanged' | 'unknown' | 'confirmed' | 'kept' | 'settled';

/**
 * How a settled timer ended. A read-back's finding is the record's own
 * `readBackFound`, never the presence of reads: a read that found the
 * timer still waiting, or could not tell, fills the read log as well.
 * Rolled back after a read found the change still there, it was a
 * rollback approved here, not the device by itself.
 */
function settledOutcome(target: ChangeTarget): ConfirmTimerOutcome {
  const found = target.readBackFound ?? null;
  switch (target.status) {
    case 'rolledBack':
      return found === 'rolledBackByDevice' ? 'rolledBackByDevice' : 'rolledBack';
    case 'verifyFailed':
      return found === 'stillChanged' ? 'stillChanged' : found === 'unknown' ? 'unknown' : 'settled';
    case 'verified':
      return 'confirmed';
    case 'kept':
      return 'kept';
    default:
      return 'settled';
  }
}

export function confirmTimerView(target: ChangeTarget, keep: Change | null, nowMs: number): ConfirmTimerView {
  const timer = target.timer ?? null;
  const deadline = target.confirmByMs;
  const readBackAtMs = target.readBackAtMs ?? null;
  if (deadline != null) {
    if (nowMs < deadline) {
      return {
        phase: 'counting',
        deadlineMs: deadline,
        leftMs: deadline - nowMs,
        confirmCutoffMs: timer ? deadline - timer.marginMs : null,
        readBackAtMs,
        keepUntilMs: keep && keep.status === 'pending' ? keep.deadlineMs : null,
      };
    }
    return { phase: 'due', deadlineMs: deadline, readBackAtMs, readBackLeftMs: readBackAtMs != null ? Math.max(0, readBackAtMs - nowMs) : null };
  }
  if (!timer) return { phase: 'none' };
  if (target.status === 'pending' || target.status === 'running') {
    return { phase: 'planned', minutes: timer.minutes, command: timer.command, decisionMs: timer.decisionMs, marginMs: timer.marginMs, readBackGraceMs: timer.readBackGraceMs ?? null };
  }
  // Denied, or never reached: the timer was never started.
  if (target.status === 'denied' || target.status === 'notRun' || target.status === 'interrupted') return { phase: 'none' };
  return { phase: 'settled', status: target.status, outcome: settledOutcome(target) };
}

/** A run's age as a count and a unit, for a plural string. */
export function ageParts(ageMs: number): { unit: 'minutes' | 'hours' | 'days'; count: number } {
  const minutes = Math.max(0, Math.round(ageMs / 60000));
  if (minutes < 120) return { unit: 'minutes', count: minutes };
  const hours = Math.round(minutes / 60);
  if (hours < 48) return { unit: 'hours', count: hours };
  return { unit: 'days', count: Math.round(hours / 24) };
}

/** Everything a blast radius cannot assess, lines first then objects, none left out. */
export function unknownsOf(b: ChangeBlastRadius): { kind: 'line' | 'object'; what: string; unknown: ChangeUnknownReach | null }[] {
  const words = (o: Record<string, unknown>) =>
    [typeof o.kind === 'string' ? o.kind : '', ...Object.entries(o).filter(([k]) => k !== 'kind').map(([, v]) => (Array.isArray(v) ? v.join(', ') : String(v)))].join(' ').trim();
  return [
    ...b.unknownLines.map((l) => ({ kind: 'line' as const, what: l.line, unknown: l.unknown })),
    ...b.objects.filter((o) => !o.known).map((o) => ({ kind: 'object' as const, what: words(o.object), unknown: o.unknown })),
  ];
}

/** The objects that have dependents, each with its own, so a citation stays under what it is about. */
export function reachedObjects(b: ChangeBlastRadius): ChangeBlastRadius['objects'] {
  return b.objects.filter((o) => o.known && o.dependents.length > 0);
}
