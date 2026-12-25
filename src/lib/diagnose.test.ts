import { describe, expect, it } from 'vitest';

import { applyProgress, byReason, bySeverity, canKeepAsPattern, canProposeAgain, diagnoseArgs, explainPrompt, findingSources, fraction, leftBy, otherBreaks, startRun, stepState, uncheckedOnce, waitingProposals, waitsFor, askedWords, phaseOf, stoppedLate, topCause } from './diagnose';
import type { Change, DiagnoseFinding, DiagnosePlanStep, DiagnoseProgress, DiagnoseReport } from './ipc';

const ev = (p: Partial<DiagnoseProgress>): DiagnoseProgress => ({
  runId: 'd1',
  projectId: 'p1',
  kind: 'device',
  scope: '',
  devices: [],
  device: '',
  state: '',
  done: 0,
  total: 0,
  command: '',
  summary: [],
  error: '',
  ...p,
});

const step = (p: Partial<DiagnosePlanStep>): DiagnosePlanStep => ({
  seq: 1,
  cause: 'c',
  device: 'SW2',
  kind: 'change',
  title: 't',
  commands: ['interface Gi1/0/1', ' switchport trunk allowed vlan add 20'],
  verify: [],
  impact: '',
  rollback: '',
  risk: '',
  status: 'ready',
  note: '',
  proposalId: null,
  ...p,
});

const change = (id: string, status: Change['status'], createdMs = 1): Change => ({ id, status, createdMs }) as unknown as Change;

const report = (p: Partial<DiagnoseReport>): DiagnoseReport =>
  ({
    id: 'd1',
    scope: { kind: 'project' },
    depth: 'quick',
    symptom: null,
    startedMs: 0,
    finishedMs: 0,
    cancelled: false,
    summary: [],
    devices: [],
    causes: [],
    findings: [],
    passed: [],
    notChecked: [],
    plan: [],
    diff: null,
    path: null,
    playbooks: [],
    ...p,
  }) as DiagnoseReport;

describe('a run as its events arrive', () => {
  it('counts devices and commands, and ignores other runs', () => {
    let r = startRun('d1');
    r = applyProgress(r, ev({ kind: 'started', devices: ['SW1', 'SW2'], scope: 'the whole project' }));
    expect(r.order).toEqual(['SW1', 'SW2']);
    expect(fraction(r)).toBe(0);
    r = applyProgress(r, ev({ device: 'SW1', state: 'running', done: 5, total: 10, command: 'show vlan brief' }));
    expect(fraction(r)).toBeCloseTo(0.25);
    r = applyProgress(r, ev({ device: 'SW2', state: 'unreachable', error: 'no route' }));
    expect(fraction(r)).toBeCloseTo(0.75);
    expect(r.devices.SW2?.error).toBe('no route');
    const other = applyProgress(r, ev({ runId: 'd2', device: 'SW1', state: 'done' }));
    expect(other).toBe(r);
    r = applyProgress(r, ev({ kind: 'finished', summary: ['2 of 2'] }));
    expect(r.finished && r.summary[0] === '2 of 2').toBe(true);
    expect(applyProgress(startRun('d1'), ev({ kind: 'failed', error: 'vault locked' })).error).toBe('vault locked');
  });
});

describe('what a run is doing, and what it is about', () => {
  it('names the scope before the run has said it, and each stage nothing is seen of', () => {
    let r = startRun('d1', askedWords({ scope: 'path', src: ' SW1 ', dst: 'SW2' }));
    expect(r.scope).toBe('the path from SW1 to SW2');
    expect(phaseOf(r)).toBe('starting');
    r = applyProgress(r, ev({ kind: 'started', devices: ['SW1', 'SW2'], scope: 'the path from SW1 to SW2' }));
    r = applyProgress(r, ev({ device: 'SW1', state: 'done' }));
    expect(phaseOf(r)).toBe('reading');
    r = applyProgress(r, ev({ device: 'SW2', state: 'unreachable', error: 'no route' }));
    expect(phaseOf(r)).toBe('judging');
    // A later stage asks a device again.
    expect(phaseOf(applyProgress(r, ev({ device: 'SW1', state: 'running', done: 1, total: 4 })))).toBe('reading');
  });

  it('says of each scope what its report will say', () => {
    expect(askedWords({ scope: 'project' })).toBe('the whole project');
    expect(askedWords({ scope: 'site', site: 'HQ' })).toBe('site HQ');
    expect(askedWords({ scope: 'devices', targets: ['SW1'] })).toBe('SW1');
    expect(askedWords({ scope: 'devices', targets: ['SW1', 'SW2'] })).toBe('2 devices (SW1, SW2)');
  });

  it('knows a Stop that came when nothing was left to stop', () => {
    const run = { ...startRun('d1'), stopping: true };
    expect(stoppedLate(run, { id: 'd1', cancelled: false })).toBe(true);
    expect(stoppedLate(run, { id: 'd1', cancelled: true })).toBe(false);
    expect(stoppedLate(run, { id: 'd0', cancelled: false })).toBe(false);
    expect(stoppedLate(startRun('d1'), { id: 'd1', cancelled: false })).toBe(false);
  });

  it('calls a risk no cause', () => {
    const cause = { id: 'unsaved|x', title: 'SW1 has unsaved changes', severity: 'warning' as const, confidence: 0.45, why: '', findings: [], supporting: [], rulingOut: [] };
    expect(topCause({ causes: [cause] })?.title).toBe(cause.title);
    expect(topCause({ causes: [{ ...cause, risk: true }] })).toBeUndefined();
  });
});

