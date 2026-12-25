import { describe, expect, it } from 'vitest';

import { builtRacksSaid, type BuiltRacks } from './rackBuild';

const built = (over: Partial<BuiltRacks>): BuiltRacks => ({ racks: 0, placed: 0, full: [], assumed: [], stacked: [], unsaid: [], blocked: [], named: 1, ...over });

describe('what building racks from the devices says', () => {
  it('names the devices taken as 1U, and where to say otherwise', () => {
    expect(builtRacksSaid(built({ racks: 1, placed: 3, assumed: ['ACC-1', 'ACC-2', 'ACC-3'], named: 3 }))).toBe(
      'Added 1 rack and placed 3 devices. No height in U was set for ACC-1, ACC-2, ACC-3, so they are taken as 1U: Rack units in the inspector changes it.',
    );
    expect(builtRacksSaid(built({ racks: 1, placed: 1, stacked: [{ label: 'STACK', units: 3 }] }))).toMatch(/STACK \(3U\)/);
  });

  it('says what is missing where nothing could be placed, and never that all is in', () => {
    const said = builtRacksSaid(built({ unsaid: ['AP-1'], named: 1 }));
    expect(said).toBe('AP-1 names a rack and no height in U, so it is not placed: set Rack units in the inspector.');
    expect(builtRacksSaid(built({ named: 0 }))).toMatch(/No device names a rack/);
    expect(builtRacksSaid(built({ blocked: [{ label: 'X', problem: 'U10 is taken by NEIGH (U10).' }] }))).toMatch(/X \(U10 is taken by NEIGH/);
    expect(builtRacksSaid(built({ full: ['X'] }))).toBe('No room for X.');
    expect(builtRacksSaid(built({ named: 3 }))).toBe('Nothing to add: every device that names a rack is already in it.');
  });

  it('counts the names it does not list', () => {
    expect(builtRacksSaid(built({ racks: 1, placed: 9, assumed: Array.from({ length: 9 }, (_, i) => `SW-${i}`) }))).toMatch(/SW-5 and 3 more/);
  });
});
