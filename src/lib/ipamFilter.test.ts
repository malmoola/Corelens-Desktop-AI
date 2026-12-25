import { describe, expect, it } from 'vitest';

import { toValue, type IpamAddress } from './ipam';
import { asksWhenSeen, matchesFilter, parseFilter } from './ipamFilter';

const addr = (a: Partial<IpamAddress>): IpamAddress =>
  ({ address: '192.0.2.10', value: 0, label: 'CORE-SW1', source: 'typed', vrfId: 'default', ...a }) as IpamAddress;

const keep = (a: IpamAddress, q: string) => matchesFilter(a, parseFilter(q));

describe('filtering the register', () => {
  it('an empty filter keeps everything', () => {
    expect(keep(addr({}), '')).toBe(true);
    expect(keep(addr({}), '   ')).toBe(true);
  });

  it('a bare word searches everything a person might remember', () => {
    const a = addr({ hostname: 'core-sw1', owner: 'Network', note: 'top of rack' });
    expect(keep(a, 'core')).toBe(true);
    expect(keep(a, 'rack')).toBe(true);
    expect(keep(a, 'network')).toBe(true);
    expect(keep(a, '192.0.2')).toBe(true);
    expect(keep(a, 'nothing-like-this')).toBe(false);
  });

  it('every term must match, because that is what typing two means', () => {
    const a = addr({ vlan: '14', kind: 'reserved' });
    expect(keep(a, 'vlan:14 kind:reserved')).toBe(true);
    expect(keep(a, 'vlan:14 kind:in-use')).toBe(false);
  });

  it('a tag matches exactly, so an exclusion can be trusted', () => {
    const a = addr({ tags: ['core-switches'] });
    expect(keep(a, 'tag:core-switches')).toBe(true);
    // `core` must not match `core-switches`, or -tag:core would quietly
    // exclude things it was never asked to.
    expect(keep(a, 'tag:core')).toBe(false);
  });

  it('finds a pool by any address in it', () => {
    const pool = addr({ address: '203.0.112.10', value: toValue('203.0.112.10')!, to: '203.0.113.250', toValue: toValue('203.0.113.250')! });
    for (const q of ['203.0.113.77', 'address:203.0.113.77', '203.0.113.250', '-203.0.113.251']) expect(keep(pool, q), q).toBe(true);
    for (const q of ['203.0.113.251', 'address:203.0.112.9', '-203.0.113.77']) expect(keep(pool, q), q).toBe(false);
  });

  it('a leading minus excludes', () => {
    const tagged = addr({ tags: ['decommissioned'] });
    const plain = addr({});
    expect(keep(tagged, '-tag:decommissioned')).toBe(false);
    expect(keep(plain, '-tag:decommissioned')).toBe(true);
  });

  it('finds what a crawl saw rather than what was typed', () => {
    expect(keep(addr({ source: 'crawled' }), 'source:crawled')).toBe(true);
    expect(keep(addr({ source: 'typed' }), 'source:crawled')).toBe(false);
    expect(keep(addr({ source: 'typed' }), '-source:crawled')).toBe(true);
  });

  it('an unknown field is treated as text, not as an error', () => {
    const a = addr({ note: 'printer:2f on the landing' });
    expect(keep(a, 'printer:2f')).toBe(true);
    expect(parseFilter('printer:2f')).toEqual([{ field: null, value: 'printer:2f', negated: false }]);
  });

  it('a quoted value may contain a space', () => {
    const a = addr({ owner: 'Network Team' });
    expect(keep(a, 'owner:"network team"')).toBe(true);
    expect(parseFilter('owner:"network team"')).toEqual([
      { field: 'owner', value: 'network team', negated: false },
    ]);
  });

  it('matching ignores case on both sides', () => {
    expect(keep(addr({ tags: ['PCI'.toLowerCase()] }), 'TAG:pci')).toBe(true);
    expect(keep(addr({ hostname: 'CORE-SW1' }), 'core-sw1')).toBe(true);
  });

  it('an address with no tags is not matched by any tag term', () => {
    expect(keep(addr({}), 'tag:anything')).toBe(false);
    expect(keep(addr({}), '-tag:anything')).toBe(true);
  });
});

