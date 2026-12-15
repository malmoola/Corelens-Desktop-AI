import { describe, expect, it } from 'vitest';

import { againInput, leavesALimit, previousRunOfSameScope, publicRangesOf, scopeKey, waitsForThePerson, withoutPublicRanges } from './collectAgain';
import type { CollectionRunSummary, CollectionScope } from './ipc';

const scope = (over: Partial<CollectionScope> = {}): CollectionScope => ({
  targets: '192.0.2.10\n192.0.2.11',
  port: 22,
  lightOnly: false,
  credentialId: 'cred-ssh',
  loginClasses: [],
  hopThrough: false,
  fallbackCredentialIds: [],
  scanSubnets: [],
  legacySshHosts: [],
  bindings: [],
  ...over,
});

const HOUR = 3_600_000;
const run = (id: string, hoursAgo: number, s: CollectionScope | null, over: Partial<CollectionRunSummary> = {}): CollectionRunSummary => ({
  id,
  projectId: 'p1',
  seed: s?.targets ?? '192.0.2.10',
  startedMs: 1_756_000_000_000 - hoursAgo * HOUR,
  finishedMs: 1_756_000_000_000 - hoursAgo * HOUR + 60_000,
  status: 'finished',
  planOnly: false,
  diagnosticDir: null,
  source: 'live',
  devices: 2,
  scope: s,
  ...over,
});

describe('the scope a run was pointed at', () => {
  it('is the same whatever order and spelling the targets and subnets were typed in', () => {
    const a = scope({ targets: '192.0.2.10\n192.0.2.11', follow: { maxHops: 2, maxDevices: 50, subnetLimit: '192.0.2.0/24, 198.51.100.0/24' }, scanSubnets: ['198.51.100.0/24', '192.0.2.0/24'] });
    const b = scope({ targets: ' 192.0.2.11, 192.0.2.10 ', follow: { maxHops: 2, maxDevices: 50, subnetLimit: '198.51.100.0/24,192.0.2.0/24' }, scanSubnets: ['192.0.2.0/24', '198.51.100.0/24'] });
    expect(scopeKey(a)).toBe(scopeKey(b));
  });

  it('differs when where or how far it goes differs, not when the login does', () => {
    const base = scope();
    expect(scopeKey(scope({ targets: '192.0.2.10' }))).not.toBe(scopeKey(base));
    expect(scopeKey(scope({ follow: { maxHops: 1, maxDevices: 50 } }))).not.toBe(scopeKey(base));
    expect(scopeKey(scope({ lightOnly: true }))).not.toBe(scopeKey(base));
    expect(scopeKey(scope({ credentialId: 'cred-other' }))).toBe(scopeKey(base));
    expect(scopeKey(null)).toBeNull();
  });
});

describe('the run collected before with the same scope', () => {
  it('is the newest earlier finished run with the same scope', () => {
    const runs = [
      run('col-3', 0, scope()),
      run('col-2', 5, scope({ targets: '192.0.2.99' })),
      run('col-1', 10, scope({ targets: '192.0.2.11 192.0.2.10' })),
      run('col-0', 20, scope()),
    ];
    expect(previousRunOfSameScope(runs, 'col-3')?.id).toBe('col-1');
  });

  it('is none when no earlier run had that scope', () => {
    const runs = [run('col-3', 0, scope()), run('col-2', 5, scope({ targets: '192.0.2.99' }))];
    expect(previousRunOfSameScope(runs, 'col-3')).toBeNull();
    // A later run is never the one before.
    expect(previousRunOfSameScope([run('col-3', 0, scope()), run('col-4', -1, scope())], 'col-3')).toBeNull();
  });

  it('skips a preview, a run that reached nothing, a stopped or failed run, an import and a run with no scope kept', () => {
    const runs = [
      run('col-9', 0, scope()),
      run('col-8', 1, scope(), { planOnly: true }),
      run('col-7', 2, scope(), { devices: 0 }),
      run('col-6', 3, scope(), { status: 'cancelled' }),
      run('col-5', 4, scope(), { status: 'failed' }),
      run('imp-4', 5, null, { source: 'import' }),
      run('col-3', 6, null),
    ];
    expect(previousRunOfSameScope(runs, 'col-9')).toBeNull();
    expect(previousRunOfSameScope([...runs, run('col-2', 7, scope())], 'col-9')?.id).toBe('col-2');
  });

  it('is none for a run that was stopped, failed or reached no device: it has nothing to compare', () => {
    const earlier = run('col-1', 5, scope());
    for (const over of [{ status: 'cancelled' }, { status: 'failed' }, { devices: 0 }, { planOnly: true }]) {
      expect(previousRunOfSameScope([run('col-3', 0, scope(), over), earlier], 'col-3')).toBeNull();
    }
    expect(previousRunOfSameScope([run('col-3', 0, scope()), earlier], 'col-3')?.id).toBe('col-1');
  });

  it('is none for a run that kept no scope', () => {
    expect(previousRunOfSameScope([run('col-1', 0, null), run('col-0', 1, null)], 'col-1')).toBeNull();
    expect(previousRunOfSameScope([], 'col-1')).toBeNull();
  });
});

