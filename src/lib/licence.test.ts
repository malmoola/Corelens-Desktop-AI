import { describe, expect, it } from 'vitest';

import type { LicenceView } from './ipc';
import { licenceLoadFailure, licenceNotice, licenceNotLoaded, licenceReason, licenceSentence } from './licence';

const base: LicenceView = {
  state: 'trial', readOnly: false, daysLeft: 14, trialEnds: '2026-12-17', customer: null, licenceId: null,
  expiry: null, seats: null, features: [], problem: null, clockBack: false,
};
const licensed = { ...base, customer: 'Example Co', licenceId: 'LIC-1', expiry: '2027-12-31', seats: 5, trialEnds: null };

describe('the licence state in words', () => {
  it('counts the trial down', () => {
    expect(licenceSentence(base)).toBe('Trial: 14 days left, to 2026-12-17.');
    expect(licenceSentence({ ...base, daysLeft: 1 })).toBe('Trial: 1 day left, to 2026-12-17.');
    expect(licenceNotice(base)).toEqual({ tone: 'trial', text: 'Trial: 14 days left', short: 'Trial: 14 days' });
    // Its last days are said as a warning, which the top bar never leaves out.
    expect(licenceNotice({ ...base, daysLeft: 4 })?.tone).toBe('trial');
    for (const daysLeft of [3, 1, 0]) expect(licenceNotice({ ...base, daysLeft })?.tone).toBe('expiring');
  });

  it('says nothing in the chrome while licensed, and who it is licensed to in Settings', () => {
    const v = { ...licensed, state: 'licensed' as const, daysLeft: 300 };
    expect(licenceNotice(v)).toBeNull();
    expect(licenceSentence(v)).toBe('Licensed to Example Co until 2027-12-31.');
  });

  it('warns within the last days of a licence, and on its last day', () => {
    const v = { ...licensed, state: 'expiring' as const, daysLeft: 9 };
    expect(licenceNotice(v)).toEqual({ tone: 'expiring', text: 'Licence expires in 9 days', short: 'Licence: 9 days' });
    expect(licenceSentence(v)).toContain('expires on 2027-12-31, in 9 days');
    expect(licenceNotice({ ...v, daysLeft: 0 })?.text).toBe('Licence expires today');
  });

  it('says read-only, why, and what to do', () => {
    const over = { ...base, state: 'trialOver' as const, readOnly: true, daysLeft: null };
    expect(licenceNotice(over)).toEqual({ tone: 'readOnly', text: 'Read-only: licence needed', short: 'Read-only' });
    expect(licenceSentence(over)).toBe('Read-only: the 14-day trial ended on 2026-12-17. Projects can be looked at; load a licence file to work in them again.');
    const expired = { ...licensed, state: 'expired' as const, readOnly: true };
    expect(licenceSentence(expired)).toContain('the licence for Example Co expired on 2027-12-31');
  });

  it('says why a licence is not used in its own words, for each reason it knows', () => {
    expect(licenceReason('otherComputer', 'backend')).toMatch(/issued for another computer/);
    expect(licenceReason('otherComputer', 'backend')).toMatch(/request code/);
    expect(licenceReason('unbound', 'backend')).toMatch(/not tied to a computer/);
    expect(licenceReason('signature', 'backend')).toMatch(/signature does not match/);
    expect(licenceReason('expired', 'backend', '2026-11-30')).toBe('This licence expired on 2026-11-30.');
    expect(licenceReason('noMachine', 'backend')).toMatch(/could not read this computer’s identifier/);
    // A reason it has no words for is said in the backend's sentence.
    expect(licenceReason('newer', 'This licence is in format version 9.')).toBe('This licence is in format version 9.');
    expect(licenceReason(null, 'as sent')).toBe('as sent');
  });

  it('reads a refused load whether it came as a reason or as a sentence', () => {
    expect(licenceLoadFailure({ kind: 'otherComputer', message: 'x', expiry: null })).toMatch(/another computer/);
    expect(licenceLoadFailure('a sentence')).toBe('a sentence');
  });

  // Any file can be chosen. One that is no licence is said to be that, in
  // words, once, and never as a parser's message.
  it('says a file that is no licence is not one, and what to choose', () => {
    const said = licenceNotLoaded({ kind: 'malformed', message: 'This is not a readable Corelens licence file: it is not the expected JSON (expected value at line 1 column 1).', expiry: null });
    expect(said).toBe('This is not a Corelens licence file. Choose the file your supplier sent you.');
    expect(licenceNotLoaded({ kind: 'signature', message: 'backend', expiry: null })).toMatch(/^That licence was not loaded: /);
  });
});
