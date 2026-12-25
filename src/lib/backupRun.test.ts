import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  SAVED_LISTED, backupAwaiting, backupFailed, backupForm, backupLoginsRefused, backupMissing, backupNotes, backupProblem, backupProgress, backupPush, backupResults, backupRunning,
  backupSaved, backupStatus, backupStopped, byName, hearBackup, launchGroup, loginsRefused, refusedCommands, retryTargets, savedFile, setBackupChoice, setBackupTransport, startCollection, stopBackup, stopCollection, telnetPortOf,
  type SavedLine,
} from './backupRun';
import { ipc, type BackupTarget } from './ipc';
import { projectLeft } from './projectLeft';

const target = (name: string, address: string): BackupTarget => ({ name, address }) as BackupTarget;
const plan = [
  { id: 'g1', name: 'Edge', targets: [target('LAB-RTR', '192.0.2.1')] },
  { id: 'g2', name: 'Switches', targets: [target('LAB-SW', '192.0.2.2')] },
];
/** What the backend sends for one group, in its order. */
const group = (saved: number, failed: number, cancelled = false) => {
  hearBackup({ kind: 'started', devices: 1 });
  hearBackup({ kind: 'finished', saved, failed, cancelled });
};

describe('what a backup says of a device without failing it', () => {
  beforeEach(() => projectLeft());

  // Why a startup configuration was skipped, why SNMP fell back to SSH, that
  // the tables could not be read: each was put on the one status line and
  // written over by the next thing said, the run's own "1 saved, 0 failed"
  // last of all. Asked for two configurations, the engineer saw one saved
  // line and no reason.
  it('is kept for the run, beside what was saved and what failed', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'started', devices: 1 });
    hearBackup({ kind: 'note', address: '192.0.2.1', text: 'startup-config: this platform keeps one configuration; the running one is the backup' });
    hearBackup({ kind: 'note', address: '192.0.2.1', text: 'startup-config: this platform keeps one configuration; the running one is the backup' });
    hearBackup({ kind: 'saved', name: 'LAB-RTR', path: '/tmp/x', bytes: 10, unchanged: false } as never);
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: false });
    expect(backupStatus.get()).toBe('1 saved, 0 failed');
    expect(backupNotes.get()).toEqual([{ address: '192.0.2.1', text: 'startup-config: this platform keeps one configuration; the running one is the backup' }]);
  });

  it('is cleared when the next run begins', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'note', address: '192.0.2.1', text: 'SNMP: no answer; trying SSH instead' });
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: false });
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    expect(backupNotes.get()).toEqual([]);
  });
});

describe('a backup run kept apart from its panel', () => {
  beforeEach(() => projectLeft());

  it('starts each group as the one before it ends, with no panel to hear it', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan, pause: false, stopOnFailure: false, send });
    expect(send).toHaveBeenCalledTimes(1);
    expect(backupRunning.get()).toBe(true);
    hearBackup({ kind: 'started', devices: 1 });
    hearBackup({ kind: 'failed', name: 'LAB-RTR', address: '192.0.2.1', reason: 'the connection was refused' });
    hearBackup({ kind: 'finished', saved: 0, failed: 1, cancelled: false });
    expect(send).toHaveBeenCalledTimes(2);
    expect(send.mock.calls[1]![0]).toEqual(plan[1]!.targets);
    expect(backupFailed.get()).toEqual([{ name: 'LAB-RTR', address: '192.0.2.1', reason: 'the connection was refused' }]);
    expect(backupProgress.get().map((p) => p.state)).toEqual(['done', 'running']);
    group(1, 0);
    expect(backupRunning.get()).toBe(false);
    expect(backupProgress.get().map((p) => p.state)).toEqual(['done', 'done']);
    expect(backupStatus.get()).toBe('1 saved, 0 failed');
  });

  it('a finished event heard twice starts the next group once', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan: [...plan, { id: 'g3', name: 'Rest', targets: [target('LAB-FW', '192.0.2.3')] }], pause: false, stopOnFailure: false, send });
    group(1, 0);
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: false });
    expect(send).toHaveBeenCalledTimes(2);
  });

  it('waits after a group that failed, and goes on or stops as asked', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan, pause: false, stopOnFailure: true, send });
    group(0, 1);
    expect(send).toHaveBeenCalledTimes(1);
    expect(backupAwaiting.get()).toMatchObject({ index: 1, name: 'Switches' });
    expect(backupRunning.get()).toBe(false);
    launchGroup(1);
    expect(send).toHaveBeenCalledTimes(2);
    expect(backupAwaiting.get()).toBeNull();
    stopCollection();
    expect(backupRunning.get()).toBe(false);
  });

  it('Stop pressed as a group\'s last device is read stops the collection all the same', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    const cancel = vi.spyOn(ipc, 'cancelBackup').mockResolvedValue(undefined);
    startCollection({ plan, pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'started', devices: 1 });
    stopBackup();
    expect(cancel).toHaveBeenCalledTimes(1);
    // The device was the group's last: it ran to its end, and the backend
    // of an older build says the run was not cut short.
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: false });
    expect(send).toHaveBeenCalledTimes(1);
    expect(backupRunning.get()).toBe(false);
    expect(backupProgress.get().map((p) => p.state)).toEqual(['done', 'notRun']);
    cancel.mockRestore();
  });

  it('a group the backend refuses ends the collection and says why', async () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.reject(new Error('Choose at least one device to back up.')));
    startCollection({ plan, pause: false, stopOnFailure: false, send });
    await Promise.resolve();
    await Promise.resolve();
    expect(backupProblem.get()).toBe('Choose at least one device to back up.');
    expect(backupRunning.get()).toBe(false);
    expect(backupProgress.get().every((p) => p.state === 'notRun')).toBe(true);
  });

  it('a project closed takes the collection with it: nothing more is started', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan, pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'saved', name: 'LAB-RTR', address: '192.0.2.1', path: '/x', bytes: 1, unchanged: false });
    projectLeft();
    expect(backupSaved.get()).toEqual([]);
    group(1, 0);
    expect(send).toHaveBeenCalledTimes(1);
    expect(backupRunning.get()).toBe(false);
  });
});

