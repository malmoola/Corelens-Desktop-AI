import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  backupAwaiting, backupFailed, backupNotes, backupProblem, backupProgress, backupPush, backupRunning, backupSaved, backupStatus,
  byName, hearBackup, launchGroup, retryTargets, startCollection, stopBackup, stopCollection,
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
