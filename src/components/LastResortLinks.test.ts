import { describe, expect, it } from 'vitest';

import { parseManualLinks, patternProblem } from './LastResortLinks';

describe('links discovery cannot see', () => {
  it('reads a stored list of links and nothing else', () => {
    expect(parseManualLinks('[{"a":"SW1","aPort":"Gi1/0/1","b":"SW2","bPort":"Gi1/0/2"}]')).toEqual([{ a: 'SW1', aPort: 'Gi1/0/1', b: 'SW2', bPort: 'Gi1/0/2' }]);
    expect(parseManualLinks('[{"a":"SW1"}]')).toEqual([]);
    expect(parseManualLinks('not json')).toEqual([]);
    expect(parseManualLinks('{"a":"SW1"}')).toEqual([]);
    expect(parseManualLinks(undefined)).toEqual([]);
  });

  it('takes a pattern only with a device group and a port group', () => {
    expect(patternProblem('')).toBeNull();
    expect(patternProblem('^TO (?P<device>\\S+) (?P<port>\\S+)')).toBeNull();
    expect(patternProblem('^TO (?<device>\\S+) (?<port>\\S+)')).toBeNull();
    expect(patternProblem('^TO (\\S+) (\\S+)')).toMatch(/needs a \(\?P<device>/);
    expect(patternProblem('^TO (?P<device>[')).toMatch(/not a regular expression/);
  });

  it('takes the inline flags the matching engine takes, such as (?i)', () => {
    expect(patternProblem('(?i)^to (?P<device>\\S+) (?P<port>\\S+)')).toBeNull();
    expect(patternProblem('^(?i:to) (?P<device>\\S+) (?P<port>\\S+)')).toBeNull();
    expect(patternProblem('(?i)^to (?P<device>[')).toMatch(/not a regular expression/);
  });
});
