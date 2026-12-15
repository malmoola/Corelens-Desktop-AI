import { describe, expect, it } from 'vitest';

import { incompleteNote, readInPart } from './incomplete';

describe('a device a run read in part', () => {
  it('says the run was stopped, and what was not read, in the words the run gave', () => {
    expect(incompleteNote({ reason: 'stopped', notRead: ['ports', 'VLANs', 'MAC table'] })).toBe(
      'Read in part: the run was stopped. Not read: ports, VLANs, MAC table.',
    );
  });

  it('says the time allowed for one device ran out', () => {
    expect(incompleteNote({ reason: 'time-limit', notRead: ['routes'] })).toBe('Read in part: the time allowed for one device ran out. Not read: routes.');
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
