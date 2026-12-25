import { describe, expect, it } from 'vitest';

import { OFFERED_PLATFORMS, againInput, formOf, heldInput, leavesALimit, loginGiven, previousRunOfSameScope, publicRangesOf, savedOf, scopeKey, waitsForThePerson, whereInput, withOfferedPlatform, withoutPublicRanges, type ScopeForm } from './collectAgain';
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
  });
});

describe('a held scope started from the form', () => {
  const held = scope({ osHint: 'cisco_ios', roleOverride: 'switch', lightOnly: true, apiCredentialId: 'cred-api', fmcHost: '192.0.2.5', snmpCredentialId: 'cred-snmp', follow: { maxHops: 2, maxDevices: 50, subnetLimit: '192.0.2.0/24' }, scanSubnets: ['192.0.2.0/24'], loginClasses: ['switch'], bindings: [{ scope: 'subnet', value: '192.0.2.0/24', credentialId: 'cred-branch' }], commandPauseMs: 250 });
  const form = { projectId: 'p1', targets: '192.0.2.20', port: 2222, planOnly: false, lightOnly: false, credentialId: undefined, keepDiagnostic: true, askAgain: true, osHint: undefined, roleOverride: 'router', apiCredentialId: undefined, fmcHost: undefined, snmpCredentialId: undefined, follow: { maxHops: 9, maxDevices: 9 }, scanSubnets: [], loginClasses: [], bindings: [] };

  it('takes what the form shows of a run and what belongs to the press from the form', () => {
    expect(heldInput(held, form)).toMatchObject({ projectId: 'p1', targets: '192.0.2.20', port: 2222, planOnly: false, lightOnly: false, credentialId: undefined, keepDiagnostic: true, askAgain: true, osHint: undefined, roleOverride: 'router', apiCredentialId: undefined, fmcHost: undefined });
  });

  it('sends how far the earlier run followed, its subnets, its kinds of device and its way in exactly as they were, where the form that shows them was left alone', () => {
    // As the form sends what it shows of the held run.
    const left = { ...form, ...whereInput(formOf(held)), scanSubnets: whereInput(formOf(held)).scanSubnets };
    const input = heldInput(held, left);
    expect(input.follow).toEqual(held.follow);
    expect(input.scanSubnets).toEqual(['192.0.2.0/24']);
    expect(input.loginClasses).toEqual(['switch']);
    expect(input.bindings).toEqual(held.bindings);
    // A run with no boundary, one that followed nothing, and one through a jump server.
    for (const other of [
      scope({ follow: { maxHops: 3, maxDevices: 70 } }),
      scope(),
      scope({ follow: { maxHops: 4, maxDevices: 500, subnetLimit: '192.0.2.0/24 198.51.100.0/24', followAnywhere: true }, transport: 'sshThenTelnet', hopThrough: true, jumpServer: { host: '192.0.2.250', credentialId: 'cred-jump', reach: '' } }),
    ]) {
      expect(heldInput(other, { ...form, ...whereInput(formOf(other)) })).toEqual(heldInput(other, { projectId: 'p1', targets: form.targets, port: form.port, planOnly: false, lightOnly: false, keepDiagnostic: true, askAgain: true, roleOverride: 'router', osHint: undefined, credentialId: undefined, apiCredentialId: undefined, fmcHost: undefined }));
    }
  });

  it('sends the subnets and the rest as they were changed in the form that shows them', () => {
    const changed = { ...formOf(held), subnets: ['198.51.100.0/24'], sweep: [], maxHops: 1, loginClasses: ['router' as const] };
    const input = heldInput(held, { ...form, ...whereInput(changed) });
    expect(input.follow).toEqual({ maxHops: 1, maxDevices: 50, subnetLimit: '198.51.100.0/24', followAnywhere: false });
    expect(input.scanSubnets).toEqual([]);
    expect(input.loginClasses).toEqual(['router']);
    expect(input.bindings).toEqual(held.bindings);
  });

  it('keeps the earlier SNMP login and pace where the form names none', () => {
    const input = heldInput(held, form);
    expect(input.snmpCredentialId).toBe('cred-snmp');
    expect(input.commandPauseMs).toBe(250);
    const set = heldInput(held, { ...form, snmpCredentialId: 'cred-snmp-2', commandPauseMs: 500 });
    expect(set.snmpCredentialId).toBe('cred-snmp-2');
    expect(set.commandPauseMs).toBe(500);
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

// A run taken by a version that offered a platform this one has no catalog
// for kept that platform with what it was pointed at. The form showed
// "Recognise it" for such a run, and one press sent the platform all the
// same: every device of the run then ended as not recognised without being
// asked what it is.
describe('a platform an earlier run was given that this version does not offer', () => {
  const press = { keepDiagnostic: false, askAgain: false };

  it('is not among the platforms offered, and a host of Linux or Proxmox still is', () => {
    expect(OFFERED_PLATFORMS).not.toContain('esxi');
    expect(OFFERED_PLATFORMS).not.toContain('windows');
    expect(OFFERED_PLATFORMS).toContain('hosts');
  });

  it('is left out of what the run is pointed at now, and nothing else is', () => {
    const earlier = scope({ osHint: 'esxi', roleOverride: 'host', follow: { maxHops: 2, maxDevices: 50, subnetLimit: '192.0.2.0/24' } });
    const now = withOfferedPlatform(earlier);
    expect('osHint' in now).toBe(false);
    expect(now).toEqual(scope({ roleOverride: 'host', follow: { maxHops: 2, maxDevices: 50, subnetLimit: '192.0.2.0/24' } }));
    // The earlier run's own scope is not changed by it.
    expect(earlier.osHint).toBe('esxi');
  });

  it('is kept where this version offers it, and a run given none stays as it is', () => {
    for (const os of OFFERED_PLATFORMS) expect(withOfferedPlatform(scope({ osHint: os })).osHint, os).toBe(os);
    expect('osHint' in withOfferedPlatform(scope())).toBe(false);
  });

  it('is not sent by the one press that collects the run again', () => {
    for (const os of ['esxi', 'windows']) {
      const input = againInput(scope({ osHint: os }), 'p1', press);
      expect('osHint' in input, os).toBe(false);
      expect(input).toMatchObject({ projectId: 'p1', targets: '192.0.2.10\n192.0.2.11', credentialId: 'cred-ssh' });
    }
    expect(againInput(scope({ osHint: 'hosts' }), 'p1', press).osHint).toBe('hosts');
    expect(againInput(scope({ osHint: 'cisco_ios' }), 'p1', press).osHint).toBe('cisco_ios');
  });

  it('does not make the run collected again another scope than the run it repeats', () => {
    expect(scopeKey(scope({ osHint: 'esxi' }))).toBe(scopeKey(scope()));
    expect(scopeKey(scope({ osHint: 'windows' }))).toBe(scopeKey(scope()));
    // The run sent without it is compared with the run that carried it.
    expect(previousRunOfSameScope([run('col-3', 0, scope()), run('col-1', 10, scope({ osHint: 'esxi' }))], 'col-3')?.id).toBe('col-1');
  });

  it('still tells two runs apart where this version offers it', () => {
    expect(scopeKey(scope({ osHint: 'hosts' }))).not.toBe(scopeKey(scope()));
    expect(scopeKey(scope({ osHint: 'hosts' }))).not.toBe(scopeKey(scope({ osHint: 'cisco_ios' })));
    expect(previousRunOfSameScope([run('col-3', 0, scope()), run('col-1', 10, scope({ osHint: 'hosts' }))], 'col-3')).toBeNull();
  });
});

describe('a held scope shown in the form', () => {
  const own: ScopeForm = { engine: 'classic', seed: '10.0.0.1, 10.0.0.2', port: 2222, osHint: 'cisco_ios', role: 'switch', lightOnly: true, credentialId: 'cred-own', apiCredentialId: 'cred-api', fmcHost: '192.0.2.5', maxHops: 4, maxDevices: 500, subnets: ['10.0.0.0/24', '10.0.1.0/24'], sweep: [], followAnywhere: false, loginClasses: ['switch'], transport: 'ssh', hopThrough: false, jump: { on: false, host: '', port: 22, reach: '' } };

  it('is the run in the fields of the form: its devices on one line, its port, what it was told and its logins, on the collector', () => {
    expect(formOf(scope({ targets: ' 192.0.2.10 \n\n192.0.2.11', port: 830, osHint: 'arista_eos', roleOverride: 'router', lightOnly: true, apiCredentialId: 'cred-rest', fmcHost: '192.0.2.9' }))).toMatchObject({
      engine: 'collector', seed: '192.0.2.10, 192.0.2.11', port: 830, osHint: 'arista_eos', role: 'router', lightOnly: true, credentialId: 'cred-ssh', apiCredentialId: 'cred-rest', fmcHost: '192.0.2.9',
    });
  });

  it('shows nothing where the run named nothing: no login, no API login, no platform, port 22', () => {
    const typed = scope({ port: 0 });
    delete typed.credentialId;
    expect(formOf(typed)).toMatchObject({ engine: 'collector', seed: '192.0.2.10, 192.0.2.11', port: 22, osHint: '', role: '', lightOnly: false, credentialId: null, apiCredentialId: undefined, fmcHost: '' });
  });

  it('is the run\'s own subnets, and none where it had no boundary, whatever subnets the project lists', () => {
    expect(formOf(scope({ follow: { maxHops: 4, maxDevices: 500 } }))).toMatchObject({ subnets: [], sweep: [], followAnywhere: false, maxHops: 4, maxDevices: 500 });
    expect(formOf(scope({ follow: { maxHops: 2, maxDevices: 50, subnetLimit: '192.0.2.0/24, 198.51.100.0/24' }, scanSubnets: ['198.51.100.0/24'], loginClasses: ['switch', 'server'], transport: 'telnet', hopThrough: true, jumpServer: { host: '192.0.2.250', port: 2022, credentialId: 'cred-jump', reach: '192.0.2.0/24' } })))
      .toMatchObject({ subnets: ['192.0.2.0/24', '198.51.100.0/24'], sweep: ['198.51.100.0/24'], maxHops: 2, maxDevices: 50, loginClasses: ['switch', 'server'], transport: 'telnet', hopThrough: true, jump: { on: true, host: '192.0.2.250', port: 2022, credentialId: 'cred-jump', reach: '192.0.2.0/24' } });
    // A run that named no kind logged in to the infrastructure ones.
    expect(formOf(scope()).loginClasses).toEqual(['router', 'switch', 'firewall', 'wireless-controller']);
  });

  it('is not what the project keeps of its scan: while a run is held, what the form held before is', () => {
    const shown = formOf(scope());
    expect(savedOf(shown, own)).toBe(own);
    // With nothing held the form is its own.
    expect(savedOf(shown, null)).toBe(shown);
    expect(savedOf(shown, undefined)).toBe(shown);
  });
});

describe('the login a run can start with', () => {
  it('is a saved login, or a user name typed with its password', () => {
    expect(loginGiven({ credentialId: 'cred-ssh', username: '', password: '' }, false)).toBe(true);
    expect(loginGiven({ credentialId: null, username: 'reader', password: 'not-a-real-password' }, false)).toBe(true);
    expect(loginGiven({ credentialId: null, username: 'reader', password: '' }, false)).toBe(false);
    expect(loginGiven({ credentialId: null, username: '', password: 'not-a-real-password' }, false)).toBe(false);
    expect(loginGiven({ credentialId: null, username: '', password: '' }, false)).toBe(false);
  });

  it('for a held run is a saved login or a user name: its login may have had no password', () => {
    expect(loginGiven({ credentialId: null, username: 'reader', password: '' }, true)).toBe(true);
    expect(loginGiven({ credentialId: 'cred-ssh', username: '', password: '' }, true)).toBe(true);
    expect(loginGiven({ credentialId: null, username: '   ', password: 'not-a-real-password' }, true)).toBe(false);
    expect(loginGiven({ credentialId: null, username: '', password: '' }, true)).toBe(false);
  });
});
