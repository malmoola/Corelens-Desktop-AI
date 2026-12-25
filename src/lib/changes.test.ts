import { describe, expect, it } from 'vitest';

import { ageParts, approvable, canPlanRollback, canReadBack, checkRowsInOrder, heldForComparison, confirmTimerView, decision, extrasMissing, irreversible, slotKey, heldProposals, initiallyTicked, isHeld, missing, needsTypedName, needsTypedNameIn, nextInReview, nextPending, nextToOpen, reachedObjects, secondsLeft, standsInFor, tone, typedReason, unknownsOf } from './changes';
import type { Change, ChangeBlastRadius, ChangeCheckRow, ChangeChecks, ChangeTarget, ChangeTimer } from './ipc';

const target = (seq: number, device: string, hard: boolean): ChangeTarget => ({
  seq,
  device,
  address: '192.0.2.10',
  platform: 'ciscoIos',
  platformName: 'Cisco IOS / IOS-XE',
  commands: ['interface Vlan10', ' shutdown'],
  verifyCommands: [],
  verifyRatings: [],
  assessment: { class: hard ? 'high' : 'low', hardBlocks: hard ? [{ command: 'shutdown', risk: 'cuts it off' }] : [], summary: '' },
  predicted: [],
  predictedIsModel: true,
  rollbackPlan: '',
  status: 'pending',
  message: '',
  snapshot: '',
  actual: [],
  push: [],
  verification: [],
  rollback: [],
  confirmByMs: null,
  updatedMs: 0,
});

const change = (id: string, createdMs: number, targets: ChangeTarget[], status: Change['status'] = 'pending'): Change => ({
  id,
  projectId: 'p1',
  kind: 'change',
  source: 'chat',
  proposer: 'Corelens chat',
  reason: 'r',
  createdMs,
  deadlineMs: createdMs + 600_000,
  status,
  decidedMs: null,
  decidedBy: '',
  note: '',
  targets,
});

