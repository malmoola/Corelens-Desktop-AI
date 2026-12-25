/**
 * The live list of a collection run, from the events the collector sends.
 */
import { describe, expect, it } from 'vitest';

import type { CollectionEvent } from './ipc';
import type { CrawlRowState } from './crawlTable';
import {
  discoverDeviceCounts, discoverDeviceRows, discoverStateChips, nameDiscoverDevices, newDiscoverDevices, reduceDiscoverDevices, rowProgress, rowsInStates,
} from './discoverDevices';

const RUN = 'col-1';
const device = (n: number, phase = 'connecting'): CollectionEvent => ({ kind: 'device', runId: RUN, deviceId: `dev-${n}`, host: `192.0.2.${n}`, phase });
const identified = (n: number, os = 'example_os'): CollectionEvent => ({ kind: 'identified', runId: RUN, deviceId: `dev-${n}`, os, probe: 'show version' });
const planned = (n: number, steps: number): CollectionEvent => ({ kind: 'planned', runId: RUN, deviceId: `dev-${n}`, steps, skipped: 0 });
const step = (n: number, cmd: string, status = 'ok', context: string | null = null): CollectionEvent => ({ kind: 'step', runId: RUN, deviceId: `dev-${n}`, stepId: cmd, cmd, status, rows: 1, durationMs: 5, context });
const done = (n: number, failure: string | null = null, os: string | null = 'example_os'): CollectionEvent => ({ kind: 'deviceDone', runId: RUN, deviceId: `dev-${n}`, host: `192.0.2.${n}`, os, failure, commands: 0 });
const finished = (cancelled = false): CollectionEvent => ({ kind: 'finished', runId: RUN, devices: 0, failed: 0, cancelled });

