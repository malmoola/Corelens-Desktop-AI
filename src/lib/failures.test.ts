import { describe, expect, it } from 'vitest';

import { failureAddresses, failureAdvice, failureGroups, failureHeading, reasonWithoutAddress } from './failures';

describe('reasonWithoutAddress', () => {
  it('drops an address the reason repeats at the front', () => {
    expect(reasonWithoutAddress('192.168.77.112', '192.168.77.112 rejected the credentials')).toBe(
      'rejected the credentials',
    );
  });

  it('leaves a reason that names the host mid-sentence alone', () => {
    // Cutting the value out of the middle would leave ":22: connection refused".
    const reason = 'could not reach 192.168.77.9:22: connection refused';
    expect(reasonWithoutAddress('192.168.77.9', reason)).toBe(reason);
  });

  it('does not strip a host that is only a prefix of a longer one', () => {
    // Without a boundary check this returns "1 rejected the credentials".
    const reason = '192.168.77.11 rejected the credentials';
    expect(reasonWithoutAddress('192.168.77.1', reason)).toBe(reason);
  });

  it('keeps the reason when nothing would be left', () => {
    expect(reasonWithoutAddress('10.0.0.1', '10.0.0.1')).toBe('10.0.0.1');
  });

  it('is a no-op without an address', () => {
    expect(reasonWithoutAddress('', 'timed out')).toBe('timed out');
  });
});

describe('failureGroups', () => {
  it('groups the collector\'s failures by the one sentence each cause has, in the order first met', () => {
    const groups = failureGroups([
      { address: '192.0.2.11', reason: 'the login was refused' },
      { address: '192.0.2.12', reason: 'a command timed out and the session closed' },
      { address: '192.0.2.13', reason: 'the login was refused' },
    ]);
    expect(groups.map((g) => [g.heading, g.failures.map((f) => f.address)])).toEqual([
      ['The login was refused', ['192.0.2.11', '192.0.2.13']],
      ['A command timed out and the session closed', ['192.0.2.12']],
    ]);
    // The heading is the reason: a device's line need not say it again.
    expect(groups.every((g) => !g.reasonPerDevice && g.advice === '')).toBe(true);
    expect(new Set(groups.map((g) => g.key)).size).toBe(2);
  });

  it('groups the classic crawler\'s by the kind it names, with the advice for it and each device\'s own reason kept', () => {
    const groups = failureGroups([
      { address: '192.0.2.21', reason: '192.0.2.21 did not answer within 8s', kind: 'unreachable' },
      { address: '192.0.2.22', reason: '192.0.2.22 rejected the credentials', kind: 'auth-rejected' },
      { address: '192.0.2.23', reason: '192.0.2.23 did not answer within 8s', kind: 'unreachable' },
    ]);
    expect(groups.map((g) => [g.heading, g.failures.length])).toEqual([
      [failureHeading('unreachable'), 2],
      [failureHeading('auth-rejected'), 1],
    ]);
    expect(groups[0]!.advice).toBe(failureAdvice('unreachable'));
    expect(groups.every((g) => g.reasonPerDevice)).toBe(true);
  });

  it('tells a refused enable password from a refused login', () => {
    const groups = failureGroups([
      { address: '192.0.2.21', reason: '192.0.2.21 took the login and refused the enable password', kind: 'enable-refused' },
      { address: '192.0.2.22', reason: '192.0.2.22 rejected the credentials', kind: 'auth-rejected' },
      { address: '192.0.2.23', reason: '192.0.2.23 took the login and asks for an enable password, and none was given', kind: 'enable-missing' },
    ]);
    expect(groups.map((g) => g.heading)).toEqual(['Enable password refused', 'Credentials refused', 'Enable password needed']);
    expect(groups[2]!.advice).toMatch(/none was given/);
    expect(groups[0]!.advice).toMatch(/the login itself is right/);
  });

  it('keeps a kind apart from a sentence that reads the same', () => {
    const groups = failureGroups([
      { address: '192.0.2.31', reason: 'could not be reached', kind: 'other' },
      { address: '192.0.2.32', reason: 'could not be reached' },
    ]);
    expect(groups).toHaveLength(2);
  });

  it('does not let the address a reason starts with split a cause into one group a device', () => {
    const groups = failureGroups([
      { address: '192.0.2.41', reason: '192.0.2.41 the login was refused' },
      { address: '192.0.2.42', reason: '192.0.2.42 the login was refused' },
    ]);
    expect(groups).toHaveLength(1);
    expect(groups[0]!.heading).toBe('The login was refused');
  });

  it('has a heading for a failure that gave no reason at all', () => {
    const groups = failureGroups([{ address: '192.0.2.51', reason: '' }]);
    expect(groups.map((g) => g.heading)).toEqual([failureHeading(undefined)]);
  });

  it('is empty for a run where nothing failed', () => {
    expect(failureGroups([])).toEqual([]);
  });
});

describe('failureAddresses', () => {
  it('gives each address once, in the order they failed', () => {
    expect(failureAddresses([{ address: '192.0.2.12' }, { address: ' 192.0.2.11 ' }, { address: '192.0.2.12' }, { address: '' }])).toEqual(['192.0.2.12', '192.0.2.11']);
  });
});
