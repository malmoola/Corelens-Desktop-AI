/**
 * A sweep goes on with no panel on the screen, and each sweep is its own
 * table.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';

import { ipc, type SweepEvent } from './ipc';
import { projectLeft } from './projectLeft';
import {
  flushSweepRows, sweepHits, sweepProgress, sweepRunning, sweepSnmpNote, sweepSummary, sweepTable, updateSweepTable, watchSweepRuns,
} from './sweepRun';

let speak: (e: unknown) => void = () => undefined;
function backend() {
  vi.spyOn(ipc, 'onSweepEvent').mockImplementation(async (h) => {
    speak = (e) => h(e as SweepEvent);
    return () => undefined;
  });
  watchSweepRuns();
}
const alive = (ip: string) => ({ kind: 'alive', ip, rttMs: 1 });

/** Frames the page asked for, run only when the test says a frame passes. */
let frames: (() => void)[] = [];
function nextFrame() {
  const due = frames;
  frames = [];
  for (const f of due) f();
}
vi.stubGlobal('requestAnimationFrame', (f: () => void) => {
  frames.push(f);
  return frames.length;
});

afterEach(() => {
  projectLeft();
  frames = [];
});

describe('a ping sweep with no panel on the screen', () => {
  it('is still heard: what answers, how far it has got, and its end', async () => {
    backend();
    await Promise.resolve();
    sweepRunning.set(true);
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.10'));
    speak({ kind: 'progress', done: 100, total: 254 });
    speak(alive('192.0.2.11'));
    // A row repeated is listed once.
    speak(alive('192.0.2.10'));
    nextFrame();
    expect(sweepHits.get().map((h) => h.ip)).toEqual(['192.0.2.10', '192.0.2.11']);
    expect(sweepProgress.get()).toEqual({ done: 100, total: 254 });
    speak({ kind: 'finished', alive: 2, scanned: 254, cancelled: false });
    expect(sweepRunning.get()).toBe(false);
    expect(sweepSummary.get()).toBe('2 of 254 addresses answered');
  });

  it('starts a new table with each sweep, the same addresses listed again', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.10'));
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false });
    expect(sweepHits.get().map((h) => h.ip), 'the finished sweep\'s row was not in its table').toEqual(['192.0.2.10']);
    speak({ kind: 'started', total: 254 });
    expect(sweepHits.get(), 'the last sweep\'s rows were carried into the next').toEqual([]);
    speak(alive('192.0.2.10'));
    nextFrame();
    expect(sweepHits.get().map((h) => h.ip), 'an address the last sweep found was left out of this one').toEqual(['192.0.2.10']);
  });
});

describe('a sweep that ends', () => {
  it('lists its hosts in address order, not the order they answered in', () => {
    speak({ kind: 'started', total: 254 });
    for (const ip of ['192.0.2.100', '192.0.2.9', '192.0.2.21', '192.0.2.10']) speak(alive(ip));
    nextFrame();
    expect(sweepHits.get().map((h) => h.ip), 'rows are listed as they answer while it runs').toEqual(['192.0.2.100', '192.0.2.9', '192.0.2.21', '192.0.2.10']);
    speak({ kind: 'finished', alive: 4, scanned: 254, cancelled: false });
    expect(sweepHits.get().map((h) => h.ip)).toEqual(['192.0.2.9', '192.0.2.10', '192.0.2.21', '192.0.2.100']);
  });
});

describe('rows arriving in a burst', () => {
  it('are added once a frame, together, not one table copy per row', () => {
    speak({ kind: 'started', total: 65534 });
    let changes = 0;
    const stop = sweepHits.subscribe(() => (changes += 1));
    for (let i = 1; i <= 200; i += 1) speak(alive(`198.51.100.${i}`));
    expect(sweepHits.get(), 'a row was added before its frame').toEqual([]);
    expect(frames, 'one frame asked for the whole burst').toHaveLength(1);
    nextFrame();
    stop();
    expect(changes).toBe(1);
    expect(sweepHits.get()).toHaveLength(200);
    expect(sweepHits.get()[0]).toMatchObject({ ip: '198.51.100.1', picked: true, ports: [] });
    // The next row asks for a frame of its own.
    speak(alive('198.51.100.201'));
    expect(frames).toHaveLength(1);
  });

  it('are all in the table when the sweep finishes, without waiting for a frame', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.20'));
    speak(alive('192.0.2.21'));
    speak({ kind: 'finished', alive: 2, scanned: 254, cancelled: false });
    expect(sweepHits.get().map((h) => h.ip)).toEqual(['192.0.2.20', '192.0.2.21']);
    // The frame still to come does not add them a second time.
    nextFrame();
    expect(sweepHits.get()).toHaveLength(2);
  });

  it('of a closed project never reach the next one\'s table', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.30'));
    projectLeft();
    nextFrame();
    flushSweepRows();
    expect(sweepHits.get()).toEqual([]);
  });

  it('of an earlier sweep are not added to the one that has just started', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.40'));
    speak({ kind: 'started', total: 254 });
    nextFrame();
    expect(sweepHits.get()).toEqual([]);
  });
});

describe('an answer about a table\'s hosts', () => {
  const snmp = { name: 'LAB-SW-01', vendor: null, model: null, serial: null, class: 'switch' as const };
  const identified = (prev: ReturnType<typeof sweepHits.get>) => prev.map((h) => ({ ...h, snmp }));

  it('is written into the table it was asked of', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.50'));
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false });
    const asked = sweepTable.get();
    expect(updateSweepTable(asked, identified)).toBe(true);
    expect(sweepHits.get()[0]?.snmp).toEqual(snmp);
  });

  it('is not written into the next sweep\'s rows for the same addresses', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.51'));
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false });
    const asked = sweepTable.get();
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.51'));
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false });
    expect(updateSweepTable(asked, identified)).toBe(false);
    expect(sweepHits.get()[0]?.snmp, 'an answer about the last sweep\'s host was put on this one').toBeUndefined();
  });

  it('is not written into another project\'s table', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.52'));
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false });
    const asked = sweepTable.get();
    projectLeft();
    sweepHits.set([{ ip: '192.0.2.52', rttMs: 1, hostname: null, nameSource: null, mac: null, vendor: null, ports: [],
      serial: null, product: null, webServer: null, webTitle: null, picked: true }]);
    expect(updateSweepTable(asked, identified)).toBe(false);
    expect(sweepHits.get()[0]?.snmp, 'an answer from the closed project was put on this one').toBeUndefined();
  });

  // The note is kept with the rows so it is there after another tab was
  // shown, and so it must go when the rows do.
  it('leaves no note about the last table\'s hosts on the next table', () => {
    speak({ kind: 'started', total: 254 });
    speak(alive('192.0.2.53'));
    speak({ kind: 'finished', alive: 1, scanned: 254, cancelled: false });
    sweepSnmpNote.set('Asked 1 host over SNMP: 1 said what they are, 0 refused the credential, 0 gave no answer.');
    speak({ kind: 'started', total: 254 });
    expect(sweepSnmpNote.get()).toBeNull();
    sweepSnmpNote.set('a note');
    projectLeft();
    expect(sweepSnmpNote.get()).toBeNull();
  });
});
