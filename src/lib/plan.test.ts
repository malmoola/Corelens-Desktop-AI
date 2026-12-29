import { describe, expect, it } from 'vitest';

import type { Plan, PlanStep } from './ipc';
import { namesToType, partsOf, planReport } from './plan';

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

  it('reports every step with pass or fail', () => {
    const text = planReport(plan([step({ status: 'done' }), step({ status: 'failed', message: 'it did | not show' })]));
    expect(text).toContain('| 1 | FW-1 | Make the profile | passed |');
    expect(text).toContain('failed: it did \\| not show');
    expect(text).toContain('Approved.');
  });
});
