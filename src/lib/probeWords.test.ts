import { describe, expect, it } from 'vitest';

import { missedInWords, resultOf } from './probeWords';
import type { Probe } from '../types/domain';

const probe = (over: Partial<Probe>): Probe => ({ id: 'a', name: 'Management', kind: 'tcp', enabled: true, isPrimary: true, ...over }) as Probe;

describe('a check in words', () => {
  it('counts misses against the threshold only until it is reached', () => {
    expect(missedInWords({ consecutiveFailures: 1, failureThreshold: 3 })).toBe('1 of 3 failures');
    expect(missedInWords({ consecutiveFailures: 25, failureThreshold: 2 })).toBe('failed 25 times in a row');
    expect(missedInWords({ consecutiveFailures: 1, failureThreshold: 1 })).toBe('failed once');
  });

  it('names the check that speaks for a device when it is not the primary one', () => {
    const first = probe({});
    const second = probe({ id: 'b', name: 'Web page', isPrimary: false });
    expect(resultOf(second, [first, second], 'Connection refused')).toBe('Web page: Connection refused');
    expect(resultOf(first, [first, second], 'Connected')).toBe('Connected');
    expect(resultOf(probe({ id: 'b', name: ' ', isPrimary: false }), [first], 'Connection refused')).toBe('TCP: Connection refused');
  });
});