describe('the input that collects a scope again', () => {
  it('is the scope with the project, and nothing of the earlier press', () => {
    const s = scope({ follow: { maxHops: 2, maxDevices: 50, subnetLimit: '192.0.2.0/24' }, bindings: [{ scope: 'subnet', value: '192.0.2.0/24', credentialId: 'cred-branch' }] });
    const input = againInput(s, 'p1', { keepDiagnostic: true, askAgain: false });
    expect(input).toMatchObject({ projectId: 'p1', planOnly: false, keepDiagnostic: true, askAgain: false, targets: s.targets, credentialId: 'cred-ssh', follow: s.follow, bindings: s.bindings });
    expect(input).not.toHaveProperty('sessionShadow');
    expect(input).not.toHaveProperty('sessionEngineOverride');
  });
});

// A run collected again was sent its subnets as they were, a public range
// among them included, in one press and with nothing said: the note a
// listed public range carries on the discovery form was never seen.
describe('the public ranges an earlier run was let into', () => {
  const follow = { maxHops: 2, maxDevices: 50 };

  it('are those among its subnet limit and its scanned subnets, each once', () => {
    const s = scope({ follow: { ...follow, subnetLimit: '10.20.0.0/16, 198.51.100.0/22 203.0.113.0/24' }, scanSubnets: ['203.0.113.0/24', '10.20.4.0/24', '192.0.2.64/26'] });
    expect(publicRangesOf(s)).toEqual(['198.51.100.0/22', '203.0.113.0/24', '192.0.2.64/26']);
  });

  it('are none where every range is private, or never followed, or the run named no subnet', () => {
    expect(publicRangesOf(scope({ follow: { ...follow, subnetLimit: '10.20.0.0/16, 172.16.8.0/21, 100.64.0.0/10, 169.254.0.0/16' }, scanSubnets: ['192.168.50.0/24'] }))).toEqual([]);
    expect(publicRangesOf(scope({ follow }))).toEqual([]);
    expect(publicRangesOf(scope())).toEqual([]);
  });

  it('can be left out, and everything else the run was pointed at stays', () => {
    const s = scope({ follow: { ...follow, subnetLimit: '10.20.0.0/16, 198.51.100.0/22', followAnywhere: true }, scanSubnets: ['198.51.100.0/22', '10.20.4.0/24'], legacySshHosts: ['10.20.0.9'] });
    const left = withoutPublicRanges(s);
    expect(left).toEqual({ ...s, follow: { ...follow, subnetLimit: '10.20.0.0/16', followAnywhere: true }, scanSubnets: ['10.20.4.0/24'] });
    expect(publicRangesOf(left)).toEqual([]);
    // The earlier run's own scope is not changed by it.
    expect(s.follow?.subnetLimit).toBe('10.20.0.0/16, 198.51.100.0/22');
    // It is then another scope, so it is not compared as the same estate.
    expect(scopeKey(left)).not.toBe(scopeKey(s));
    // The targets are what the person named, and are never touched.
    expect(withoutPublicRanges(scope({ targets: '203.0.113.9', follow: { ...follow, subnetLimit: '10.20.0.0/16, 203.0.113.0/24' } })).targets).toBe('203.0.113.9');
  });

  it('are not offered for leaving out where that would leave the run no limit at all', () => {
    // Only public ranges held it: without them it would follow every private neighbour anywhere.
    expect(leavesALimit(scope({ follow: { ...follow, subnetLimit: '198.51.100.0/22' } }))).toBe(false);
    expect(leavesALimit(scope({ follow: { ...follow, subnetLimit: '198.51.100.0/22, 10.20.0.0/16' } }))).toBe(true);
    // A run that follows nothing has no limit to lose: only its scan shrinks.
    expect(leavesALimit(scope({ scanSubnets: ['198.51.100.0/22'] }))).toBe(true);
  });

  it('keep one press from sending anything, as a login that must be typed does', () => {
    const open = { follow: { ...follow, subnetLimit: '10.20.0.0/16, 198.51.100.0/22' } };
    // A saved login and private ranges only: one press collects again.
    expect(waitsForThePerson(scope({ follow: { ...follow, subnetLimit: '10.20.0.0/16' } }))).toBeNull();
    expect(waitsForThePerson(scope())).toBeNull();
    // A public range among the limits, or among the scanned subnets: the person is shown it first.
    expect(waitsForThePerson(scope(open))).toEqual({ typeLogin: false, publicRanges: ['198.51.100.0/22'] });
    expect(waitsForThePerson(scope({ scanSubnets: ['203.0.113.0/24'] }))).toEqual({ typeLogin: false, publicRanges: ['203.0.113.0/24'] });
    // A login typed at the time waits as before, with or without one.
    expect(waitsForThePerson(scope({ credentialId: undefined }))).toEqual({ typeLogin: true, publicRanges: [] });
    expect(waitsForThePerson(scope({ ...open, credentialId: undefined }))).toEqual({ typeLogin: true, publicRanges: ['198.51.100.0/22'] });
  });

  it('are sent again as they were when the scope is collected as it was', () => {
    const s = scope({ follow: { ...follow, subnetLimit: '10.20.0.0/16, 198.51.100.0/22' }, scanSubnets: ['198.51.100.0/22'] });
    const input = againInput(s, 'p1', { keepDiagnostic: false, askAgain: false });
    expect(input.follow?.subnetLimit).toBe('10.20.0.0/16, 198.51.100.0/22');
    expect(input.scanSubnets).toEqual(['198.51.100.0/22']);
  });
});
