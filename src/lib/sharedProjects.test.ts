import { describe, expect, it } from 'vitest';

import type { KeptStatus, LockView } from './ipc';
import { copyToOpen, folderName, heldBy, personName, refusedBy } from './sharedProjects';

const when = (ms: number) => `t${ms}`;
const lock = (over: Partial<LockView> = {}): LockView =>
  ({ engineer: 'alex', machine: 'desk-7', sinceMs: 10, seenMs: 20, mine: false, stale: false, ...over });
const status = (over: Partial<KeptStatus> = {}): KeptStatus =>
  ({ folder: '/shared/branch-12', exists: true, updatedAt: 500, seenAt: null, lock: null, ...over });

describe('which copy of a kept project opens', () => {
  it('the shared copy when it is newer, saying who saved it', () => {
    expect(copyToOpen(100, status(), when)).toEqual({ use: 'shared', notice: 'Opened the shared copy saved t500.' });
    expect(copyToOpen(100, status({ lock: lock() }), when).notice).toBe('Opened the shared copy saved t500 by alex on desk-7.');
    // One's own lock names nobody.
    expect(copyToOpen(100, status({ lock: lock({ mine: true }) }), when).notice).toBe('Opened the shared copy saved t500.');
  });

  it("this machine's copy when it is as new or newer, quietly", () => {
    expect(copyToOpen(500, status(), when)).toEqual({ use: 'local', notice: null });
    expect(copyToOpen(900, status(), when)).toEqual({ use: 'local', notice: null });
    expect(copyToOpen(900, null, when)).toEqual({ use: 'local', notice: null });
  });

  it("this machine's copy, and says so, when the shared one is gone", () => {
    const r = copyToOpen(100, status({ exists: false, updatedAt: null }), when);
    expect(r.use).toBe('local');
    expect(r.notice).toBe("The shared copy in /shared/branch-12 is missing, so this is this machine's copy.");
  });

  it("this machine's copy, with the reason, when the folder is away or the copy cannot be read", () => {
    const r = copyToOpen(100, status({ exists: false, updatedAt: null, problem: '/shared/branch-12 is not there' }), when);
    expect(r.use).toBe('local');
    // What follows for the person first: the line is cut where the room
    // ends, and a folder's path is often longer than that.
    expect(r.notice).toMatch(/^What you save stays on this computer until the shared folder is back\. .*: \/shared\/branch-12 is not there\.$/);
  });
});

// Which copy opens was decided by the clock alone: the later stamp won.
// A stamp is not the same as having read the other's work. A local copy
// stamped later for any reason opened in place of a colleague's newer
// work, in silence, and its next save replaced that work. What this
// machine last read from or wrote to the folder says which side moved.
describe('which copy opens, judged against what this machine last saw of the folder', () => {
  it("this machine's copy, quietly, when the shared one has not changed since", () => {
    // Saved here while the share could not be reached: ours moved, theirs did not.
    expect(copyToOpen(900, status({ updatedAt: 500, seenAt: 500 }), when)).toEqual({ use: 'local', notice: null });
    expect(copyToOpen(500, status({ updatedAt: 500, seenAt: 500 }), when)).toEqual({ use: 'local', notice: null });
  });

  it('the shared copy when only it has moved on, whatever the clocks say', () => {
    expect(copyToOpen(500, status({ updatedAt: 800, seenAt: 500 }), when)).toEqual({ use: 'shared', notice: 'Opened the shared copy saved t800.' });
    // A colleague whose clock is behind saved after this machine did: by
    // the clock theirs is the older, and it is the one with new work in it.
    expect(copyToOpen(500, status({ updatedAt: 450, seenAt: 500 }), when).use).toBe('shared');
  });

  it('asks when both have moved on, and never picks by the clock', () => {
    // Archived and restored by an earlier version, or saved while the share
    // was away, with a colleague's save in between.
    expect(copyToOpen(900, status({ updatedAt: 800, seenAt: 500 }), when)).toEqual({ use: 'ask', notice: null });
    expect(copyToOpen(700, status({ updatedAt: 800, seenAt: 500 }), when)).toEqual({ use: 'ask', notice: null });
  });

  it('the same copy on both sides is nothing to ask about', () => {
    expect(copyToOpen(800, status({ updatedAt: 800, seenAt: 500 }), when)).toEqual({ use: 'local', notice: null });
  });
});

describe('a lock held by somebody else', () => {
  it('is a banner naming them, and what comes of both saving', () => {
    expect(heldBy(lock(), when)).toBe('alex on desk-7 has this project open since t10. If you both save, the second to save is asked which copy to use, and the other copy is kept.');
  });

  it('names everybody else who has it open', () => {
    expect(heldBy(lock({ others: [{ engineer: 'robin', machine: 'lab-2', sinceMs: 30 }] }), when)).toMatch(/^alex on desk-7 has this project open since t10\. So has robin on lab-2 \(t30\)\. If/);
  });

  it('tells the one who holds the lock who has come since', () => {
    const mine = lock({ mine: true, others: [{ engineer: 'casey', machine: 'desk-9', sinceMs: 30 }] });
    expect(heldBy(mine, when)).toMatch(/^casey on desk-9 also has this project open since t30\. If/);
  });

  it("is nothing when the lock is free, this machine's, or left behind", () => {
    expect(heldBy(null, when)).toBeNull();
    expect(heldBy(lock({ mine: true }), when)).toBeNull();
    expect(heldBy(lock({ stale: true }), when)).toBeNull();
  });
});

describe('who saved the shared copy', () => {
  it('is who the copy says, before whoever has the project open', () => {
    const who = { engineer: 'casey', machine: 'desk-9' };
    expect(personName(who)).toBe('casey on desk-9');
    expect(personName(null)).toBeNull();
    expect(copyToOpen(100, status({ savedBy: who, lock: lock() }), when).notice).toBe('Opened the shared copy saved t500 by casey on desk-9.');
  });
});

describe('a copy that was set aside for the shared one', () => {
  it('is asked about, though nothing was changed here since', () => {
    expect(copyToOpen(500, status({ updatedAt: 800, seenAt: 500, setAside: [500] }), when)).toEqual({ use: 'ask', notice: null });
    expect(copyToOpen(500, status({ updatedAt: 800, seenAt: 500, setAside: [400] }), when).use).toBe('shared');
  });
});

describe('the folder a project is kept under', () => {
  it('is its name as a plain folder name', () => {
    expect(folderName('Branch 12 refresh', 'x')).toBe('branch-12-refresh');
    expect(folderName('  Café — HQ / core  ', 'x')).toBe('cafe-hq-core');
    expect(folderName('../escape', 'x')).toBe('escape');
    expect(folderName('///', 'p-1')).toBe('p-1');
  });
});

// What a save answers with is the stamp of the stored copy it would not
// replace, or nothing. Only a stamp is a refusal: anything else the
// backend, or something standing in for it, answers with is a save that
// was made, and must not raise the banner or keep a project from closing.
describe('what counts as a refused save', () => {
  it('a stamp, and nothing else', () => {
    expect(refusedBy(1756000000000)).toBe(1756000000000);
    for (const saved of [null, undefined, [], {}, '', 'ok', true, Number.NaN]) expect(refusedBy(saved), JSON.stringify(saved)).toBeNull();
  });
});
