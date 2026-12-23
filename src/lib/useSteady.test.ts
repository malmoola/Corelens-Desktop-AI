import { describe, expect, it } from 'vitest';

import { sameItems, sameMap, sameSet } from './useSteady';

describe('sameItems', () => {
  it('holds for the same items in the same order, and for nothing else', () => {
    const a = { id: 'a' };
    const b = { id: 'b' };
    expect(sameItems([a, b], [a, b])).toBe(true);
    expect(sameItems([a, b], [b, a])).toBe(false);
    expect(sameItems([a], [a, b])).toBe(false);
    // The same to read is not the same thing.
    expect(sameItems([a], [{ id: 'a' }])).toBe(false);
    expect(sameItems([], [])).toBe(true);
  });
});

describe('sameMap', () => {
  it('holds for the same values under the same keys', () => {
    expect(sameMap(new Map([['a', 'A'], ['b', 'B']]), new Map([['a', 'A'], ['b', 'B']]))).toBe(true);
    expect(sameMap(new Map([['a', 'A']]), new Map([['a', 'A2']]))).toBe(false);
    expect(sameMap(new Map([['a', 'A']]), new Map([['b', 'A']]))).toBe(false);
    expect(sameMap(new Map([['a', 'A']]), new Map([['a', 'A'], ['b', 'B']]))).toBe(false);
    expect(sameMap(new Map(), new Map())).toBe(true);
  });

  it('tells a different order apart: what is drawn in order is drawn differently', () => {
    expect(sameMap(new Map([['a', 1], ['b', 2]]), new Map([['b', 2], ['a', 1]]))).toBe(false);
  });
});

describe('sameSet', () => {
  it('holds for the same members', () => {
    expect(sameSet(new Set(['a', 'b']), new Set(['a', 'b']))).toBe(true);
    expect(sameSet(new Set(['a', 'b']), new Set(['a', 'c']))).toBe(false);
    expect(sameSet(new Set(['a']), new Set(['a', 'b']))).toBe(false);
    expect(sameSet(new Set(), new Set())).toBe(true);
  });
});