describe('the live list of a collection run', () => {
  it('has a row per device: its address, its system once recognised, what it answered last and how far its plan has got', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [
      device(1), identified(1), planned(1, 4), step(1, 'show version'), step(1, 'show interfaces'),
    ]);
    const row = list.rows.get('dev-1');
    expect(row).toMatchObject({ address: '192.0.2.1', system: 'example_os', state: 'collecting', cmd: 'show interfaces', planned: 4, done: 2, failed: 0 });
    expect(rowProgress(row!)).toEqual({ total: 4, done: 2, refused: 0, failed: 0, remaining: 2 });
  });

  // A device that refuses a command answered it, and was counted as if it
  // had been read: `39 of 39`, with its MAC, ARP and VLAN tables missing.
  it('counts what a device refused apart from what it answered, and keeps what is missing for it', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [
      device(1), planned(1, 4), step(1, 'show version'), step(1, 'show ip arp', 'unsupported'), step(1, 'show vlan brief', 'unsupported'), step(1, 'show clock', 'timeout'),
      { ...done(1), refused: ['ARP table', 'VLANs'] } as CollectionEvent,
    ]);
    const row = list.rows.get('dev-1')!;
    expect(rowProgress(row)).toEqual({ total: 4, done: 1, refused: 2, failed: 1, remaining: 0 });
    expect(row).toMatchObject({ state: 'collected', missing: ['ARP table', 'VLANs'] });
    // Another login is another session, which has refused nothing yet.
    const again = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), step(1, 'show ip arp', 'unsupported'), device(1, 'second login'), step(1, 'show version')]);
    expect(rowProgress(again.rows.get('dev-1')!)).toEqual({ total: 1, done: 1, refused: 0, failed: 0, remaining: 0 });
  });

  it('follows a device from the dial to its end, and keeps why one failed', () => {
    let list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), device(2)]);
    expect([...list.rows.values()].map((r) => r.state)).toEqual(['dialling', 'dialling']);
    list = reduceDiscoverDevices(list, [device(2, 'retrying')]);
    expect(list.rows.get('dev-2')?.state).toBe('retrying');
    list = reduceDiscoverDevices(list, [identified(1), planned(1, 1), step(1, 'show version'), done(1), done(2, 'auth', null)]);
    expect(list.rows.get('dev-1')).toMatchObject({ state: 'collected', done: 1, failure: undefined });
    expect(list.rows.get('dev-2')).toMatchObject({ state: 'failed', failure: 'auth' });
    expect(discoverDeviceCounts(list)).toEqual({ collected: 1, failed: 1 });
  });

  it('counts a command that timed out or failed apart from the ones answered', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [
      device(1), planned(1, 5), step(1, 'show version'), step(1, 'show inventory', 'timeout'), step(1, 'show vlan', 'unsupported'), step(1, 'show lldp', 'error'),
    ]);
    expect(rowProgress(list.rows.get('dev-1')!)).toEqual({ total: 5, done: 1, refused: 1, failed: 2, remaining: 1 });
  });

  it('measures a device that answered more than its plan held against what it was asked', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), planned(1, 1), step(1, 'a'), step(1, 'b'), step(1, 'c', 'timeout')]);
    expect(rowProgress(list.rows.get('dev-1')!)).toEqual({ total: 3, done: 2, refused: 0, failed: 1, remaining: 0 });
  });

  it('has no bar for a device that has neither a plan nor an answer', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1)]);
    expect(rowProgress(list.rows.get('dev-1')!)).toBeNull();
  });

  it('says which context a command was asked in', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), step(1, 'show route', 'ok', 'vrf-a')]);
    expect(list.rows.get('dev-1')?.cmd).toBe('show route [vrf-a]');
  });

  it('starts a device over at another login: a new session has its own plan', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), planned(1, 3), step(1, 'a', 'timeout'), device(1, 'second login')]);
    expect(list.rows.get('dev-1')).toMatchObject({ state: 'authenticating', phase: 'second login', planned: null, done: 0, failed: 0 });
  });

  it('keeps a finished device finished: a late line does not make it look busy again', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), planned(1, 2), step(1, 'a'), done(1), step(1, 'b'), device(1, 'retrying'), identified(1, 'other_os')]);
    expect(list.rows.get('dev-1')).toMatchObject({ state: 'collected', done: 1, system: 'example_os' });
  });

  it('drops what is said of a device before the run named its address', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [step(9, 'show version'), planned(9, 3), identified(9)]);
    expect(list.rows.size).toBe(0);
  });

  it('lists a device first heard of part-way through its visit', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(6, 'second login'), device(7, 'retrying')]);
    expect(list.rows.get('dev-6')).toMatchObject({ address: '192.0.2.6', state: 'authenticating' });
    expect(list.rows.get('dev-7')).toMatchObject({ address: '192.0.2.7', state: 'retrying' });
  });

  it('lists a device whose end is the first thing heard of it', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [done(4, 'timeout')]);
    expect(list.rows.get('dev-4')).toMatchObject({ address: '192.0.2.4', state: 'failed', failure: 'timeout' });
  });

  it('ignores another run', () => {
    const before = newDiscoverDevices(RUN);
    const after = reduceDiscoverDevices(before, [{ kind: 'device', runId: 'col-other', deviceId: 'dev-1', host: '192.0.2.1', phase: 'connecting' }]);
    expect(after).toBe(before);
  });

  it('lists devices being worked on first, then the ones that failed, then the rest, each group in the order first seen', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), device(2), device(3), device(4), done(1), done(3, 'auth')]);
    expect(discoverDeviceRows(list).map((r) => r.address)).toEqual(['192.0.2.2', '192.0.2.4', '192.0.2.3', '192.0.2.1']);
  });

  it('lists a device that failed above the devices that were read, however late it was dialled', () => {
    // Seven read and an eighth that never answered: the list shows about
    // seven rows, and the one that needs looking at is not below them.
    const events: CollectionEvent[] = [];
    for (let n = 1; n <= 7; n += 1) events.push(device(n), done(n));
    events.push(device(8), done(8, 'timeout', null), finished());
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), events);
    expect(discoverDeviceRows(list).map((r) => r.id)).toEqual(['dev-8', 'dev-1', 'dev-2', 'dev-3', 'dev-4', 'dev-5', 'dev-6', 'dev-7']);
  });

  it('lists a device the run was stopped on as not finished, with what it had answered, and never as failed', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [
      device(1), identified(1), planned(1, 53), step(1, 'show version'), step(1, 'show vlan brief'), done(1, 'stopped'), finished(true),
    ]);
    expect(list.rows.get('dev-1')).toMatchObject({ state: 'skipped', failure: 'stopped', system: 'example_os', planned: 53, done: 2 });
    expect(discoverDeviceCounts(list)).toEqual({ skipped: 1 });
  });

  it('keeps whether a device had answered anything, which its system does not say: that is known from its last run', () => {
    const ended = { ...done(1, 'stopped'), answered: false } as CollectionEvent;
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), identified(1), ended, finished(true)]);
    expect(list.rows.get('dev-1')).toMatchObject({ system: 'example_os', answered: false });
  });

  it('says of a preview of the plan that each device was planned, not collected', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN, true), [device(1), identified(1), planned(1, 53), done(1), device(2), done(2, 'auth', null), finished()]);
    expect(list.rows.get('dev-1')).toMatchObject({ state: 'planned', planned: 53, done: 0 });
    expect(list.rows.get('dev-2')).toMatchObject({ state: 'failed', failure: 'auth' });
    expect(discoverDeviceCounts(list)).toEqual({ planned: 1, failed: 1 });
    // A run that reads its devices still says collected.
    const read = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), done(1)]);
    expect(read.rows.get('dev-1')?.state).toBe('collected');
  });

  it('leaves no device at work when the run is over', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), device(2), done(1), finished(true)]);
    expect(list.ended).toBe(true);
    expect(list.cancelled).toBe(true);
    expect(list.rows.get('dev-1')?.state).toBe('collected');
    expect(list.rows.get('dev-2')?.state).toBe('skipped');
  });

  it('keeps what each swept subnet came to', () => {
    const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [{ kind: 'scanned', runId: RUN, subnet: '192.0.2.0/24', tried: 254, answered: 3 }]);
    expect(list.sweeps).toEqual([{ subnet: '192.0.2.0/24', tried: 254, answered: 3 }]);
  });

  it('names a device from what is already known of its address, and from what the collector says', () => {
    const nameOf = (address: string) => (address === '192.0.2.1' ? 'core-example-1' : undefined);
    let list = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), device(2), { ...device(3), name: 'edge-example-3' } as CollectionEvent], nameOf);
    expect([...list.rows.values()].map((r) => r.name)).toEqual(['core-example-1', undefined, 'edge-example-3']);
    list = reduceDiscoverDevices(list, [{ ...done(2), name: 'access-example-2' } as CollectionEvent]);
    expect(list.rows.get('dev-2')?.name).toBe('access-example-2');
    // What the finished run read each device's name as.
    list = nameDiscoverDevices(list, new Map([['192.0.2.3', 'edge-example-3.example.net']]));
    expect(list.rows.get('dev-3')?.name).toBe('edge-example-3.example.net');
  });

  it('copies the map once for a batch and leaves an unchanged row the object it was', () => {
    const first = reduceDiscoverDevices(newDiscoverDevices(RUN), [device(1), device(2), planned(1, 3)]);
    const untouched = first.rows.get('dev-2');
    const next = reduceDiscoverDevices(first, [step(1, 'a'), step(1, 'b'), step(1, 'c')]);
    expect(next.rows).not.toBe(first.rows);
    expect(next.rows.get('dev-2')).toBe(untouched);
    expect(first.rows.get('dev-1')?.done, 'the list before is not written into').toBe(0);
    expect(next.rows.get('dev-1')?.done).toBe(3);
  });

  it('reduces a run of several hundred devices a batch at a time', () => {
    let list = newDiscoverDevices(RUN);
    for (let n = 0; n < 500; n += 1) list = reduceDiscoverDevices(list, [{ kind: 'device', runId: RUN, deviceId: `dev-${n}`, host: `host-${n}.example`, phase: 'connecting' }, { kind: 'planned', runId: RUN, deviceId: `dev-${n}`, steps: 40, skipped: 0 }]);
    // Forty batches of the kind a tenth of a second gathers.
    for (let batch = 0; batch < 40; batch += 1) {
      const events: CollectionEvent[] = [];
      for (let n = 0; n < 500; n += 1) events.push({ kind: 'step', runId: RUN, deviceId: `dev-${n}`, stepId: `s${batch}`, cmd: `show thing ${batch}`, status: 'ok', rows: 1, durationMs: 1, context: null });
      list = reduceDiscoverDevices(list, events);
    }
    expect(list.rows.size).toBe(500);
    expect(list.rows.get('dev-499')?.done).toBe(40);
    expect(discoverDeviceRows(list)).toHaveLength(500);
  });
});

