import { describe, expect, it } from 'vitest';

import type { Change } from './reconcile';
import { REVIEW_FILTER_FROM, changeMatches, reviewGroups, withTicks } from './reviewGroups';

const change = (id: string, kind: Change['kind'], title: string, details: string[] = []): Change =>
  ({ id, kind, subject: 'device', title, details, accept: kind === 'added' || kind === 'changed' });

// A second crawl of a page: two new, one changed, three moved, one not found.
const changes = [
  change('m1', 'moved', 'access-example-1', ['Gi1/0/1 to Gi1/0/9']),
  change('a1', 'added', 'core-example-1', ['192.0.2.1']),
  change('r1', 'removed', 'old-example-1'),
  change('m2', 'moved', 'access-example-2', ['Gi1/0/2 to Gi1/0/8']),
  change('c1', 'changed', 'edge-example-1', ['Version 1 to version 2']),
  change('a2', 'added', 'core-example-2', ['192.0.2.2']),
  change('m3', 'moved', 'floor-example-3', ['Gi1/0/3 to Gi1/0/7']),
];

describe('the review\'s groups', () => {
  it('are the kinds in the review\'s order, each counted with how many are ticked', () => {
    const groups = reviewGroups(changes, new Set(['a1', 'a2', 'c1', 'm2']));
    expect(groups.map((g) => [g.kind, g.total, g.ticked])).toEqual([
      ['added', 2, 2],
      ['changed', 1, 1],
      ['moved', 3, 1],
      ['removed', 1, 0],
    ]);
    expect(groups[2]!.shown.map((c) => c.id)).toEqual(['m1', 'm2', 'm3']);
  });

  it('leave out a kind nothing changed in', () => {
    expect(reviewGroups(changes.filter((c) => c.kind !== 'changed'), new Set()).map((g) => g.kind)).toEqual(['added', 'moved', 'removed']);
    expect(reviewGroups([], new Set())).toEqual([]);
  });

  it('show, under a filter, the changes it leaves, and still count every change of the kind', () => {
    const groups = reviewGroups(changes, new Set(['a1', 'a2', 'm1']), 'access');
    expect(groups).toHaveLength(1);
    expect(groups[0]).toMatchObject({ kind: 'moved', total: 3, ticked: 1 });
    expect(groups[0]!.shown.map((c) => c.id)).toEqual(['m1', 'm2']);
  });

  it('treat a filter of spaces as none', () => {
    expect(reviewGroups(changes, new Set(), '   ').map((g) => g.shown.length)).toEqual([2, 1, 3, 1]);
  });
});

describe('what the filter finds', () => {
  const moved = change('m', 'moved', 'Access-Example-1', ['Gi1/0/1 to Gi1/0/9', 'Floor 2']);

  it('is in the title or the details, without regard to case', () => {
    expect(changeMatches(moved, 'access-example')).toBe(true);
    expect(changeMatches(moved, 'gi1/0/9')).toBe(true);
    expect(changeMatches(moved, 'FLOOR')).toBe(true);
    expect(changeMatches(moved, 'core')).toBe(false);
  });

  it('is every word typed, in any order', () => {
    expect(changeMatches(moved, 'floor access')).toBe(true);
    expect(changeMatches(moved, 'floor core')).toBe(false);
  });

  it('is everything while nothing is typed', () => {
    expect(changeMatches(moved, '')).toBe(true);
  });
});

describe('ticking a group at once', () => {
  it('ticks or unticks those changes and leaves every other as it was', () => {
    const before = new Set(['a1', 'm2']);
    expect([...withTicks(before, ['m1', 'm2', 'm3'], true)].sort()).toEqual(['a1', 'm1', 'm2', 'm3']);
    expect([...withTicks(before, ['m1', 'm2', 'm3'], false)]).toEqual(['a1']);
    // A new set: the one it was given is the review's state, and is not changed under it.
    expect([...before].sort()).toEqual(['a1', 'm2']);
  });
});

describe('the filter box', () => {
  it('is for a review longer than can be read at a glance', () => {
    expect(REVIEW_FILTER_FROM).toBe(30);
  });
});
