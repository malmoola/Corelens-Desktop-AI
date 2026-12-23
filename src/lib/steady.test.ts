import { describe, expect, it } from 'vitest';

import { sameValues, steadyFrom, steadyList } from './steady';

interface Item { id: string; name: string; at: number }
const item = (id: string, name: string, at = 0): Item => ({ id, name, at });

describe('steadyList', () => {
  const named = () => steadyList<Item>((a, b) => a.id === b.id && a.name === b.name);

  it('hands back the first list it is given', () => {
    const of = named();
    const list = [item('a', 'A')];
    expect(of(list)).toBe(list);
  });

  it('hands back the list before while the new one matches it', () => {
    const of = named();
    const first = [item('a', 'A'), item('b', 'B')];
    of(first);
    // Moved: a new list of new items, the same as far as the names go.
    expect(of([item('a', 'A', 5), item('b', 'B', 9)])).toBe(first);
  });

  it('takes the new list when an item differs, one is added, or the order changes', () => {
    const of = named();
    const first = [item('a', 'A'), item('b', 'B')];
    of(first);
    const renamed = [item('a', 'A'), item('b', 'B2')];
    expect(of(renamed)).toBe(renamed);
    const longer = [...renamed, item('c', 'C')];
    expect(of(longer)).toBe(longer);
    const turned = [longer[1]!, longer[0]!, longer[2]!];
    expect(of(turned)).toBe(turned);
  });

  it('compares a list once however often it is asked about', () => {
    let compared = 0;
    const of = steadyList<Item>((a, b) => {
      compared += 1;
      return a.id === b.id;
    });
    of([item('a', 'A'), item('b', 'B')]);
    const next = [item('a', 'A'), item('b', 'B')];
    of(next);
    const after = compared;
    for (let i = 0; i < 50; i++) of(next);
    expect(compared).toBe(after);
    expect(after).toBe(2);
  });

  it('keeps the answer it gave for a list that comes back', () => {
    const of = named();
    const first = [item('a', 'A')];
    const other = [item('z', 'Z')];
    of(first);
    of(other);
    expect(of(first)).toBe(first);
    expect(of(other)).toBe(other);
  });
});

describe('steadyFrom', () => {
  it('works the answer out once per list and keeps the last while it is no different', () => {
    let worked = 0;
    const chosen = steadyFrom<Item, string[]>((items) => {
      worked += 1;
      return items.filter((i) => i.at > 0).map((i) => i.id);
    }, sameValues);
    const first = [item('a', 'A', 1), item('b', 'B')];
    const ids = chosen(first);
    expect(ids).toEqual(['a']);
    expect(chosen(first)).toBe(ids);
    expect(worked).toBe(1);
    // Another list that chooses the same ones: the same array.
    expect(chosen([item('a', 'A2', 3), item('b', 'B')])).toBe(ids);
    expect(worked).toBe(2);
    const both = chosen([item('a', 'A', 1), item('b', 'B', 1)]);
    expect(both).toEqual(['a', 'b']);
    expect(both).not.toBe(ids);
  });
});

describe('sameValues', () => {
  it('compares in order', () => {
    expect(sameValues(['a', 'b'], ['a', 'b'])).toBe(true);
    expect(sameValues(['a', 'b'], ['b', 'a'])).toBe(false);
    expect(sameValues(['a'], ['a', 'b'])).toBe(false);
    expect(sameValues([], [])).toBe(true);
  });
});
