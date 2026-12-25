import { describe, expect, it } from 'vitest';
import { dtg, dtgClock, dtgDay, spanOf } from './dtg';

describe('dtg', () => {
  // 2026-08-31T14:30:07Z
  const t = Date.UTC(2026, 7, 31, 14, 30, 7);

  it('renders a Zulu date-time group', () => {
    expect(dtg(t)).toBe('311430Z AUG 26');
  });

  it('carries seconds when a state can change inside a minute', () => {
    expect(dtg(t, { seconds: true })).toBe('311430:07Z AUG 26');
  });

  it('pads a single-digit day and hour', () => {
    expect(dtg(Date.UTC(2026, 0, 3, 4, 5, 0))).toBe('030405Z JAN 26');
  });

  it('marks the local zone with L rather than pretending it is Zulu', () => {
    expect(dtg(t, { local: true }).endsWith('26')).toBe(true);
    expect(dtg(t, { local: true })).toContain('L ');
  });

  it('says so plainly when there is no time', () => {
    expect(dtg(Number.NaN)).toBe('—');
  });
});

describe('the parts of a date-time group', () => {
  // 2026-08-31T14:30:07Z
  const t = Date.UTC(2026, 7, 31, 14, 30, 7);

  it('writes the time of day alone, with its zone letter', () => {
    expect(dtgClock(t)).toBe('1430Z');
    expect(dtgClock(t, { seconds: true })).toBe('1430:07Z');
    expect(dtgClock(Date.UTC(2026, 0, 3, 4, 5, 9), { seconds: true })).toBe('0405:09Z');
    expect(dtgClock(t, { local: true })).toMatch(/^\d{4}L$/);
  });

  it('writes the day alone', () => {
    expect(dtgDay(t)).toBe('31 AUG 26');
    expect(dtgDay(Date.UTC(2026, 0, 3, 4, 5, 0))).toBe('03 JAN 26');
    expect(dtgDay(t, { local: true })).toMatch(/^\d{2} [A-Z]{3} 26$/);
  });

  it('is the group taken apart, never another instant', () => {
    // Day, then clock and zone, then month and year: the two parts hold
    // everything the whole group does.
    const [day, month, year] = dtgDay(t).split(' ');
    expect(`${day}${dtgClock(t, { seconds: true })} ${month} ${year}`).toBe(dtg(t, { seconds: true }));
  });

  it('says so plainly when there is no time', () => {
    expect(dtgClock(Number.NaN)).toBe('—');
    expect(dtgDay(Number.NaN)).toBe('—');
  });
});

describe('spanOf', () => {
  it('reads in the units the operator uses', () => {
    expect(spanOf(0, 7_000)).toBe('7s');
    expect(spanOf(0, 13_000)).toBe('13s');
    expect(spanOf(0, 60_000)).toBe('1m');
    expect(spanOf(0, 3_580_000)).toBe('59m 40s');
    expect(spanOf(0, 3_600_000)).toBe('1h');
    expect(spanOf(0, 5_400_000)).toBe('1h 30m');
  });
});