describe('the devices that failed, backed up again in one press', () => {
  beforeEach(() => projectLeft());

  type Listed = { name: string; address: string; commands: string[] };
  const listed: Listed[] = [
    { name: 'LAB-SW-1', address: '192.0.2.11', commands: ['show clock'] },
    { name: 'LAB-SW-2', address: '192.0.2.12', commands: [] },
    { name: 'LAB-SW-3', address: '192.0.2.13', commands: [] },
  ];
  const unlisted = (f: { name: string; address: string }): Listed => ({ name: f.name, address: f.address, commands: [] });

  it('are the failed ones, each once, as the list has them now', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'started', devices: 4 });
    hearBackup({ kind: 'failed', name: 'LAB-SW-3', address: '192.0.2.13', reason: 'the connection was refused' });
    hearBackup({ kind: 'saved', name: 'LAB-SW-2', address: '192.0.2.12', path: '/x', bytes: 1, unchanged: false });
    hearBackup({ kind: 'failed', name: 'LAB-SW-1', address: '192.0.2.11', reason: 'authentication failed' });
    // A device can fail in two groups of one collection, or be told twice.
    hearBackup({ kind: 'failed', name: 'LAB-SW-1', address: '192.0.2.11', reason: 'authentication failed' });
    // Gone from the diagram since the run: backed up again under the name it failed with.
    hearBackup({ kind: 'failed', name: 'LAB-GONE', address: '192.0.2.99', reason: 'no route to host' });
    hearBackup({ kind: 'finished', saved: 1, failed: 4, cancelled: false });
    const again = retryTargets(backupFailed.get(), listed, unlisted);
    expect(again).toEqual([
      listed[2],
      listed[0],
      { name: 'LAB-GONE', address: '192.0.2.99', commands: [] },
    ]);
    expect(again.some((t) => t.address === '192.0.2.12')).toBe(false);
  });

  it('are none when nothing failed', () => {
    expect(retryTargets([], listed, unlisted)).toEqual([]);
  });

  it('a run started again clears the failures it replaces', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'failed', name: 'LAB-RTR', address: '192.0.2.1', reason: 'timed out' });
    hearBackup({ kind: 'finished', saved: 0, failed: 1, cancelled: false });
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    expect(retryTargets(backupFailed.get(), listed, unlisted)).toEqual([]);
  });
});

describe('results of devices read side by side', () => {
  it('are shown by name, not in the order they finished', () => {
    const lines = [
      { name: 'SW-10', reason: 'a' },
      { name: 'sw-2', reason: 'b' },
      { name: 'SW-1', reason: 'c' },
    ];
    expect(byName(lines).map((l) => l.name)).toEqual(['SW-1', 'sw-2', 'SW-10']);
    expect(lines[0]!.name).toBe('SW-10');
  });
});

