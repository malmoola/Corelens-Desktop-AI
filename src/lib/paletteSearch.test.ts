import { describe, expect, it } from 'vitest';

import { en } from '../i18n/en';
import { matchesSearch, PALETTE_NOTES, searchOf } from './paletteSearch';

describe('the palette\'s search', () => {
  it('compares what was typed without its spaces and whatever its case', () => {
    expect(searchOf('  Fire ')).toBe('fire');
    expect(matchesSearch(searchOf(' FIRE'), 'Firewall', 'firewall')).toBe(true);
    expect(matchesSearch(searchOf('wall'), 'Firewall')).toBe(true);
    expect(matchesSearch(searchOf('zzzz'), 'Firewall', 'firewall')).toBe(false);
  });

  it('lists everything while nothing is typed', () => {
    expect(matchesSearch(searchOf('   '), 'Firewall')).toBe(true);
    expect(matchesSearch('', undefined)).toBe(true);
  });

  it('looks in every name a thing has, and passes over one it has not', () => {
    expect(matchesSearch('data', 'Leaf Switch', 'leaf-switch', 'Data Center')).toBe(true);
    expect(matchesSearch('leaf', undefined, 'Leaf Switch')).toBe(true);
    expect(matchesSearch('leaf', undefined)).toBe(false);
  });

  it('reaches the notes like every other group', () => {
    const listed = (typed: string) =>
      PALETTE_NOTES.filter((n) => matchesSearch(searchOf(typed), en[n.label] as string, n.payload)).map((n) => en[n.label]);
    expect(listed('')).toEqual(['Note', 'Change note', 'Sticky note']);
    expect(listed('zzzz')).toEqual([]);
    expect(listed('sticky')).toEqual(['Sticky note']);
    expect(listed('NOTE')).toEqual(['Note', 'Change note', 'Sticky note']);
  });
});
