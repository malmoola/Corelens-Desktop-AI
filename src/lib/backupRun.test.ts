import { beforeEach, describe, expect, it, vi } from 'vitest';

import {
  backupAwaiting, backupFailed, backupNotes, backupProblem, backupProgress, backupRunning, backupSaved, backupStatus,
  hearBackup, launchGroup, startCollection, stopBackup, stopCollection,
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
    expect(backupFailed.get()).toEqual([{ name: 'LAB-RTR', reason: 'the connection was refused' }]);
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