describe('a second-factor prompt while other devices are read beside it', () => {
  beforeEach(() => projectLeft());

  const awaiting = (host: string) =>
    hearBackup({ kind: 'ssh', host, message: `Approve the sign-in for ${host} on your phone` } as never);

  it('stays up until that device ends, whatever the others do', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'started', devices: 3 });
    awaiting('192.0.2.11');
    hearBackup({ kind: 'saved', name: 'LAB-SW-2', address: '192.0.2.12', path: '/x', bytes: 1, unchanged: false });
    hearBackup({ kind: 'failed', name: 'LAB-SW-3', address: '192.0.2.13', reason: 'the connection was refused' });
    expect(backupPush.get()).toBe('Approve the sign-in for 192.0.2.11 on your phone');
    hearBackup({ kind: 'saved', name: 'LAB-SW-1', address: '192.0.2.11', path: '/y', bytes: 1, unchanged: false });
    expect(backupPush.get()).toBeNull();
  });

  it('goes when that device fails, not only when it is saved', () => {
    const send = vi.fn<(targets: BackupTarget[]) => Promise<void>>(() => Promise.resolve());
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send });
    hearBackup({ kind: 'started', devices: 1 });
    awaiting('192.0.2.11');
    hearBackup({ kind: 'failed', name: 'LAB-SW-1', address: '192.0.2.11', reason: 'the second factor was not approved in time' });
    expect(backupPush.get()).toBeNull();
  });
});

describe('a run\'s results, in the order they are read', () => {
  const savedLine = (name: string, over: Partial<SavedLine> = {}): SavedLine => ({ name, path: `/backups/${name}`, bytes: 10, unchanged: false, ...over });
  const failedLine = (name: string, n: number) => ({ name, address: `192.0.2.${n}`, reason: 'the connection timed out' });

  it('has what failed first, then what was saved with something to say of it, then what was saved whole, each by name', () => {
    const r = backupResults(
      [savedLine('LAB-SW-10'), savedLine('LAB-SW-2', { endsEarly: true }), savedLine('LAB-SW-1'), savedLine('LAB-RTR-9', { endsEarly: true })],
      [failedLine('LAB-FW-2', 2), failedLine('LAB-FW-1', 1)],
    );
    expect(r.failed.map((f) => f.name)).toEqual(['LAB-FW-1', 'LAB-FW-2']);
    expect(r.warned.map((s) => s.name)).toEqual(['LAB-RTR-9', 'LAB-SW-2']);
    expect(r.whole.map((s) => s.name)).toEqual(['LAB-SW-1', 'LAB-SW-10']);
    expect(r.folded).toBe(false);
  });

  it('folds the lines saved whole once they are many, and never one that may be incomplete', () => {
    const few = Array.from({ length: SAVED_LISTED }, (_, n) => savedLine(`LAB-ACC-${n + 1}`));
    expect(backupResults(few, []).folded).toBe(false);
    const many = [...few, savedLine('LAB-ACC-99'), savedLine('LAB-RTR-1', { endsEarly: true })];
    const r = backupResults(many, []);
    expect(r.folded).toBe(true);
    expect(r.whole).toHaveLength(SAVED_LISTED + 1);
    expect(r.warned.map((s) => s.name)).toEqual(['LAB-RTR-1']);
    // Lines with something to say do not count towards the fold: they are not in it.
    expect(backupResults([...few, savedLine('LAB-RTR-1', { endsEarly: true })], []).folded).toBe(false);
  });

  it('leaves the lists it was given as they were', () => {
    const saved = [savedLine('b'), savedLine('a')];
    backupResults(saved, []);
    expect(saved.map((s) => s.name)).toEqual(['b', 'a']);
  });
});

describe('why Back up cannot be pressed', () => {
  const ready = { devices: 3, login: true, snmp: false, snmpLogin: false, snmpServer: false, takes: true, fileNames: true };

  it('is nothing where the form has what a backup needs', () => {
    expect(backupMissing(ready)).toEqual([]);
  });

  it('names each thing the form lacks, in the order the form has them', () => {
    expect(backupMissing({ ...ready, devices: 0 })).toEqual(['devices']);
    expect(backupMissing({ ...ready, login: false })).toEqual(['login']);
    expect(backupMissing({ ...ready, takes: false })).toEqual(['take']);
    expect(backupMissing({ ...ready, fileNames: false })).toEqual(['fileNames']);
    expect(backupMissing({ ...ready, devices: 0, login: false, takes: false, fileNames: false })).toEqual(['devices', 'login', 'take', 'fileNames']);
  });

  it('asks a backup over SNMP for its own login and its server, not for the SSH login', () => {
    expect(backupMissing({ ...ready, login: false, snmp: true })).toEqual(['snmpLogin', 'snmpServer']);
    expect(backupMissing({ ...ready, login: false, snmp: true, snmpLogin: true })).toEqual(['snmpServer']);
    expect(backupMissing({ ...ready, login: false, snmp: true, snmpLogin: true, snmpServer: true })).toEqual([]);
    // A server named and a login chosen for SNMP say nothing while SNMP is not ticked.
    expect(backupMissing({ ...ready, login: false, snmpLogin: true, snmpServer: true })).toEqual(['login']);
  });
});