describe('the counts of the list, as filters', () => {
  // Three devices read, two that failed, one still being read.
  const list = reduceDiscoverDevices(newDiscoverDevices(RUN), [
    device(1), device(2), device(3), device(4), device(5), device(6),
    done(1), done(2), done(3), done(4, 'auth'), done(5, 'timeout'), identified(6), planned(6, 2),
  ]);
  const rows = discoverDeviceRows(list);
  const counts = discoverDeviceCounts(list);
  const chosen = (...states: CrawlRowState[]) => new Set(states);

  it('are a chip for each state a device is in, in the order they are counted', () => {
    expect(discoverStateChips(counts, chosen())).toEqual([
      { state: 'collecting', count: 1, on: false },
      { state: 'collected', count: 3, on: false },
      { state: 'failed', count: 2, on: false },
    ]);
  });

  it('show only the devices in a state that is chosen, and those of several chosen together', () => {
    expect(rowsInStates(rows, chosen('failed')).map((r) => r.address).sort()).toEqual(['192.0.2.4', '192.0.2.5']);
    expect(rowsInStates(rows, chosen('failed', 'collecting')).map((r) => r.address).sort()).toEqual(['192.0.2.4', '192.0.2.5', '192.0.2.6']);
    expect(discoverStateChips(counts, chosen('failed')).map((c) => [c.state, c.on])).toEqual([['collecting', false], ['collected', false], ['failed', true]]);
  });

  it('show every device where no state is chosen, as the same list', () => {
    expect(rowsInStates(rows, chosen())).toBe(rows);
  });

  it('keep the chip of a chosen state its last device has left, so that the filter can be taken off', () => {
    // The device still being read ends: nothing is collecting any more.
    const ended = reduceDiscoverDevices(list, [done(6)]);
    const chips = discoverStateChips(discoverDeviceCounts(ended), chosen('collecting'));
    expect(chips).toEqual([
      { state: 'collecting', count: 0, on: true },
      { state: 'collected', count: 4, on: false },
      { state: 'failed', count: 2, on: false },
    ]);
    expect(rowsInStates(discoverDeviceRows(ended), chosen('collecting'))).toEqual([]);
    // Unchosen, a state with no device has no chip.
    expect(discoverStateChips(discoverDeviceCounts(ended), chosen()).map((c) => c.state)).toEqual(['collected', 'failed']);
  });
});