describe('a plan step against the change record', () => {
  it('follows its proposal', () => {
    expect(stepState(step({ status: 'manual' }), {})).toBe('manual');
    expect(stepState(step({}), {}, { 1: { state: 'proposing' } })).toBe('ready');
    expect(stepState(step({ status: 'proposed', proposalId: 'c1' }), {})).toBe('pending');
    for (const [status, want] of [['pending', 'pending'], ['running', 'running'], ['done', 'done'], ['failed', 'failed'], ['denied', 'denied'], ['timedOut', 'timedOut'], ['withdrawn', 'withdrawn']] as const) {
      expect(stepState(step({ status: 'proposed', proposalId: 'c1' }), { c1: change('c1', status) })).toBe(want);
    }
    expect(canProposeAgain('denied') && canProposeAgain('failed') && !canProposeAgain('pending') && !canProposeAgain('done')).toBe(true);
  });

  it('offers a suggestion to be proposed by the engineer', () => {
    expect(stepState(step({ status: 'suggested' }), {})).toBe('suggested');
    expect(canProposeAgain('suggested') && !canProposeAgain('ready')).toBe(true);
  });

  it('a step whose proposal could not be made says so and can be proposed again', () => {
    // No change was recorded for it, so nothing waits and there is nothing to open.
    const s = step({ status: 'notProposed', proposalId: null, note: 'Could not log in to SW2: the login was refused.' });
    expect(stepState(s, {})).toBe('notProposed');
    expect(canProposeAgain('notProposed')).toBe(true);
    expect(waitingProposals(report({ plan: [s] }), {})).toEqual([]);
    // A change of the same id from before does not make it look pending.
    expect(stepState(step({ status: 'notProposed', proposalId: 'c1' }), { c1: change('c1', 'pending') })).toBe('notProposed');
  });

  it('offers to keep a fix as a pattern only once it was verified on every device, and only for a complaint', () => {
    const withTargets = (status: Change['status'], targets: string[]) => ({ ...change('c1', status), targets: targets.map((s) => ({ status: s })) }) as unknown as Change;
    const s = step({ status: 'proposed', proposalId: 'c1' });
    expect(canKeepAsPattern(s, { c1: withTargets('done', ['verified', 'saved']) }, true)).toBe(true);
    expect(canKeepAsPattern(s, { c1: withTargets('done', ['verified', 'verifyFailed']) }, true)).toBe(false);
    expect(canKeepAsPattern(s, { c1: withTargets('failed', ['verified']) }, true)).toBe(false);
    expect(canKeepAsPattern(s, { c1: withTargets('done', []) }, true)).toBe(false);
    expect(canKeepAsPattern(s, { c1: withTargets('done', ['verified']) }, false)).toBe(false);
    expect(canKeepAsPattern(step({}), {}, true)).toBe(false);
  });

  // Three steps on one switch were all proposed at once and the window
  // went by which proposal was made first: step 3 opened before step 2.
  it('opens the waiting proposals in the plan\u2019s order, whichever was made first', () => {
    const r = report({ plan: [step({ seq: 1, proposalId: 'b', status: 'proposed' }), step({ seq: 2, proposalId: 'a', status: 'proposed' }), step({ seq: 3, proposalId: 'z', status: 'proposed' })] });
    expect(waitingProposals(r, { a: change('a', 'pending', 1), b: change('b', 'pending', 2), z: change('z', 'done', 0) })).toEqual(['b', 'a']);
    // However the report lists them.
    expect(waitingProposals({ ...r, plan: [...r.plan].reverse() }, { a: change('a', 'pending', 1), b: change('b', 'pending', 2) })).toEqual(['b', 'a']);
  });

  // Steps 2 and 3 said "being proposed" for as long as step 1 waited.
  it('a ready step says whether it waits for the step before it, is being proposed, or was left', () => {
    const plan = [step({ seq: 1, proposalId: 'c1', status: 'proposed' }), step({ seq: 2 }), step({ seq: 3 }), step({ seq: 4 })];
    const queue = { 2: { state: 'waits', after: 1 }, 3: { state: 'proposing' } } as const;
    const changes = { c1: change('c1', 'pending') };
    expect(plan.map((s) => stepState(s, changes, queue))).toEqual(['pending', 'queued', 'ready', 'left']);
    expect(plan.map((s) => waitsFor(s, queue))).toEqual([null, 1, null, null]);
    // Nothing waits for a decision on a step not yet proposed.
    expect(waitingProposals(report({ plan, queue }), changes)).toEqual(['c1']);
    // A step nothing is proposing can be proposed from the report; one
    // that waits its turn, or is being proposed, cannot be proposed twice.
    expect(canProposeAgain('left') && !canProposeAgain('queued') && !canProposeAgain('ready')).toBe(true);
    // A report that came without the plan's standing holds nothing in hand.
    expect(stepState(step({ seq: 2 }), {})).toBe('left');
    // A step through a vendor's API is proposed on another path.
    expect(stepState(step({ seq: 2, kind: 'api' }), {})).toBe('ready');
  });
});