describe('the approval dialog', () => {
  it('approves a hard-blocked device only with its exact name typed', () => {
    const c = change('a', 0, [target(0, 'SW1', true), target(1, 'SW2', false)]);
    const ticked = new Set([0, 1]);
    expect(approvable(c, ticked, {})).toEqual([1]);
    expect(missing(c, ticked, {})).toEqual(['SW1']);
    expect(approvable(c, ticked, { 0: 'sw1' })).toEqual([1]);
    expect(approvable(c, ticked, { 0: ' SW1 ' })).toEqual([0, 1]);
    expect(decision([0, 1], { 0: ' SW1 ' })).toEqual({ approve: [0, 1], typed: ['SW1', ''], values: [], irreversible: [] });
    expect(approvable(c, new Set([1]), {})).toEqual([1]);
  });

  it('approves a device only with its secrets typed and, where Corelens cannot undo it, its tick given', () => {
    const slot: ChangeTarget = { ...target(0, 'FW1', false), platform: 'fortiOs', commands: ['config vpn ipsec phase1-interface', 'edit "vpn-to-branch"', 'set psksecret <secret-typed-at-approval>', 'next', 'end'], secretSlots: [2] };
    const stuck: ChangeTarget = { ...target(1, 'FW2', false), platform: 'fortiOs', undo: { automatic: false, how: 'cannot', lines: [] } };
    const c = change('s', 0, [slot, stuck]);
    const ticked = new Set([0, 1]);
    expect(irreversible(stuck)).toBe(true);
    expect(irreversible(slot)).toBe(false);
    expect(approvable(c, ticked, {})).toEqual([]);
    expect(extrasMissing(c, ticked, { values: {}, accepted: new Set() })).toEqual(['FW1', 'FW2']);
    const extras = { values: { [slotKey(0, 2)]: 'fixture-typed' }, accepted: new Set([1]) };
    expect(approvable(c, ticked, {}, extras)).toEqual([0, 1]);
    expect(decision([0, 1], {}, c, extras)).toEqual({ approve: [0, 1], typed: ['', ''], values: [{ seq: 0, line: 2, value: 'fixture-typed' }], irreversible: [1] });
    // Only the approved devices' values and ticks are sent.
    expect(decision([1], {}, c, extras)).toEqual({ approve: [1], typed: [''], values: [], irreversible: [1] });
  });

  it('approves a high-risk device only with its name typed, even with no hard block', () => {
    const route: ChangeTarget = { ...target(0, 'R1', false), commands: ['ip route 198.51.100.0 255.255.255.0 192.0.2.1'], assessment: { class: 'high', hardBlocks: [], summary: '' } };
    const medium: ChangeTarget = { ...target(1, 'SW2', false), assessment: { class: 'medium', hardBlocks: [], summary: '' } };
    const low = target(2, 'SW3', false);
    const c = change('h', 0, [route, medium, low]);
    const ticked = new Set([0, 1, 2]);
    expect(needsTypedName(route)).toBe(true);
    expect(needsTypedName(medium) || needsTypedName(low)).toBe(false);
    expect(approvable(c, ticked, {})).toEqual([1, 2]);
    expect(missing(c, ticked, {})).toEqual(['R1']);
    expect(approvable(c, ticked, { 0: 'r1' })).toEqual([1, 2]);
    expect(approvable(c, ticked, { 0: 'R1' })).toEqual([0, 1, 2]);
    expect(typedReason(route)).toBe('stopsTraffic');
    expect(typedReason(target(3, 'SW4', true))).toBe('cutsOff');
    expect(typedReason(medium)).toBeNull();
  });

  it('shows the proposal waiting longest first and counts down to its deadline', () => {
    const older = change('o', 100, [target(0, 'SW1', false)]);
    const newer = change('n', 200, [target(0, 'SW1', false)]);
    const done = change('d', 50, [target(0, 'SW1', false)], 'done');
    expect(nextPending({ n: newer, o: older, d: done })?.id).toBe('o');
    expect(nextPending({ d: done })).toBeNull();
    // A diagnosis's plan waits for "Review fix plan" rather than taking the dialog.
    const plan: Change = { ...change('p', 10, [target(0, 'SW1', false)]), source: 'diagnose' };
    expect(nextPending({ p: plan, n: newer })?.id).toBe('n');
    expect(nextPending({ p: plan })).toBeNull();
    expect(nextPending({ p: plan, n: newer }, true)?.id).toBe('p');
    expect(secondsLeft(older, 100 + 590_000)).toBe(10);
    expect(secondsLeft(older, 10_000_000)).toBe(0);
  });

  // After the first step of a fix plan was decided and closed, the dialog
  // went on to the step whose proposal happened to be made first: step 3,
  // then step 2.
  it('a fix plan\u2019s review goes on in the plan\u2019s order, not in the order the proposals were made', () => {
    const step = (id: string, createdMs: number, status: Change['status'] = 'pending'): Change => ({ ...change(id, createdMs, [target(0, 'SW1', true)], status), source: 'diagnose' });
    // Steps 1, 2, 3 of the plan; 3 was made before 2.
    const all = { s1: step('s1', 10, 'denied'), s2: step('s2', 30), s3: step('s3', 20) };
    const order = ['s1', 's2', 's3'];
    expect(nextPending(all, true)?.id).toBe('s3');
    expect(nextInReview(all, order, 's1')?.id).toBe('s2');
    expect(nextInReview({ ...all, s2: step('s2', 30, 'done') }, order, 's2')?.id).toBe('s3');
    // A later step opened by itself and closed: back to the first that waits.
    expect(nextInReview({ s1: step('s1', 10), s2: step('s2', 30), s3: step('s3', 20, 'denied') }, order, 's3')?.id).toBe('s1');
    // Nothing of the plan waits: the review is over.
    expect(nextInReview({ s1: step('s1', 10, 'denied'), s2: step('s2', 30, 'done') }, order, 's2')).toBeNull();
    // A step of another plan, not in this order: the one waiting longest.
    expect(nextInReview({ ...all, s2: step('s2', 30, 'done'), s3: step('s3', 20, 'done'), o2: step('o2', 50), o1: step('o1', 40) }, order, 's3')?.id).toBe('o1');
    // No plan on screen: as before, the one waiting longest.
    expect(nextInReview(all, [], 's1')?.id).toBe('s3');
    // The change just closed is never the next one.
    expect(nextInReview({ s1: step('s1', 10) }, ['s1'], 's1')).toBeNull();
  });

  it('offers rollback only where something was pushed, and tones each status', () => {
    expect(canPlanRollback('verifyFailed') && canPlanRollback('deviceRollingBack') && canPlanRollback('verified')).toBe(true);
    expect(canPlanRollback('denied') || canPlanRollback('pushFailed') || canPlanRollback('rolledBack')).toBe(false);
    expect([tone('verified'), tone('verifyFailed'), tone('rollbackFailed'), tone('denied')]).toEqual(['ok', 'warn', 'bad', 'quiet']);
  });

  it('offers a read-back only where the device waits on its own timer', () => {
    expect(canReadBack('deviceRollingBack')).toBe(true);
    expect(canReadBack('verifyFailed') || canReadBack('rolledBack') || canReadBack('verified') || canReadBack('rollbackFailed')).toBe(false);
  });
});

