import { describe, expect, it } from 'vitest';

import { applyInvestigation, clock, deviceNames, isOpen, liveMinutes, nextWaiting } from './investigations';
import { NO_INVESTIGATIONS, type Investigation, type InvestigationsView } from './ipc';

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
    const view: InvestigationsView = { items: [inv('i2', 20), inv('i1', 10)], live: null, waiting: ['i1', 'i2'] };
    expect(nextWaiting(view)?.id).toBe('i1');
  });
  it('leaves out a proposal nobody waits on any more, and decided ones', () => {
    const view: InvestigationsView = { items: [inv('i2', 20, 'approved'), inv('i1', 10)], live: null, waiting: ['i2'] };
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