describe('the form kept while another tab is shown', () => {
  beforeEach(() => projectLeft());

  it('starts as the form always did: nothing ticked, the running configuration over SSH on port 22', () => {
    expect(backupForm.get()).toEqual({
      picked: new Set(), handed: [], credentialId: null, port: 22, transport: 'ssh', kinds: ['running'], showOn: false,
      secondFactor: false, snmpCredentialId: undefined, pauseBetween: true, stopOnFailure: true,
    });
  });

  it('keeps a choice as it is set, given a value or a change to the one before', () => {
    setBackupChoice('picked', new Set(['192.0.2.1', '192.0.2.2']));
    setBackupChoice('picked', (prev) => new Set([...prev].filter((a) => a !== '192.0.2.1')));
    setBackupChoice('port', 2222);
    setBackupChoice('kinds', (prev) => [...prev, 'startup']);
    setBackupChoice('credentialId', 'vault-id-1');
    expect([...backupForm.get().picked]).toEqual(['192.0.2.2']);
    expect(backupForm.get()).toMatchObject({ port: 2222, kinds: ['running', 'startup'], credentialId: 'vault-id-1' });
  });

  it('tells nobody of a choice set to what it already is', () => {
    const heard = vi.fn();
    const stop = backupForm.subscribe(heard);
    setBackupChoice('port', 22);
    setBackupChoice('showOn', false);
    expect(heard).not.toHaveBeenCalled();
    setBackupChoice('showOn', true);
    expect(heard).toHaveBeenCalledTimes(1);
    stop();
  });

  it('is let go of when the project is closed, so the next project starts with nothing ticked', () => {
    setBackupChoice('picked', new Set(['192.0.2.1']));
    setBackupChoice('handed', [{ address: '192.0.2.9', name: 'LAB-NEW' }]);
    setBackupChoice('snmpCredentialId', 'vault-id-2');
    setBackupChoice('credentialId', 'vault-id-1');
    projectLeft();
    expect(backupForm.get().picked.size).toBe(0);
    expect(backupForm.get()).toMatchObject({ handed: [], snmpCredentialId: undefined, credentialId: null });
  });

  it('has no place for what is typed as a login', () => {
    // A saved login is kept as the id the vault knows it by. A username, a
    // password and an enable secret are the panel's alone.
    const keys = Object.keys(backupForm.get());
    expect(keys.sort()).toEqual(['credentialId', 'handed', 'kinds', 'pauseBetween', 'picked', 'port', 'secondFactor', 'showOn', 'snmpCredentialId', 'stopOnFailure', 'transport']);
    expect(keys.some((k) => /user|pass|secret|enable/i.test(k))).toBe(false);
  });

  it('has no place for the tick that writes to the device over SNMP, which starts off each time the panel is shown', () => {
    expect(Object.keys(backupForm.get()).some((k) => /snmpCopy/i.test(k))).toBe(false);
  });
});