describe('rollbacks and keeps in the dialog', () => {
  const low = (seq: number, device: string): ChangeTarget => ({ ...target(seq, device, false), assessment: { class: 'low', hardBlocks: [], summary: '' } });

  it('ticks nothing on a rollback, a keep, or a dialog that opened by itself', () => {
    const c = change('a', 0, [low(0, 'SW1'), target(1, 'SW2', true)]);
    expect([...initiallyTicked(c, false)]).toEqual([0]);
    expect([...initiallyTicked(c, true)]).toEqual([]);
    expect([...initiallyTicked({ ...c, kind: 'rollback', parent: { id: 'p', seq: 0 } }, false)]).toEqual([]);
    expect([...initiallyTicked({ ...c, kind: 'keep', parent: { id: 'p', seq: 0 } }, false)]).toEqual([]);
  });

  it('approves a keep only with the device name typed, whatever its risk', () => {
    const keep: Change = { ...change('k', 0, [low(0, 'SW1')]), kind: 'keep', parent: { id: 'p', seq: 0 } };
    expect(needsTypedName(keep.targets[0]!)).toBe(false);
    expect(needsTypedNameIn(keep, keep.targets[0]!)).toBe(true);
    expect(typedReason(keep.targets[0]!, keep)).toBe('keeps');
    expect(approvable(keep, new Set([0]), {})).toEqual([]);
    expect(missing(keep, new Set([0]), {})).toEqual(['SW1']);
    expect(approvable(keep, new Set([0]), { 0: 'SW1' })).toEqual([0]);
  });

  it('a low-risk rollback by reverse lines approves with a tick; a high-risk restore needs the name', () => {
    const lines: Change = { ...change('r', 0, [{ ...low(0, 'SW1'), mechanism: 'reverseLines' }]), kind: 'rollback' };
    expect(approvable(lines, new Set([0]), {})).toEqual([0]);
    const restore: Change = { ...change('r2', 0, [{ ...low(0, 'SW1'), mechanism: 'deviceCopy', assessment: { class: 'high', hardBlocks: [], summary: '' } }]), kind: 'rollback' };
    expect(approvable(restore, new Set([0]), {})).toEqual([]);
    expect(approvable(restore, new Set([0]), { 0: 'SW1' })).toEqual([0]);
  });

  it('offers Plan rollback on a change only, never on a rollback or a keep', () => {
    expect(canPlanRollback('verifyFailed')).toBe(true);
    expect(canPlanRollback('kept')).toBe(true);
    expect(canPlanRollback('rollbackFailed', 'rollback')).toBe(false);
    expect(canPlanRollback('kept', 'keep')).toBe(false);
    expect(canPlanRollback('verified', 'save')).toBe(false);
    expect(tone('kept')).toBe('ok');
    expect(tone('keepFailed')).toBe('bad');
  });
});


