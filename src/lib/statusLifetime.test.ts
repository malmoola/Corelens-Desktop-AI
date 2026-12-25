/**
 * The status line does not keep what it said for ever: it goes by itself
 * once somebody has had the time to read it, when the next run starts, and
 * never while it is being read.
 */
import { describe, expect, it } from 'vitest';

import { lifetimeMs, LONGEST_MS, READ_MS, SHORTEST_MS, statusLifetime, WITH_PATH_MS } from './statusLifetime';

/** A clock and its timers, moved by hand. */
function world() {
  let now = 0;
  let act = 0;
  let held = false;
  const timers: { at: number; run: () => void }[] = [];
  const cleared: string[] = [];
  const life = statusLifetime({
    now: () => now,
    act: () => act,
    later: (run, ms) => {
      const timer = { at: now + ms, run };
      timers.push(timer);
      return timer;
    },
    cancel: (timer) => {
      const at = timers.indexOf(timer as (typeof timers)[number]);
      if (at >= 0) timers.splice(at, 1);
    },
    held: () => held,
    clear: (message) => cleared.push(message),
  });
  /** Lets `ms` pass, running what comes due on the way, in order. What is
   *  done after it is another act, however short the time. */
  const pass = (ms: number) => {
    const until = now + ms;
    act += 1;
    for (;;) {
      const due = timers.filter((t) => t.at <= until).sort((a, b) => a.at - b.at)[0];
      if (!due) break;
      timers.splice(timers.indexOf(due), 1);
      now = due.at;
      due.run();
    }
    now = until;
  };
  return { life, pass, cleared, hold: (on: boolean) => { held = on; } };
}

describe('how long a line stays', () => {
  it('is never under ten seconds, grows with its length, and has a longest', () => {
    expect(lifetimeMs('Saved.', false)).toBe(SHORTEST_MS);
    expect(lifetimeMs('x'.repeat(200), false)).toBe(17_000);
    expect(lifetimeMs('x'.repeat(5000), false)).toBe(LONGEST_MS);
    expect(SHORTEST_MS).toBeGreaterThanOrEqual(10_000);
  });

  it('is longer for a line that offers the way to a file it wrote', () => {
    expect(lifetimeMs('Exported to /home/example/report.pdf', true)).toBe(WITH_PATH_MS);
    expect(lifetimeMs('x'.repeat(5000), true)).toBe(LONGEST_MS);
  });
});

describe('the status line', () => {
  it('gives the same words said again their own time', () => {
    const w = world();
    w.life.input();
    w.life.said('Give a login first.', false);
    w.pass(9_000);
    w.life.input();
    w.life.said('Give a login first.', false);
    w.pass(2_000);
    expect(w.cleared).toEqual([]);
    w.pass(SHORTEST_MS);
    expect(w.cleared).toEqual(['Give a login first.']);
  });

  it('goes by itself once somebody has had the time to read it', () => {
    const w = world();
    w.life.input();
    w.life.said('Arranged 7 devices into 2 layers.', false);
    w.pass(SHORTEST_MS - 1);
    expect(w.cleared).toEqual([]);
    w.pass(1);
    expect(w.cleared).toEqual(['Arranged 7 devices into 2 layers.']);
  });

  it('waits for somebody to be at the window before its time starts', () => {
    const w = world();
    w.life.input();
    w.pass(60_000);
    // Said with nobody there: a save that failed while the person was away.
    w.life.said('Not saved: the disk is full.', false);
    w.pass(600_000);
    expect(w.cleared, 'it went unread').toEqual([]);
    w.life.input();
    w.pass(SHORTEST_MS - 1);
    expect(w.cleared).toEqual([]);
    w.pass(1);
    expect(w.cleared).toEqual(['Not saved: the disk is full.']);
  });

  it('starts over for the next thing said, and takes only what it timed', () => {
    const w = world();
    w.life.input();
    w.life.said('Applied 4 of 4 changes.', false);
    w.pass(8_000);
    w.life.input();
    w.life.said('Loaded the Example profile.', false);
    w.pass(SHORTEST_MS - 1);
    expect(w.cleared).toEqual([]);
    w.pass(1);
    expect(w.cleared).toEqual(['Loaded the Example profile.']);
  });

  it('stays while it is pointed at, and goes after it is let go', () => {
    const w = world();
    w.life.input();
    w.life.said('Backed up 4 devices.', false);
    w.hold(true);
    w.pass(120_000);
    expect(w.cleared).toEqual([]);
    w.hold(false);
    w.pass(10_000);
    expect(w.cleared).toEqual(['Backed up 4 devices.']);
  });

  it('goes when a run starts, once it has been up long enough to read', () => {
    const w = world();
    w.life.input();
    w.life.said('Loaded the Example profile.', false);
    w.pass(READ_MS);
    w.life.runStarted();
    expect(w.cleared).toEqual(['Loaded the Example profile.']);
    // And its own timer does not take the next line with it.
    w.life.said('Discovery started.', false);
    w.pass(SHORTEST_MS - 1);
    expect(w.cleared).toEqual(['Loaded the Example profile.']);
  });

  it('is left by the run its own press started', () => {
    const w = world();
    w.life.input();
    w.life.said('Backing up 4 devices to /home/example/backups.', false);
    w.pass(200);
    w.life.runStarted();
    expect(w.cleared).toEqual([]);
  });

  it('is left by a run that starts before anybody has read it', () => {
    const w = world();
    w.pass(60_000);
    w.life.said('The page started again; monitoring was stopped.', false);
    w.pass(60_000);
    w.life.runStarted();
    expect(w.cleared).toEqual([]);
  });

  it('times nothing once the line is empty', () => {
    const w = world();
    w.life.input();
    w.life.said('Saved.', false);
    w.life.said(null, false);
    w.pass(120_000);
    expect(w.cleared).toEqual([]);
  });
});