describe('how a step ended', () => {
  // Denied, left undecided and withdrawn all read "not applied (denied or
  // timed out)", and what followed an undecided step gave no reason.
  it('is said as it was, and a step left by it names it', () => {
    const plan = [
      step({ seq: 1, device: 'SW1', proposalId: 'c1', status: 'proposed' }),
      step({ seq: 2, device: 'sw1' }),
      step({ seq: 3, device: 'SW2', proposalId: 'c3', status: 'proposed' }),
      step({ seq: 4, device: 'SW2' }),
    ];
    const changes = { c1: change('c1', 'timedOut'), c3: change('c3', 'denied') };
    expect(plan.map((s) => stepState(s, changes))).toEqual(['timedOut', 'left', 'denied', 'left']);
    expect(plan.map((s) => leftBy(s, plan, changes))).toEqual([null, 1, null, null]);
    expect(stepState(plan[0]!, { c1: change('c1', 'withdrawn') })).toBe('withdrawn');
    expect(stepState(plan[0]!, { c1: change('c1', 'interrupted') })).toBe('interrupted');
    expect((['denied', 'timedOut', 'withdrawn', 'interrupted'] as const).every(canProposeAgain)).toBe(true);
    // One made through a vendor's API is on its own path once proposed.
    expect(stepState(step({ kind: 'api', apiProposalId: 'a1' }), {})).toBe('apiProposed');
  });

  it('names the undecided step for every step let go behind it', () => {
    const plan = [
      step({ seq: 1, proposalId: 'c1', status: 'proposed' }),
      step({ seq: 2 }),
      step({ seq: 3, status: 'manual' }),
      step({ seq: 4 }),
    ];
    const changes = { c1: change('c1', 'timedOut') };
    expect(plan.map((s) => leftBy(s, plan, changes))).toEqual([null, 1, 1, 1]);
    // A decided step in between is where the walk back ends.
    plan[1] = step({ seq: 2, proposalId: 'c2', status: 'proposed' });
    expect(leftBy(plan[3]!, plan, { ...changes, c2: change('c2', 'denied') })).toBe(null);
  });

  it('says of a step through a vendor\u2019s API what its change came to', () => {
    const s = step({ kind: 'api', apiProposalId: 'a1' });
    expect((['pending', 'denied', 'verified', 'rolledBack'] as const).map((a) => stepState(s, {}, {}, { 1: a }))).toEqual(['api_pending', 'api_denied', 'api_verified', 'api_rolledBack']);
    // It is proposed on another path, so not again from here.
    expect(canProposeAgain('api_denied')).toBe(false);
  });

  it('says that a change carried out was rolled back since', () => {
    const back = { ...change('c1', 'done'), targets: [{ status: 'rolledBack' }] } as unknown as Change;
    expect(stepState(step({ status: 'proposed', proposalId: 'c1' }), { c1: back })).toBe('rolledBack');
  });
});

