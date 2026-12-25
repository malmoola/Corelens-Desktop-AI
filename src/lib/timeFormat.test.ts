import { describe, expect, it } from 'vitest';
import { formatClock, formatDay, formatTime, isLocalFormat, zoneLabel, withTimes } from './timeFormat';

// 2026-08-31T14:30:07Z
const t = Date.UTC(2026, 7, 31, 14, 30, 7);

describe('formatTime', () => {
  it('writes a Zulu DTG', () => {
    expect(formatTime(t, 'dtg-zulu')).toBe('311430:07Z AUG 26');
  });

  it('writes a local DTG marked L, not pretending to be Zulu', () => {
    const s = formatTime(t, 'dtg-local');
    expect(s).toContain('L ');
    expect(s).not.toContain('Z ');
  });

  it('writes a plain 24-hour clock with the date', () => {
    const s = formatTime(t, 'local-24');
    expect(s).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
  });

  it('writes a 12-hour clock with AM or PM', () => {
    const s = formatTime(t, 'local-12');
    expect(s).toMatch(/(AM|PM)$/);
    expect(s).not.toMatch(/ 0\d:/); // no zero-padded 12-hour hour
  });

  it('drops seconds when they are not wanted', () => {
    expect(formatTime(t, 'dtg-zulu', false)).toBe('311430Z AUG 26');
    expect(formatTime(t, 'local-24', false)).toMatch(/\d{2}:\d{2}$/);
  });

  it('says so plainly when there is no time', () => {
    expect(formatTime(Number.NaN, 'local-24')).toBe('—');
  });

  it('knows which formats follow the machine and which do not', () => {
    expect(isLocalFormat('dtg-zulu')).toBe(false);
    expect(isLocalFormat('dtg-local')).toBe(true);
    expect(isLocalFormat('local-24')).toBe(true);
  });
});

describe('the time of day alone', () => {
  it('is the clock of a Zulu DTG, with its zone letter', () => {
    expect(formatClock(t, 'dtg-zulu')).toBe('1430:07Z');
    expect(formatClock(t, 'dtg-zulu', false)).toBe('1430Z');
  });

  it('is marked L in the machine\'s own zone', () => {
    expect(formatClock(t, 'dtg-local')).toMatch(/^\d{4}:07L$/);
    expect(formatClock(t, 'dtg-local', false)).toMatch(/^\d{4}L$/);
  });

  it('is a plain clock for the two local forms', () => {
    expect(formatClock(t, 'local-24')).toMatch(/^\d{2}:\d{2}:07$/);
    expect(formatClock(t, 'local-24', false)).toMatch(/^\d{2}:\d{2}$/);
    expect(formatClock(t, 'local-12')).toMatch(/^(1[0-2]|[1-9]):\d{2}:07 (AM|PM)$/);
  });

  it('is the end of the whole timestamp of the same instant', () => {
    // The clock is never a different time from the one the full form writes.
    expect(formatTime(t, 'local-24').endsWith(formatClock(t, 'local-24'))).toBe(true);
    expect(formatTime(t, 'local-12').endsWith(formatClock(t, 'local-12'))).toBe(true);
    expect(formatTime(t, 'local-24', false).endsWith(formatClock(t, 'local-24', false))).toBe(true);
  });

  it('says so plainly when there is no time', () => {
    expect(formatClock(Number.NaN, 'dtg-zulu')).toBe('—');
  });
});

describe('the day alone', () => {
  it('is the day, month and year of a Zulu DTG', () => {
    expect(formatDay(t, 'dtg-zulu')).toBe('31 AUG 26');
    // Late in the evening in Zulu is still that day in Zulu, whatever the machine's zone.
    expect(formatDay(Date.UTC(2026, 7, 31, 23, 59, 59), 'dtg-zulu')).toBe('31 AUG 26');
  });

  it('is the machine\'s own day for the local forms', () => {
    expect(formatDay(t, 'dtg-local')).toMatch(/^\d{2} [A-Z]{3} 26$/);
    expect(formatDay(t, 'local-24')).toMatch(/^2026-0[89]-\d{2}$/);
    expect(formatDay(t, 'local-12')).toBe(formatDay(t, 'local-24'));
    // The same day the whole timestamp starts with.
    expect(formatTime(t, 'local-24').startsWith(formatDay(t, 'local-24'))).toBe(true);
  });

  it('says so plainly when there is no day', () => {
    expect(formatDay(Number.NaN, 'local-24')).toBe('—');
  });
});

describe('zoneLabel', () => {
  it('always names an offset, so no one has to guess the zone', () => {
    expect(zoneLabel(t)).toMatch(/UTC[+\u2212]\d{2}:\d{2}/);
  });
});

describe('a time inside a sentence from the backend', () => {
  it('is written as the setting has it, and nothing else is touched', () => {
    const said = 'No ARP entry of the run of 2026-12-25 11:36:47 UTC is 192.0.2.9, read at 2026-12-25 11:36:50 UTC.';
    expect(withTimes(said, 'dtg-zulu')).toBe('No ARP entry of the run of 251136:47Z DEC 26 is 192.0.2.9, read at 251136:50Z DEC 26.');
    const at = Date.UTC(2026, 11, 25, 11, 36, 47);
    expect(withTimes('read at 2026-12-25 11:36:47 UTC', 'local-12')).toBe(`read at ${formatTime(at, 'local-12', true)}`);
    expect(withTimes('version 2026-12-25 of 192.0.2.9', 'dtg-zulu')).toBe('version 2026-12-25 of 192.0.2.9');
  });
});