describe('a held change and its checks', () => {
  const held = (status: ChangeTarget['status']): Change => ({ ...change('c1', 100, [{ ...target(0, 'SW1', false), status, confirmByMs: status === 'deviceRollingBack' ? 500_000 : null }], 'failed') });
  const proposal = (id: string, kind: 'rollback' | 'keep', createdMs: number, over: Partial<Change> = {}): Change => ({
    ...change(id, createdMs, [target(0, 'SW1', false)]),
    kind,
    source: 'corelens',
    parent: { id: 'c1', seq: 0 },
    ...over,
  });

  it('counts a device as held while it is left changed and waits on a decision or its timer', () => {
    expect(isHeld('verifyFailed') && isHeld('deviceRollingBack')).toBe(true);
    expect(isHeld('verified') || isHeld('rolledBack') || isHeld('kept') || isHeld('pending')).toBe(false);
  });

  it('opens the held change by itself in place of the rollback and keep raised about it', () => {
    const parent = held('deviceRollingBack');
    const rb = proposal('r1', 'rollback', 200);
    const kp = proposal('k1', 'keep', 201);
    const all = { c1: parent, r1: rb, k1: kp };
    expect(nextToOpen(all)).toBe('c1');
    expect(heldProposals(all, 'c1', 0)).toEqual({ rollback: rb, keep: kp });
    expect(heldProposals(all, 'c1', 1)).toEqual({ rollback: null, keep: null });
    expect(standsInFor(all, parent).sort()).toEqual(['k1', 'r1']);
    // Put away to decide later, it does not open again...
    expect(nextToOpen(all, new Set(['r1', 'k1']))).toBeNull();
    // ...until something new is proposed about it.
    const again = proposal('r2', 'rollback', 300);
    expect(nextToOpen({ ...all, r2: again }, new Set(['r1', 'k1']))).toBe('c1');
  });

  it('opens a rollback by itself where its change is not held or not known, and leaves one the engineer asked for to him', () => {
    const rb = proposal('r1', 'rollback', 200);
    expect(nextToOpen({ r1: rb })).toBe('r1');
    expect(nextToOpen({ c1: held('verified'), r1: rb })).toBe('r1');
    const asked = proposal('r3', 'rollback', 200, { source: 'operator' });
    expect(nextToOpen({ c1: held('verifyFailed'), r3: asked })).toBe('r3');
    expect(standsInFor({ c1: held('verifyFailed'), r3: asked }, held('verifyFailed'))).toEqual([]);
    // A decided proposal is not offered.
    expect(heldProposals({ r1: { ...rb, status: 'withdrawn' } }, 'c1', 0)).toEqual({ rollback: null, keep: null });
  });

  it('still opens the proposal waiting longest first, and never a fix plan', () => {
    const older = change('o', 50, [target(0, 'SW1', false)]);
    const plan: Change = { ...change('p', 10, [target(0, 'SW1', false)]), source: 'diagnose' };
    const all = { o: older, p: plan, c1: held('verifyFailed'), r1: proposal('r1', 'rollback', 200) };
    expect(nextToOpen(all)).toBe('o');
    expect(nextToOpen({ p: plan })).toBeNull();
  });

  it('a keep needs the name typed and a rollback by reverse lines a tick alone', () => {
    const kp = proposal('k1', 'keep', 201);
    expect(needsTypedNameIn(kp, kp.targets[0]!)).toBe(true);
    const rb = proposal('r1', 'rollback', 200, { targets: [{ ...target(0, 'SW1', false), mechanism: 'reverseLines' }] });
    expect(needsTypedNameIn(rb, rb.targets[0]!)).toBe(false);
  });

  it('lists the rows where a fact regressed first, then those not compared, then text, and in each the regressions first', () => {
    const reading = { ranMs: 1, clock: 'computed', status: 'ok', output: '', why: null };
    const row = (command: string, over: Partial<ChangeCheckRow>): ChangeCheckRow => ({ device: 'SW1', address: '192.0.2.10', command, step: null, before: reading, after: reading, compared: 'facts', moved: [], ...over });
    const fact = (key: string, expected: boolean, table = 'interface') => ({ device: 'SW1', table, key, change: 'changed', columns: [{ column: 'status', before: 'up', after: 'down' }], expected });
    const checks: ChangeChecks = {
      rows: [
        row('show interfaces status', { moved: [fact('Gi1/0/24', true)] }),
        row('show version', { compared: 'text' }),
        row('show cdp neighbors detail', { compared: 'notCaptured', after: null }),
        row('show ip ospf neighbor', { moved: [fact('192.0.2.1', true, 'routing_neighbor'), fact('192.0.2.2', false, 'routing_neighbor')] }),
        row('show spanning-tree', {}),
      ],
      regressions: 1,
      notCompared: 2,
      verdict: 'regressed',
    };
    const out = checkRowsInOrder(checks);
    expect(out.map((r) => r.command)).toEqual(['show ip ospf neighbor', 'show cdp neighbors detail', 'show version', 'show interfaces status', 'show spanning-tree']);
    expect(out[0]!.moved.map((m) => [m.key, m.expected])).toEqual([['192.0.2.2', false], ['192.0.2.1', true]]);
    // The record itself is left as it was.
    expect(checks.rows[3]!.moved[0]!.key).toBe('192.0.2.1');
  });
});

