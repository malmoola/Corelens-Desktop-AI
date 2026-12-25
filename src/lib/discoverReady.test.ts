import { describe, expect, it } from 'vitest';

import { canDiscover, fromVault, readyLine, runBar, type DiscoverReady } from './discoverReady';

const form = (over: Partial<DiscoverReady> = {}): DiscoverReady => ({ seed: true, login: true, vaultLocked: false, portsOk: true, jumpIncomplete: false, ...over });

describe('the run bar before any run', () => {
  it('says the run is ready only when Discover can start', () => {
    expect(readyLine(form())).toBe('Ready to discover.');
    expect(canDiscover(form())).toBe(true);
  });

  it('asks for the seed and the login that are missing', () => {
    expect(readyLine(form({ seed: false, login: false }))).toBe('Ready. Type a seed and a login, then Discover.');
    expect(readyLine(form({ seed: false }))).toBe('Ready. Type a seed, then Discover.');
    expect(readyLine(form({ login: false }))).toBe('Ready. Type or choose a login, then Discover.');
  });

  it('names a port that is no port, which keeps Discover from starting', () => {
    const bad = form({ portsOk: false });
    expect(canDiscover(bad)).toBe(false);
    expect(readyLine(bad)).toBe('The port must be a number from 1 to 65535 before Discover can start.');
  });

  it('names a jump server left half given', () => {
    const half = form({ jumpIncomplete: true });
    expect(canDiscover(half)).toBe(false);
    expect(readyLine(half)).toBe('Give the jump server\'s address and choose its own saved login before Discover can start.');
  });

  it('names the locked vault the run would take a login from', () => {
    const shut = form({ vaultLocked: true });
    expect(canDiscover(shut)).toBe(false);
    expect(readyLine(shut)).toBe('The vault holding this project’s saved logins is locked. Unlock it under How to log in, then Discover.');
    // A login still to be typed is asked for first.
    expect(readyLine(form({ vaultLocked: true, login: false }))).toBe('Ready. Type or choose a login, then Discover.');
  });

  // A typed login is enough by itself; one chosen from the vault is not.
  it('waits for a locked vault only where a login in it was chosen for the run', () => {
    expect(fromVault({ shut: true, chosen: false, kept: 2 })).toEqual({ waits: false, leftOut: 2 });
    expect(fromVault({ shut: true, chosen: true, kept: 2 })).toEqual({ waits: true, leftOut: 0 });
    expect(fromVault({ shut: false, chosen: false, kept: 2 })).toEqual({ waits: false, leftOut: 0 });
    expect(fromVault({ shut: true, chosen: false, kept: 0 })).toEqual({ waits: false, leftOut: 0 });
  });

  it('says before the run, while it goes on and after it, how many kept logins are left out', () => {
    const before = runBar(form(), null, false, { now: 2, ofRun: 0 });
    expect(before.line).toBe('Ready to discover.');
    expect(before.note).toMatch(/the 2 logins this project keeps are left out/);
    expect(runBar(form(), null, true, { now: 2, ofRun: 2 }).note).toMatch(/2 logins this project keeps were left out of it/);
    expect(runBar(form({ login: false }), 'Collected 7 devices, 0 failed.', false, { now: 2, ofRun: 1 }).note).toMatch(/the login this project keeps was left out of it/);
    // Not said of a run that could not start, nor where none was left out.
    expect(runBar(form({ login: false }), null, false, { now: 2, ofRun: 0 }).note).toBeNull();
    expect(runBar(form(), 'Collected 7 devices, 0 failed.', false, { now: 0, ofRun: 0 }).note).toBeNull();
  });

  it('never says ready while the button is off, whatever is missing', () => {
    const both = [true, false];
    for (const seed of both) for (const login of both) for (const vaultLocked of both) for (const portsOk of both) for (const jumpIncomplete of both) {
      const f = { seed, login, vaultLocked, portsOk, jumpIncomplete };
      expect(readyLine(f) === 'Ready to discover.', JSON.stringify(f)).toBe(canDiscover(f));
    }
  });
});

describe('the run bar after a run', () => {
  const ended = 'Collected 7 devices, 0 failed.';

  it('still says how it ended, and names what the grey button waits for', () => {
    expect(runBar(form({ login: false }), ended, false)).toEqual({ line: ended, needs: 'Ready. Type or choose a login, then Discover.', note: null });
    expect(runBar(form(), ended, false)).toEqual({ line: ended, needs: null, note: null });
  });

  it('is one line before a run, and asks for nothing while one goes on', () => {
    expect(runBar(form({ seed: false }), null, false)).toEqual({ line: 'Ready. Type a seed, then Discover.', needs: null, note: null });
    expect(runBar(form({ login: false }), 'Collecting 192.0.2.1', true)).toEqual({ line: 'Collecting 192.0.2.1', needs: null, note: null });
    expect(runBar(form(), null, true).line).toBe('Discovering…');
  });
});
