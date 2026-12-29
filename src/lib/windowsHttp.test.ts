import { describe, expect, it } from 'vitest';

import { httpAllowed, httpServers, withHttp } from './windowsHttp';

describe('the servers allowed unencrypted HTTP', () => {
  it('allows none until one is listed, and only the one listed', () => {
    expect(httpAllowed(undefined, '192.0.2.10')).toBe(false);
    expect(httpAllowed('', '192.0.2.10')).toBe(false);
    const one = withHttp(undefined, '192.0.2.10', true);
    expect(one).toBe('["192.0.2.10"]');
    expect(httpAllowed(one, '192.0.2.10')).toBe(true);
    expect(httpAllowed(one, '192.0.2.1')).toBe(false);
    expect(httpAllowed(one, '192.0.2.100')).toBe(false);
    expect(httpAllowed(one, '')).toBe(false);
  });

  it('matches a name whatever its case and keeps one entry for it', () => {
    const one = withHttp(null, 'srv1.example.test', true);
    expect(httpAllowed(one, 'SRV1.example.test ')).toBe(true);
    expect(httpServers(withHttp(one, 'SRV1.EXAMPLE.TEST', true))).toHaveLength(1);
  });

  it('takes one server out and leaves the others, and stores nothing when none is left', () => {
    const two = withHttp(withHttp(null, '192.0.2.10', true), '192.0.2.11', true);
    const left = withHttp(two, '192.0.2.10', false);
    expect(httpServers(left)).toEqual(['192.0.2.11']);
    expect(withHttp(left, '192.0.2.11', false)).toBeNull();
    expect(withHttp(null, '  ', true)).toBeNull();
  });

  it('reads a setting that is not a list of addresses as allowing nothing', () => {
    for (const bad of ['true', '"192.0.2.10"', '{"192.0.2.10":true}', 'not json', '[1, null, true]']) {
      expect(httpServers(bad)).toEqual([]);
      expect(httpAllowed(bad, '192.0.2.10')).toBe(false);
    }
  });
});
