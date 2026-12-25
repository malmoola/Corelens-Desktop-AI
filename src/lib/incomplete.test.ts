import { describe, expect, it } from 'vitest';

import { howJudged, incompleteNote, partNotes, readInPart } from './incomplete';
import type { CrawledDevice } from './ipc';

describe('a device a run read in part', () => {
  it('says the run was stopped, and what was not read, in the words the run gave', () => {
    expect(incompleteNote({ reason: 'stopped', notRead: ['ports', 'VLANs', 'MAC table'] })).toBe(
      'Read in part: the run was stopped. Not read: ports, VLANs, MAC table.',
    );
  });

  it('says the time allowed for one device ran out', () => {
    expect(incompleteNote({ reason: 'time-limit', notRead: ['routes'] })).toBe('Read in part: the time allowed for one device ran out. Not read: routes.');
  });

  it('says its session failed part-way', () => {
    expect(incompleteNote({ reason: 'enable-refused', notRead: [] })).toMatch(/^Read in part: it took the login and refused the enable password/);
    expect(incompleteNote({ reason: 'failed', notRead: ['routes'] })).toBe('Read in part: its session failed before it was finished. Not read: routes.');
  });

  it('names nothing as not read where the run named nothing', () => {
    expect(incompleteNote({ reason: 'stopped', notRead: [] })).toBe('Read in part: the run was stopped.');
    expect(incompleteNote({ reason: 'time-limit' })).toBe('Read in part: the time allowed for one device ran out.');
  });

  it('says no more than that it was read in part for a reason it does not know', () => {
    expect(incompleteNote({ reason: 'something-new', notRead: ['neighbours'] })).toBe('Read in part. Not read: neighbours.');
  });

  it('says where the tables shown come from when an earlier reading was kept', () => {
    expect(incompleteNote({ reason: 'stopped', notRead: ['ports'], keptEarlier: true })).toBe(
      'Read in part: the run was stopped. Not read: ports. What an earlier run read from it is kept and shown.',
    );
  });

  it('is absent for a device read in full, however that is written', () => {
    expect(readInPart({})).toBeNull();
    expect(readInPart({ incomplete: null })).toBeNull();
    expect(readInPart({ incomplete: { reason: 'stopped', notRead: ['ports'] } })).toEqual({ reason: 'stopped', notRead: ['ports'] });
  });
});

describe('whether a result with nothing flagged is a clean one', () => {
  const whole: Pick<CrawledDevice, 'incomplete'> = {};
  const part: Pick<CrawledDevice, 'incomplete'> = { incomplete: { reason: 'stopped', notRead: ['routes'] } };

  it('is, where every device was read in full and the run ended by itself', () => {
    expect(howJudged({ devices: [whole, whole] })).toEqual({ kind: 'whole' });
  });

  it('is not where the run was stopped, whatever was read', () => {
    expect(howJudged({ devices: [whole], cancelled: true })).toEqual({ kind: 'stopped' });
    expect(howJudged({ devices: [whole, part], cancelled: true })).toEqual({ kind: 'stopped' });
  });

  it('is not where a device was read in part, and says how many were', () => {
    expect(howJudged({ devices: [whole, part, { incomplete: { reason: 'time-limit', notRead: [] } }] })).toEqual({ kind: 'part', devices: 2 });
  });

  it('has nothing to judge where every device refused the login', () => {
    expect(howJudged({ devices: [{ refused: 'enable' }] })).toEqual({ kind: 'none' });
    expect(howJudged({ devices: [{ refused: 'login' }, {}] })).toEqual({ kind: 'part', devices: 1 });
  });

  it('has nothing to judge where no device was read: a preview of a plan, a run nothing answered, one stopped at once', () => {
    expect(howJudged({ devices: [] })).toEqual({ kind: 'none' });
    expect(howJudged({ devices: [], cancelled: true })).toEqual({ kind: 'none' });
  });
});

describe('several devices a run read in part', () => {
  const cut = (notRead: string[], over = {}) => ({ reason: 'stopped', notRead, ...over });

  it('say once what none of them was read for, and on each only what is its own', () => {
    const list = [cut(['routes', 'VRFs', 'MAC table']), cut(['routes', 'MAC table']), cut(['MAC table', 'routes', 'trunks'])];
    const notes = partNotes(list);
    expect(notes.common).toBe('Not read on any of the 3 devices read in part: routes, MAC table.');
    expect(list.map(notes.of)).toEqual([
      'Read in part: the run was stopped. Also not read: VRFs.',
      'Read in part: the run was stopped.',
      'Read in part: the run was stopped. Also not read: trunks.',
    ]);
  });

  it('say once that what an earlier run read is kept, where it is of all of them', () => {
    const all = [cut(['routes'], { keptEarlier: true }), cut(['routes'], { keptEarlier: true })];
    expect(partNotes(all).common).toBe('Not read on any of the 2 devices read in part: routes. What an earlier run read from them is kept and shown.');
    expect(partNotes(all).of(all[0]!)).toBe('Read in part: the run was stopped.');
    const some = [cut(['routes'], { keptEarlier: true }), cut(['routes'])];
    expect(partNotes(some).common).toBe('Not read on any of the 2 devices read in part: routes.');
    expect(partNotes(some).of(some[0]!)).toBe('Read in part: the run was stopped. What an earlier run read from it is kept and shown.');
  });

  it('are told one by one where there is one of them, or they have nothing in common', () => {
    for (const list of [[cut(['routes', 'VRFs'])], [cut(['routes']), cut(['VRFs'])]]) {
      const notes = partNotes(list);
      expect(notes.common).toBeNull();
      expect(list.map(notes.of)).toEqual(list.map((x) => incompleteNote(x)));
    }
  });
});
