import { describe, expect, it } from 'vitest';

import { applyChange, applyInvestigation, chatCostText, clock, deviceNames, isOpen, liveMinutes, nextWaiting } from './investigations';
import { investigationsView, NO_INVESTIGATIONS, type Investigation, type InvestigationChatCost, type InvestigationsChanged, type InvestigationsView } from './ipc';

const inv = (id: string, createdMs: number, state: Investigation['state'] = 'proposed'): Investigation => ({
  id,
  projectId: 'p1',
  proposer: 'An assistant over the AI bridge (example client)',
  source: 'mcp',
  symptom: 'phones get no IP',
  devices: ['SW1', 'SW2'],
  budget: 40,
  used: 0,
  state,
  createdMs,
  deadlineMs: createdMs + 600_000,
  decidedMs: null,
  lastUsedMs: createdMs,
  note: '',
  live: null,
});

describe('clock', () => {
  it('reads minutes and seconds, rounded up', () => {
    expect(clock(60 * 60_000)).toBe('60:00');
    expect(clock(60 * 60_000 - 1)).toBe('60:00');
    expect(clock(59 * 60_000 + 59_000)).toBe('59:59');
    expect(clock(61_000)).toBe('01:01');
    expect(clock(500)).toBe('00:01');
  });
  it('keeps long sessions in minutes', () => {
    expect(clock(480 * 60_000)).toBe('480:00');
  });
  it('stops at zero', () => {
    expect(clock(0)).toBe('00:00');
    expect(clock(-5_000)).toBe('00:00');
  });
});

describe('nextWaiting', () => {
  it('shows the proposal waiting longest', () => {
    const view: InvestigationsView = { ...NO_INVESTIGATIONS, items: [inv('i2', 20), inv('i1', 10)], waiting: ['i1', 'i2'] };
    expect(nextWaiting(view)?.id).toBe('i1');
  });
  it('leaves out a proposal nobody waits on any more, and decided ones', () => {
    const view: InvestigationsView = { ...NO_INVESTIGATIONS, items: [inv('i2', 20, 'approved'), inv('i1', 10)], waiting: ['i2'] };
    expect(nextWaiting(view)).toBeNull();
  });
});

describe('applyInvestigation', () => {
  it('adds a proposal and waits on it', () => {
    const view = applyInvestigation(NO_INVESTIGATIONS, inv('i1', 10));
    expect(view.items.map((i) => i.id)).toEqual(['i1']);
    expect(view.waiting).toEqual(['i1']);
    expect(nextWaiting(view)?.id).toBe('i1');
  });
  it('stops waiting when it lapses, and replaces it in place', () => {
    const proposed = applyInvestigation(applyInvestigation(NO_INVESTIGATIONS, inv('i1', 10)), inv('i2', 20));
    const lapsed = applyInvestigation(proposed, inv('i1', 10, 'timedOut'));
    expect(lapsed.items.map((i) => [i.id, i.state])).toEqual([['i2', 'proposed'], ['i1', 'timedOut']]);
    expect(lapsed.waiting).toEqual(['i2']);
    expect(nextWaiting(lapsed)?.id).toBe('i2');
  });
  it('does not wait on one approved inside a live session', () => {
    const view = applyInvestigation(NO_INVESTIGATIONS, inv('i1', 10, 'approved'));
    expect(view.waiting).toEqual([]);
    expect(nextWaiting(view)).toBeNull();
  });
});

describe('isOpen', () => {
  it('is true only of an approved investigation', () => {
    expect(isOpen('approved')).toBe(true);
    for (const s of ['proposed', 'denied', 'timedOut', 'closed', 'expired'] as const) expect(isOpen(s)).toBe(false);
  });
});

describe('liveMinutes', () => {
  it('takes whole minutes from 1 to 480', () => {
    expect(liveMinutes('60')).toBe(60);
    expect(liveMinutes(' 1 ')).toBe(1);
    expect(liveMinutes('480')).toBe(480);
  });
  it('refuses anything else', () => {
    for (const typed of ['', '0', '481', '1.5', '-3', 'ten']) expect(liveMinutes(typed)).toBeNull();
  });
});

describe('deviceNames', () => {
  it('lists each named device once, across pages, in drawn order', () => {
    const pages = [
      { nodes: [{ type: 'device', data: { label: 'SW1' } }, { type: 'note', data: { label: 'not a device' } }, { type: 'device', data: { label: '' } }] },
      { nodes: [{ type: 'device', data: { label: 'R1' } }, { type: 'device', data: { label: 'sw1' } }] },
    ];
    expect(deviceNames(pages)).toEqual(['SW1', 'R1']);
  });
});

const cost = (over: Partial<InvestigationChatCost> = {}): InvestigationChatCost => ({
  answers: 3,
  priced: 3,
  inputTokens: 12_345,
  outputTokens: 678,
  cacheReadTokens: 0,
  cacheWriteTokens: 0,
  costMicros: 23_400,
  known: 'known',
  shared: 0,
  ...over,
});