describe('the device timer and its countdown', () => {
  const timer: ChangeTimer = { minutes: 7, unit: 'minutes', command: 'configure terminal revert timer 7', estimateMs: 200_000, decisionMs: 180_000, marginMs: 30_000, min: 1, max: 120, dropped: [], readBackGraceMs: 30_000 };
  const timed = (over: Partial<ChangeTarget>): ChangeTarget => ({ ...target(0, 'SW1', false), timer, ...over });
  const keep = (deadlineMs: number, status: Change['status'] = 'pending'): Change => ({ ...change('k1', 0, [target(0, 'SW1', false)], status), kind: 'keep', parent: { id: 'c1', seq: 0 }, deadlineMs });

  it('before the push it says what the device will be given, from the frozen timer', () => {
    expect(confirmTimerView(timed({}), null, 1_000)).toEqual({ phase: 'planned', minutes: 7, command: 'configure terminal revert timer 7', decisionMs: 180_000, marginMs: 30_000, readBackGraceMs: 30_000 });
    // A record kept before the read-back's grace was given.
    const old = confirmTimerView(timed({ timer: { ...timer, readBackGraceMs: undefined } }), null, 1_000);
    expect(old.phase === 'planned' && old.readBackGraceMs).toBe(null);
  });

  it('counts down to the deadline Rust froze, with its read-back and the keep Corelens proposed', () => {
    const t = timed({ status: 'deviceRollingBack', confirmByMs: 600_000, readBackAtMs: 630_000 });
    expect(confirmTimerView(t, keep(540_000), 400_000)).toEqual({ phase: 'counting', deadlineMs: 600_000, leftMs: 200_000, confirmCutoffMs: 570_000, readBackAtMs: 630_000, keepUntilMs: 540_000 });
    // No keep waiting: no keep is said to be possible.
    expect(confirmTimerView(t, keep(540_000, 'denied'), 400_000)).toMatchObject({ phase: 'counting', keepUntilMs: null });
    expect(confirmTimerView(t, null, 400_000)).toMatchObject({ phase: 'counting', keepUntilMs: null });
  });

  it('past the deadline by this clock, nothing is assumed: it waits for the read-back', () => {
    const t = timed({ status: 'deviceRollingBack', confirmByMs: 600_000, readBackAtMs: 630_000 });
    expect(confirmTimerView(t, null, 600_000)).toEqual({ phase: 'due', deadlineMs: 600_000, readBackAtMs: 630_000, readBackLeftMs: 30_000 });
    expect(confirmTimerView(t, null, 700_000)).toEqual({ phase: 'due', deadlineMs: 600_000, readBackAtMs: 630_000, readBackLeftMs: 0 });
    // The schedule has stopped: none is said to be due.
    expect(confirmTimerView({ ...t, readBackAtMs: null }, null, 700_000)).toEqual({ phase: 'due', deadlineMs: 600_000, readBackAtMs: null, readBackLeftMs: null });
  });

  it('once settled it says what the read-back found, as Rust recorded it, and nothing it did not find', () => {
    const read = [{ command: 'show archive config rollback timer', output: 'No Rollback Confirmed Change pending' }];
    expect(confirmTimerView(timed({ status: 'rolledBack', readBack: read, readBackFound: 'rolledBackByDevice' }), null, 0)).toEqual({ phase: 'settled', status: 'rolledBack', outcome: 'rolledBackByDevice' });
    expect(confirmTimerView(timed({ status: 'verifyFailed', readBack: read, readBackFound: 'stillChanged' }), null, 0)).toEqual({ phase: 'settled', status: 'verifyFailed', outcome: 'stillChanged' });
    expect(confirmTimerView(timed({ status: 'verified' }), null, 0)).toEqual({ phase: 'settled', status: 'verified', outcome: 'confirmed' });
    expect(confirmTimerView(timed({ status: 'kept' }), null, 0)).toEqual({ phase: 'settled', status: 'kept', outcome: 'kept' });
    // A read that could not tell is not a read that found the change.
    expect(confirmTimerView(timed({ status: 'verifyFailed', readBack: read, readBackFound: 'unknown' }), null, 0)).toEqual({ phase: 'settled', status: 'verifyFailed', outcome: 'unknown' });
    // Read while the timer still waited, then rolled back on approval:
    // Corelens rolled it back, not the device by itself.
    expect(confirmTimerView(timed({ status: 'rolledBack', readBack: read }), null, 0)).toEqual({ phase: 'settled', status: 'rolledBack', outcome: 'rolledBack' });
    // Found still changed, then rolled back on approval.
    expect(confirmTimerView(timed({ status: 'rolledBack', readBack: read, readBackFound: 'stillChanged' }), null, 0)).toEqual({ phase: 'settled', status: 'rolledBack', outcome: 'rolledBack' });
    // Reads that went out but settled nothing say nothing of a finding.
    expect(confirmTimerView(timed({ status: 'verifyFailed', readBack: read }), null, 0)).toEqual({ phase: 'settled', status: 'verifyFailed', outcome: 'settled' });
  });

  it('shows nothing where no timer runs, or where it never started', () => {
    expect(confirmTimerView(target(0, 'SW1', false), null, 0)).toEqual({ phase: 'none' });
    expect(confirmTimerView({ ...target(0, 'SW1', false), status: 'verifyFailed' }, null, 0)).toEqual({ phase: 'none' });
    expect(confirmTimerView(timed({ status: 'denied' }), null, 0)).toEqual({ phase: 'none' });
    expect(confirmTimerView(timed({ status: 'notRun' }), null, 0)).toEqual({ phase: 'none' });
  });
});