describe('where, whose, which device, and the operator\'s own fields', () => {
  const fields = [
    { id: 'f1', name: 'Circuit ID', type: 'text' as const, on: ['address' as const] },
    { id: 'f2', name: 'Tier', type: 'choice' as const, choices: ['gold', 'silver'], on: ['address' as const] },
  ];
  const hq = addr({
    address: '192.0.2.5',
    site: { name: 'HQ', from: 'own' },
    tenant: { name: 'Finance', from: 'subnet' },
    deviceLabel: 'LAB-SW-A',
    custom: { f1: 'CKT-100-A', f2: 'gold' },
  });
  const branch = addr({ address: '192.0.2.6', site: { name: 'HQ Annex', from: 'subnet' }, custom: { f2: 'silver' } });
  const find = (q: string, a: IpamAddress) => matchesFilter(a, parseFilter(q, fields));

  it('narrows by site and tenant exactly, so an exclusion can be trusted', () => {
    expect(find('site:hq', hq)).toBe(true);
    // "HQ Annex" is not HQ. If it were, `-site:hq` would quietly hide it.
    expect(find('site:hq', branch)).toBe(false);
    expect(find('site:"hq annex"', branch)).toBe(true);
    expect(find('tenant:finance', hq)).toBe(true);
    expect(find('-tenant:finance', branch)).toBe(true);
  });

  it('narrows by device by any part of its name', () => {
    expect(find('device:sw-a', hq)).toBe(true);
    expect(find('device:sw-a', branch)).toBe(false);
  });

  it('knows each custom field by its own name', () => {
    expect(find('circuit-id:ckt-100', hq)).toBe(true);
    // A choice is exact, like a tag.
    expect(find('tier:gold', hq)).toBe(true);
    expect(find('tier:gol', hq)).toBe(false);
    expect(find('-tier:gold', branch)).toBe(true);
  });

  it('a bare word finds the site, tenant, device and field values too', () => {
    expect(find('finance', hq)).toBe(true);
    expect(find('ckt-100', hq)).toBe(true);
    expect(find('lab-sw-a', hq)).toBe(true);
  });

  it('without the field definitions, a custom name is just a word', () => {
    // The old rule, unchanged: an unknown field is text, not an error.
    expect(matchesFilter(hq, parseFilter('tier:gold'))).toBe(false);
  });
});

describe('when an address was last seen', () => {
  const DAY = 86_400_000;
  const now = 100 * DAY;
  const seen = { now, lastSeen: new Map([['192.0.2.10', now - 2 * DAY], ['192.0.2.11', now - 40 * DAY]]) };
  const at = (address: string, q: string) => matchesFilter(addr({ address }), parseFilter(q), seen);

  it('seen:<30d keeps what a kept run heard in the last thirty days', () => {
    expect(at('192.0.2.10', 'seen:<30d')).toBe(true);
    expect(at('192.0.2.11', 'seen:<30d')).toBe(false);
    expect(at('192.0.2.12', 'seen:<30d')).toBe(false);
  });

  it('seen:>30d keeps what has been quiet longer than that, or was never heard', () => {
    expect(at('192.0.2.10', 'seen:>30d')).toBe(false);
    expect(at('192.0.2.11', 'seen:>30d')).toBe(true);
    expect(at('192.0.2.12', 'seen:>30d')).toBe(true);
  });

  it('takes hours and weeks, and never', () => {
    expect(at('192.0.2.10', 'seen:<1w')).toBe(true);
    expect(at('192.0.2.10', 'seen:<24h')).toBe(false);
    expect(at('192.0.2.12', 'seen:never')).toBe(true);
    expect(at('192.0.2.10', 'seen:never')).toBe(false);
    expect(at('192.0.2.10', '-seen:never')).toBe(true);
  });

  it('a value it cannot read matches nothing rather than everything', () => {
    expect(at('192.0.2.10', 'seen:lately')).toBe(false);
  });

  it('with the runs read and none kept, nothing has been seen', () => {
    const none = { now, lastSeen: new Map<string, number>() };
    expect(matchesFilter(addr({}), parseFilter('seen:<30d'), none)).toBe(false);
    expect(matchesFilter(addr({}), parseFilter('seen:never'), none)).toBe(true);
    expect(matchesFilter(addr({}), parseFilter('seen:>30d'), none)).toBe(true);
  });

  // The bulk change applies to what the filter matches: while the runs are
  // still being read, or could not be, "never seen" and "quiet for 30 days"
  // must not stand for the whole register.
  it('before the runs are read, a seen: term matches nothing, negated or not', () => {
    for (const q of ['seen:never', 'seen:>30d', 'seen:<30d', '-seen:never', '-seen:<30d']) {
      expect(matchesFilter(addr({}), parseFilter(q)), q).toBe(false);
    }
    expect(matchesFilter(addr({}), parseFilter('core'))).toBe(true);
  });

  it('says whether a query asks about sightings at all', () => {
    expect(asksWhenSeen(parseFilter('core seen:<30d'))).toBe(true);
    expect(asksWhenSeen(parseFilter('core'))).toBe(false);
  });
});
