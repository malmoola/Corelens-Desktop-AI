import { describe, expect, it } from 'vitest';

import type { Plan, PlanStep } from './ipc';
import { namesToType, partsOf, planReport, remindsToCloseAccess } from './plan';

const step = (over: Partial<PlanStep>): PlanStep => ({
  target: 'FW-1', title: 'Make the profile', kind: 'config', commands: ['set a 1'], check: [], expect: [], undo: [], undo_note: '',
  source: 'guide.md, Step 1', sent: false, status: 'pending', partNo: 0, warnings: [], repair: false, before: '', output: '', message: '', changeId: '', ...over,
});
const plan = (steps: PlanStep[]): Plan => ({
  id: 'plan-1', projectId: 'p1', proposer: 'chat', title: 'Example job', reason: 'asked for', status: 'done', createdMs: 0, deadlineMs: 0,
  steps, constraints: [], decisions: ['Approved.'], pause: true, slots: [], note: '',
});

describe('a plan on its card', () => {
  it('is shown in the parts it is run in, each step under its own number', () => {
    const parts = partsOf(plan([step({ part: 'Part A' }), step({ part: 'Part A' }), step({ part: 'Part B', partNo: 1 })]));
    expect(parts.map((p) => [p.name, p.steps.map((s) => s.n)])).toEqual([['Part A', [1, 2]], ['Part B', [3]]]);
  });

  it('asks for the name of each device a line could cut off, once', () => {
    const warnings = [{ command: 'x', risk: 'y' }];
    expect(namesToType(plan([step({ warnings }), step({ warnings, target: 'fw-1' }), step({ target: 'DC-1' })]))).toEqual(['FW-1']);
  });

  it('says in the report how a Windows step reached its server', () => {
    const text = planReport(plan([
      step({ target: 'DC-1', kind: 'windows', transport: 'http' }),
      step({ target: 'DC-2', kind: 'windows', transport: 'https' }),
      step({}),
    ]));
    expect(text).toContain('Goes to DC-1 over unencrypted HTTP (port 5985)');
    expect(text).toContain('can capture the login attempt');
    expect(text.match(/over HTTPS \(port 5986\)/g)).toHaveLength(1);
    expect(text.match(/unencrypted HTTP/g)).toHaveLength(1);
  });

  it('reminds to close a Windows server once its plan has ended, and only then', () => {
    const onServer = [step({ target: 'DC-1', kind: 'windows', transport: 'https' }), step({})];
    for (const status of ['done', 'stopped', 'takenBack', 'interrupted'] as const) {
      expect(remindsToCloseAccess({ ...plan(onServer), status }), status).toBe(true);
      expect(remindsToCloseAccess({ ...plan([step({})]), status }), status).toBe(false);
    }
    for (const status of ['pending', 'running', 'review', 'repair', 'denied', 'timedOut'] as const) {
      expect(remindsToCloseAccess({ ...plan(onServer), status }), status).toBe(false);
    }
  });

  it('reports every step with pass or fail', () => {
    const text = planReport(plan([step({ status: 'done' }), step({ status: 'failed', message: 'it did | not show' })]));
    expect(text).toContain('| 1 | FW-1 | Make the profile | passed |');
    expect(text).toContain('failed: it did \\| not show');
    expect(text).toContain('Approved.');
  });
});