describe('blast radius helpers', () => {
  const radius = (over: Partial<ChangeBlastRadius>): ChangeBlastRadius => ({
    run: null, staleness: { state: 'noRun' }, objects: [], unknownLines: [], flows: [], neighbours: [], raised: [], classByText: 'low', ...over,
  });
  const cite = { device: 'CORE-1', command: 'show ip ospf neighbor', ranMs: 1, clock: 'computed' };

  it('gives a run age as a count and a unit', () => {
    expect(ageParts(0)).toEqual({ unit: 'minutes', count: 0 });
    expect(ageParts(90 * 60000)).toEqual({ unit: 'minutes', count: 90 });
    expect(ageParts(5 * 3600000)).toEqual({ unit: 'hours', count: 5 });
    expect(ageParts(72 * 3600000)).toEqual({ unit: 'days', count: 3 });
  });

  it('lists every line and object that cannot be assessed, none left out', () => {
    const b = radius({
      unknownLines: [{ line: 'set x', unknown: { reason: 'not_mapped' } }],
      objects: [
        { object: { kind: 'interface', name: 'Gi0/1' }, change: 'down', known: false, unknown: { reason: 'not_in_run' }, dependents: [], reached: [] },
        { object: { kind: 'vlan', id: 10 }, change: 'removed', known: true, unknown: null, dependents: [], reached: [] },
      ],
    });
    expect(unknownsOf(b)).toEqual([
      { kind: 'line', what: 'set x', unknown: { reason: 'not_mapped' } },
      { kind: 'object', what: 'interface Gi0/1', unknown: { reason: 'not_in_run' } },
    ]);
  });

  it('keeps each citation under the object it is about', () => {
    const dep = { device: 'CORE-1', kind: 'adjacency', subject: 'x', because: 'b', cite };
    const b = radius({
      objects: [
        { object: { kind: 'interface', name: 'a' }, change: 'down', known: true, unknown: null, dependents: [dep], reached: ['CORE-1'] },
        { object: { kind: 'interface', name: 'b' }, change: 'down', known: true, unknown: null, dependents: [], reached: [] },
      ],
    });
    expect(reachedObjects(b)).toHaveLength(1);
  });
});