describe('chatCostText', () => {
  it('gives the answers, tokens and the cost when every answer is priced', () => {
    expect(chatCostText(cost())).toBe('3 answers, 12.3k tokens in, 678 out · $0.02');
    expect(chatCostText(cost({ answers: 1, priced: 1 }))).toMatch(/^1 answer, /);
  });
  it('says what came from the cache', () => {
    expect(chatCostText(cost({ cacheReadTokens: 10_000, cacheWriteTokens: 1_000 }))).toBe('3 answers, 12.3k tokens in (10.0k read from the cache, 1.0k written to it), 678 out · $0.02');
  });
  it('gives only the known part when some answers have no price, and says how many', () => {
    expect(chatCostText(cost({ known: 'partly', priced: 2, costMicros: 400 }))).toBe('3 answers, 12.3k tokens in, 678 out · at least $0.0004; 1 answer has no known price');
    expect(chatCostText(cost({ known: 'partly', priced: 1, costMicros: 400 }))).toMatch(/at least \$0\.0004; 2 answers have no known price$/);
  });
  it('guesses nothing when no answer has a price', () => {
    const text = chatCostText(cost({ known: 'unknown', priced: 0, costMicros: 0 }));
    expect(text).toBe('3 answers, 12.3k tokens in, 678 out · price not known');
    expect(text).not.toContain('$');
  });
});

describe('applyChange', () => {
  const changed = (over: Partial<InvestigationsChanged>): InvestigationsChanged => ({ what: 'proposed', projectId: 'p1', investigation: null, live: null, ...over });
  const live = { projectId: 'p1', devices: ['SW1'], startedMs: 5, untilMs: 60_005 };

  it('applies an investigation of the open project', () => {
    const view = applyChange(NO_INVESTIGATIONS, changed({ investigation: inv('i1', 10) }), 'p1');
    expect(view.items.map((i) => i.id)).toEqual(['i1']);
    expect(view.waiting).toEqual(['i1']);
    const closed = applyChange(view, changed({ what: 'closed', investigation: inv('i1', 10, 'closed') }), 'p1');
    expect(closed.items[0]?.state).toBe('closed');
    expect(closed.waiting).toEqual([]);
  });
  it('closes the dialog for a proposal withdrawn before a decision', () => {
    const waiting = applyChange(NO_INVESTIGATIONS, changed({ investigation: inv('i1', 10) }), 'p1');
    expect(nextWaiting(waiting)?.id).toBe('i1');
    const withdrawn = applyChange(waiting, changed({ what: 'withdrawn', investigation: inv('i1', 10, 'withdrawn') }), 'p1');
    expect(nextWaiting(withdrawn)).toBeNull();
    expect(withdrawn.items[0]?.state).toBe('withdrawn');
    expect(isOpen('withdrawn')).toBe(false);
  });
  it('leaves another project’s change alone', () => {
    expect(applyChange(NO_INVESTIGATIONS, changed({ what: 'expired', projectId: 'p2', investigation: { ...inv('i9', 1, 'expired'), projectId: 'p2' } }), 'p1')).toBe(NO_INVESTIGATIONS);
    expect(applyChange(NO_INVESTIGATIONS, changed({ investigation: inv('i1', 10) }), null)).toBe(NO_INVESTIGATIONS);
  });
  it('starts and ends the live session', () => {
    const on = applyChange(NO_INVESTIGATIONS, changed({ what: 'liveStarted', live }), 'p1');
    expect(on.live).toEqual(live);
    expect(applyChange(on, changed({ what: 'liveEnded', live }), 'p1').live).toBeNull();
    expect(applyChange(on, changed({ what: 'liveStopped', live }), 'p1').live).toBeNull();
    expect(applyChange(on, changed({ what: 'liveStopped', live: { ...live, startedMs: 1 } }), 'p1').live).toEqual(live);
  });
  it('keeps the summaries until the list is read again', () => {
    const view: InvestigationsView = { ...NO_INVESTIGATIONS, summaries: { i1: { id: 'i1', used: 1, budget: 40, chat: cost(), external: false } } };
    expect(applyChange(view, changed({ what: 'used', investigation: inv('i1', 10, 'approved') }), 'p1').summaries).toEqual(view.summaries);
  });
});

describe('investigationsView', () => {
  it('reads a view from before costs were sent as having none', () => {
    const v = investigationsView({ items: [inv('i1', 1)], live: null, waiting: [] });
    expect(v.summaries).toEqual({});
    expect(v.chatTotal).toBeNull();
    expect(investigationsView(null)).toEqual(NO_INVESTIGATIONS);
    expect(investigationsView({ summaries: [] as never }).summaries).toEqual({});
  });
});
