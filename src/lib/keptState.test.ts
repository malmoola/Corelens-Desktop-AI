import { describe, expect, it } from 'vitest';

import { kept } from './keptState';
import { projectLeft } from './projectLeft';

describe('state a panel keeps while it is not on the screen', () => {
  it('holds a value, changed by a new value or from the last', () => {
    const rows = kept<string[]>(() => []);
    expect(rows.get()).toEqual([]);
    rows.set(['a']);
    rows.set((prev) => [...prev, 'b']);
    expect(rows.get()).toEqual(['a', 'b']);
  });

  it('gives the same value until it is changed, so a reader is not told of nothing', () => {
    const table = kept(() => new Map<string, number>());
    expect(table.get()).toBe(table.get());
    const before = table.get();
    table.set((prev) => prev);
    expect(table.get()).toBe(before);
  });

  it('is let go of when the project is closed, and starts again for the next', () => {
    const result = kept<{ devices: string[] } | null>(() => null);
    const count = kept(() => 0);
    result.set({ devices: ['CORE-EXAMPLE'] });
    count.set(3);
    projectLeft();
    expect(result.get(), "one project's result was there for the next").toBeNull();
    expect(count.get()).toBe(0);
  });

  it('starts each project with a value of its own, not the last one emptied', () => {
    const seen = kept(() => new Set<string>());
    const first = seen.get();
    first.add('192.0.2.1');
    projectLeft();
    expect(seen.get()).not.toBe(first);
    expect(seen.get().size).toBe(0);
  });
});