describe('a change held for the engineer to compare', () => {
  const read = { ranMs: 1, clock: 'computed' as const, status: 'ok', output: 'x', why: null };
  const row = (compared: ChangeCheckRow['compared'], moved: ChangeCheckRow['moved'] = []): ChangeCheckRow => ({ device: 'SW1', address: '192.0.2.10', command: `show ${compared}`, step: null, before: read, after: read, compared, moved });
  const checks = (rows: ChangeCheckRow[]): ChangeChecks => ({ rows, regressions: rows.reduce((n, r) => n + r.moved.filter((m) => !m.expected).length, 0), notCompared: rows.filter((r) => r.compared !== 'facts').length, verdict: 'incomplete' });
  const held = (rows: ChangeCheckRow[], over: Partial<ChangeTarget> = {}): ChangeTarget => ({ ...target(0, 'SW1', false), status: 'verifyFailed', checks: checks(rows), verification: [{ command: 'every line took effect', ok: true, output: '' }], ...over });

  it('is one held only because a read is the engineer to compare, every other check compared and nothing regressed', () => {
    expect(heldForComparison(held([row('facts'), row('text')]))).toBe(true);
    expect(heldForComparison(held([row('text')], { status: 'deviceRollingBack', confirmByMs: 5 }))).toBe(true);
  });

  it('is not one where something failed, or where nothing is held', () => {
    expect(heldForComparison(held([row('facts', [{ device: 'SW1', table: 'neighbor', key: 'k', change: 'lost', columns: [], expected: false }]), row('text')]))).toBe(false);
    expect(heldForComparison(held([row('notCaptured'), row('text')]))).toBe(false);
    expect(heldForComparison(held([row('facts'), row('text')], { verification: [{ command: 'every line took effect', ok: false, output: '' }] }))).toBe(false);
    expect(heldForComparison(held([row('facts')]))).toBe(false);
    expect(heldForComparison(held([row('text')], { status: 'verified' }))).toBe(false);
    expect(heldForComparison({ ...held([row('text')]), checks: null })).toBe(false);
  });
});