describe('what a run says of the files it saved', () => {
  it('counts each show command not accepted once, with how many devices did not accept it', () => {
    const line = (name: string, refused: string[]) => ({ name, path: `/b/${name}/x.txt`, bytes: 1, unchanged: false, refused });
    expect(refusedCommands([
      line('LAB-SW-A', ['show frobnicate']),
      line('LAB-SW-B', ['show frobnicate', 'show widgets']),
      line('LAB-SW-B', []),
      { name: 'LAB-SW-C', path: '/b/c.txt', bytes: 1, unchanged: false },
    ])).toEqual([{ command: 'show frobnicate', devices: 2 }, { command: 'show widgets', devices: 1 }]);
  });

  it('counts two devices that call themselves the same as two', () => {
    const line = (address: string) => ({ name: 'Switch', address, path: `/b/Switch/${address}.txt`, bytes: 1, unchanged: false, refused: ['show frobnicate'] });
    expect(refusedCommands([line('192.0.2.1'), line('192.0.2.2'), line('192.0.2.2')])).toEqual([{ command: 'show frobnicate', devices: 2 }]);
  });

  it('names the file a saved line is of', () => {
    expect(savedFile({ path: '/b/LAB-SW-A/20260828-101530-running-config-LAB-SW-A-192.0.2.1-2026-08-28.txt' }))
      .toBe('20260828-101530-running-config-LAB-SW-A-192.0.2.1-2026-08-28.txt');
    expect(savedFile({ path: 'C:\\b\\LAB-SW-A\\x.txt' })).toBe('x.txt');
  });

  it('says a run that was stopped was stopped, and a new run starts as not stopped', () => {
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: true });
    expect(backupStopped.get()).toBe(true);
    startCollection({ plan: [{ id: 'g', name: 'All', targets: [] }], pause: false, stopOnFailure: false, send: () => Promise.resolve() });
    expect(backupStopped.get()).toBe(false);
  });

  // The first group ended by itself, so no ended run said it was stopped,
  // and the results counted a whole run though the second group never ran.
  it('says a collection given up between two groups was stopped', () => {
    const group = (id: string) => ({ id, name: id, targets: [] });
    startCollection({ plan: [group('first'), group('second')], pause: true, stopOnFailure: false, send: () => Promise.resolve() });
    hearBackup({ kind: 'started', devices: 1 });
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: false });
    expect(backupStopped.get()).toBe(false);
    stopCollection();
    expect(backupStopped.get()).toBe(true);
    // Nothing waiting: a run that ended whole is not called stopped by a
    // late press.
    startCollection({ plan: [group('only')], pause: true, stopOnFailure: false, send: () => Promise.resolve() });
    hearBackup({ kind: 'started', devices: 1 });
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: false });
    stopCollection();
    expect(backupStopped.get()).toBe(false);
  });
});

// "21 saved, 0 failed" with a wrong login typed: every device had refused it
// and taken a saved one, and nothing said so.
describe('a login the devices refused, with another one used', () => {
  beforeEach(() => projectLeft());
  const typed = { label: null, user: 'nobody' };
  const saved = { label: 'Core login', user: 'netops' };
  const line = (n: number, over = {}) => ({ address: `192.0.2.${n}`, name: `LAB-SW-${n}`, refused: typed, used: saved, ...over });

  it('is kept for the run and cleared by the next', () => {
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send: () => Promise.resolve() });
    hearBackup({ kind: 'loginRefused', ...line(1) });
    expect(backupLoginsRefused.get()).toEqual([line(1)]);
    hearBackup({ kind: 'finished', saved: 1, failed: 0, cancelled: false });
    startCollection({ plan: [plan[0]!], pause: false, stopOnFailure: false, send: () => Promise.resolve() });
    expect(backupLoginsRefused.get()).toEqual([]);
  });

  it('is said once for all the devices, naming both logins', () => {
    expect(loginsRefused([])).toEqual({ devices: 0, said: [] });
    const { devices, said } = loginsRefused([line(10), line(2), line(3, { refused: { label: 'Old login', user: 'admin' } })]);
    expect(devices).toBe(3);
    expect(said).toEqual([
      'The login typed (user nobody) was refused by 2 devices, and the saved login Core login (user netops) was used instead: LAB-SW-2, LAB-SW-10.',
      'The saved login Old login (user admin) was refused by 1 device, and the saved login Core login (user netops) was used instead: LAB-SW-3.',
    ]);
    expect(loginsRefused(Array.from({ length: 20 }, (_, i) => line(i + 1))).said[0]).toMatch(/LAB-SW-12 and 8 more\.$/);
  });
});

// The port field went on saying 22 for telnet, and 23 was dialled.
describe('the port of a backup over telnet', () => {
  beforeEach(() => projectLeft());
  const form = () => backupForm.get();

  it('follows the choice of protocol, and one typed for the devices stays', () => {
    setBackupTransport('telnet');
    expect([form().transport, form().port, telnetPortOf(form())]).toEqual(['telnet', 23, 23]);
    setBackupTransport('sshThenTelnet');
    expect([form().port, telnetPortOf(form())]).toEqual([22, 23]);
    setBackupChoice('port', 2222);
    expect(telnetPortOf(form())).toBe(23);
    setBackupTransport('telnet');
    expect([form().port, telnetPortOf(form())]).toEqual([2222, 2222]);
    setBackupTransport('ssh');
    expect(form().port).toBe(2222);
  });
});
