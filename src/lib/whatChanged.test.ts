import { describe, expect, it } from 'vitest';

import type { WhatChanged } from './ipc';
import { answerFacts, historyCiteLabel, whatChangedQuestion } from './whatChanged';

describe('what changed since it last worked, as a question', () => {
  const cite = (when: string) => ({ device: 'DIST-1', command: 'show interfaces trunk', at: 1, when });
  const answer: WhatChanged = {
    op: 'what_changed',
    before: { run: 'col-1', source: 'live', started: '2025-08-24 01:46:40 UTC', times: "Corelens's clock when each reply arrived", chosen: 'knownGood', note: 'working before the window' },
    after: { run: 'col-2', source: 'live', started: '2025-08-25 01:46:40 UTC', times: "Corelens's clock when each reply arrived" },
    scope: 'all',
    citedTo: 'command',
    counts: [],
    groups: [{ rank: 'all', label: 'Every device either run collected', devices: [], changes: [], facts: [
      { device: 'DIST-1', table: 'trunk', key: 'Po13', change: 'changed', columns: [{ column: 'allowed_vlans', before: '10,20,30', after: '10,20' }], before: [cite('2025-08-24 01:46:52 UTC')], after: [cite('2025-08-25 01:46:52 UTC')] },
    ] }],
    notVisited: [],
    coverage: [],
    withheld: [],
    shown: 1,
    total: 3,
  };
  it('names both runs and how the earlier one was chosen', () => {
    const q = whatChangedQuestion(answer);
    expect(q).toContain('collection run col-2');
    expect(q).toContain('compared with run col-1, the newest earlier run marked as working ("working before the window")');
  });
  it('carries each fact with the command and time behind each side, and says how many are left out', () => {
    const q = whatChangedQuestion(answer);
    expect(q).toContain('DIST-1 trunk Po13: changed (allowed_vlans: 10,20,30 -> 10,20)');
    expect(q).toContain('before: DIST-1 "show interfaces trunk" at 2025-08-24 01:46:52 UTC; after: DIST-1 "show interfaces trunk" at 2025-08-25 01:46:52 UTC');
    expect(q).toContain('and 2 more facts and changes not listed');
  });
  it('says a named run was named, not marked', () => {
    expect(whatChangedQuestion({ ...answer, before: { ...answer.before, chosen: 'named', note: undefined } })).toContain('compared with run col-1, the run named to compare with;');
  });
  it('lists the facts of every group and labels a cite', () => {
    expect(answerFacts(answer)).toHaveLength(1);
    expect(historyCiteLabel(cite('t0'), 'reply time')).toEqual({ text: 'DIST-1 · show interfaces trunk', title: 'DIST-1: show interfaces trunk · t0 (reply time)' });
  });
});
