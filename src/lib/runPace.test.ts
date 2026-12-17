import { describe, expect, it } from 'vitest';
import { collectorPace, DEFAULT_PACE, PACE_CHOICES, paceFromSetting, paceToSetting } from './runPace';

describe('a run pace kept with its project', () => {
  it('is the default when nothing, or nothing readable, was kept', () => {
    expect(paceFromSetting(null)).toEqual(DEFAULT_PACE);
    expect(paceFromSetting('')).toEqual(DEFAULT_PACE);
    expect(paceFromSetting('not json')).toEqual(DEFAULT_PACE);
    expect(paceFromSetting('[1,2]')).toEqual(DEFAULT_PACE);
  });

  it('keeps nothing for the default and comes back as it was set', () => {
    expect(paceToSetting(DEFAULT_PACE)).toBeNull();
    const set = { ...DEFAULT_PACE, concurrency: 16, sessionRetries: 2, loginGapSecs: 5, jumpGapSecs: 2, commandPauseMs: 250 };
    expect(paceFromSetting(paceToSetting(set))).toEqual(set);
  });

  it('holds every value to what the form could ask for, and drops what is not a number', () => {
    const read = paceFromSetting(JSON.stringify({
      concurrency: 500, perHostTimeoutSecs: 1, retries: -2, sessionRetries: 9,
      loginGapSecs: 3600, jumpGapSecs: '5', commandPauseMs: 99999, password: 'not-kept',
    }));
    expect(read).toEqual({
      concurrency: 32, perHostTimeoutSecs: 30, retries: 0, sessionRetries: 3,
      loginGapSecs: 60, jumpGapSecs: 0, commandPauseMs: 5000,
    });
    expect(Object.keys(read)).not.toContain('password');
  });

  it('offers the default among each control\'s choices', () => {
    for (const [key, choices] of Object.entries(PACE_CHOICES)) {
      expect(choices as readonly number[]).toContain(DEFAULT_PACE[key as keyof typeof DEFAULT_PACE]);
    }
  });

  it('sends the collector only what differs from a run of before', () => {
    expect(collectorPace(DEFAULT_PACE)).toEqual({});
    expect(collectorPace({ ...DEFAULT_PACE, sessionRetries: 1, commandPauseMs: 500 })).toEqual({ sessionRetries: 1, commandPauseMs: 500 });
  });
});