describe('when the diagram moves on from what the line describes', () => {
  const laidOut = 'Laid out 7 devices on this page. Undo puts it back.';

  it('an undo takes it away at once: it has just been put back', () => {
    const w = world();
    w.life.input();
    w.life.stepped('on', false);
    w.life.said(laidOut, false);
    w.pass(50);
    w.life.stepped('back', false);
    expect(w.cleared).toEqual([laidOut]);
  });

  it('so does another page, for a line that moved nothing', () => {
    const w = world();
    w.life.input();
    w.life.said('The selection is already laid out this way.', false, true);
    w.pass(800);
    w.life.stepped('back', false);
    expect(w.cleared).toHaveLength(1);
  });

  it('the next step takes away a line about the last one', () => {
    const w = world();
    w.life.stepped('on', false);
    w.life.said(laidOut, false);
    w.pass(1000);
    w.life.stepped('on', false);
    expect(w.cleared).toEqual([laidOut]);
  });

  it('leaves how a run ended, said while the pointer was moving over the diagram', () => {
    const w = world();
    w.life.input();
    w.pass(100);
    w.life.said('Backup failed: the folder is not there.', false);
    w.life.input();
    w.pass(300);
    w.life.stepped('back', false);
    expect(w.cleared, 'another page').toEqual([]);
    w.life.stepped('on', false);
    expect(w.cleared).toEqual([]);
  });

  it('leaves a save that failed its whole time, whatever is done on the diagram meanwhile', () => {
    const w = world();
    const failed = 'Saved on this machine, but not to the shared folder: it is offline.';
    // The step first, the save by hand a moment after it.
    w.life.stepped('on', false);
    w.pass(120);
    w.life.input();
    w.life.said(failed, false);
    for (const how of ['back', 'on', 'back', 'on'] as const) {
      w.pass(READ_MS - 600);
      w.life.input();
      w.life.stepped(how, false);
    }
    expect(w.cleared).toEqual([]);
    w.pass(SHORTEST_MS);
    expect(w.cleared).toEqual([failed]);
  });

  it('a line that goes on is still about what it was about', () => {
    const w = world();
    w.life.stepped('on', false);
    w.life.said(laidOut, false);
    w.pass(400);
    w.life.said(`${laidOut} Links are drawn without hops here.`, false);
    w.pass(400);
    w.life.stepped('back', false);
    expect(w.cleared).toHaveLength(1);
    w.pass(400);
    w.life.said('Not saved: the disk is full.', false);
    w.pass(400);
    w.life.said('Not saved: the disk is full. Links are drawn without hops here.', false);
    w.pass(400);
    w.life.stepped('back', false);
    expect(w.cleared).toHaveLength(1);
  });

  it('leaves the line said by the same act, whichever came first', () => {
    const w = world();
    w.life.input();
    w.life.said('Shown on page 2.', false);
    w.life.stepped('back', false);
    w.life.said('Laid out.', false);
    w.life.stepped('on', false);
    expect(w.cleared).toEqual([]);
  });

  it('leaves what a run said, and a file it wrote', () => {
    const w = world();
    w.life.said('Backup finished: 3 devices.', false);
    w.pass(60_000);
    w.life.stepped('back', false);
    expect(w.cleared).toEqual([]);
    w.life.input();
    w.life.said('Exported to /home/example/report.pdf', true);
    w.pass(READ_MS + 1);
    w.life.stepped('back', true);
    expect(w.cleared).toEqual([]);
  });
});