describe('what a report could not check', () => {
  it('is named, and said once for all the devices it holds for', () => {
    const none = 'this device does not have `show ip bgp summary`';
    expect(uncheckedOnce([
      { device: 'SW1', check: 'l3.bgp_down', title: 'BGP session not established', why: none, absent: true },
      { device: 'SW3', check: '*', why: 'no route' },
      { device: 'SW2', check: 'l3.bgp_down', title: 'BGP session not established', why: none, absent: true },
      { device: 'SW2', check: 'l3.old', why: 'refused' },
    ])).toEqual([
      { title: '', devices: ['SW3'], why: 'no route' },
      { title: 'BGP session not established', devices: ['SW1', 'SW2'], why: none },
      { title: 'l3.old', devices: ['SW2'], why: 'refused' },
    ]);
  });

  it('names a break on another equal-cost path than the one listed', () => {
    const hop = (device: string, ok: boolean) => ({ device, inPort: '', outPort: '', checks: [{ what: 'Gi1 up', ok, detail: `${device} Gi1 is ${ok ? 'up' : 'down'}` }] });
    const good = { hops: [hop('SW1', true)], firstBreak: null };
    const bad = { hops: [hop('SW1', true), hop('SW2', false)], firstBreak: 1 };
    const path = { src: 'SW1', dst: 'SW3', hops: good.hops, firstBreak: null, probe: [], note: '', legs: [good, bad] };
    expect(otherBreaks(path)).toEqual([{ leg: 2, device: 'SW2', why: 'SW2 Gi1 is down' }]);
    expect(otherBreaks(null)).toEqual([]);
  });
});

describe('the buttons and the report', () => {
  it('starts each kind of run with its own arguments', () => {
    expect(diagnoseArgs.project()).toEqual({ scope: 'project' });
    expect(diagnoseArgs.link('SW1', 'SW2')).toEqual({ scope: 'devices', targets: ['SW1', 'SW2'] });
    expect(diagnoseArgs.link('SW1', 'SW1')).toEqual({ scope: 'devices', targets: ['SW1'] });
    expect(diagnoseArgs.path('SW1', '192.0.2.9', 443)).toEqual({ scope: 'path', src: 'SW1', dst: '192.0.2.9', port: 443 });
  });

  it('groups findings worst first and asks the chat about the top cause', () => {
    const f = (severity: 'info' | 'warning' | 'critical', device: string) => ({ id: device + severity, check: 'x', title: 't', layer: 'l2' as const, severity, device, says: '', fields: {}, evidence: [] });
    const r = report({ findings: [f('info', 'A'), f('critical', 'B'), f('critical', 'A')], causes: [{ id: 'c', title: 'VLAN 20 is not allowed', severity: 'critical', confidence: 0.9, why: '', findings: [], supporting: [], rulingOut: [] }] });
    const g = bySeverity(r);
    expect(g.map((x) => x.severity)).toEqual(['critical', 'info']);
    expect(g[0]?.findings.map((x) => x.device)).toEqual(['A', 'B']);
    expect(explainPrompt(r)).toContain('VLAN 20 is not allowed');
    expect(explainPrompt(r)).toContain('d1');
  });
});

describe('what an investigation left unknown', () => {
  it('gives each reason once, with every device it holds for, in the order given', () => {
    const gaps = [
      { device: 'SW1', why: 'not asked yet: `show interfaces trunk`' },
      { device: 'CORE', why: 'not reached' },
      { device: 'SW2', why: 'not asked yet: `show interfaces trunk`' },
    ];
    expect(byReason(gaps)).toEqual([
      { why: 'not asked yet: `show interfaces trunk`', devices: ['SW1', 'SW2'] },
      { why: 'not reached', devices: ['CORE'] },
    ]);
    expect(byReason(undefined)).toEqual([]);
  });
});

describe('findingSources', () => {
  const finding = (p: Partial<DiagnoseFinding>): DiagnoseFinding => ({ id: 'f', check: 'c', title: 't', layer: 'l2', severity: 'warning', device: 'SW1', says: 's', fields: {}, evidence: [], ...p });

  it('lists every answer a finding was read from, with its device, command and time', () => {
    const f = finding({
      cites: [
        { device: 'SW1', command: 'show vlan brief', atMs: 1_700_000_000_000, table: 'vlans' },
        { device: 'SW2', command: 'show vlan brief', atMs: 1_700_000_060_000, run: 'earlier' },
        { device: 'SW3', command: 'show ip cef', atMs: 1_700_000_070_000, run: 'col-1', collected: true },
      ],
    });
    expect(findingSources(f)).toEqual([
      { device: 'SW1', command: 'show vlan brief', atMs: 1_700_000_000_000, earlierRun: false },
      { device: 'SW2', command: 'show vlan brief', atMs: 1_700_000_060_000, earlierRun: true },
      { device: 'SW3', command: 'show ip cef', atMs: 1_700_000_070_000, earlierRun: false, collected: true },
    ]);
  });

  it('falls back to the one command a finding was read from when it carries no list', () => {
    expect(findingSources(finding({ command: 'show version', askedMs: 5 }))).toEqual([{ device: 'SW1', command: 'show version', atMs: 5, earlierRun: false }]);
  });

  it('lists nothing for a finding read across devices by a build that did not say where from', () => {
    expect(findingSources(finding({}))).toEqual([]);
  });
});
