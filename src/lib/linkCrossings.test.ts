import { describe, expect, it } from 'vitest';

import { countCrossings } from './linkCrossings';

const box = (id: string, x: number, y: number) => ({ id, x, y, width: 10, height: 10 });

describe('counting link crossings', () => {
  it('counts an X once', () => {
    const nodes = [box('a', 0, 0), box('b', 100, 100), box('c', 100, 0), box('d', 0, 100)];
    expect(countCrossings(nodes, [{ source: 'a', target: 'b' }, { source: 'c', target: 'd' }])).toBe(1);
  });

  it('does not count links that share a device, parallel links, or lines that only touch', () => {
    const nodes = [box('a', 0, 0), box('b', 100, 100), box('c', 100, 0), box('d', 50, 50), box('e', 200, 0)];
    expect(countCrossings(nodes, [
      { source: 'a', target: 'b' },
      { source: 'a', target: 'c' },
      { source: 'b', target: 'a' },
      { source: 'a', target: 'b' },
      // Ends on the line a–b, at d's middle: a touch, not a crossing.
      { source: 'd', target: 'e' },
    ])).toBe(0);
  });

  it('counts each pair that crosses', () => {
    // Two parents, each wired to the other's children: every cross-wire crosses.
    const nodes = [box('p', 0, 0), box('q', 100, 0), box('x', 0, 100), box('y', 100, 100)];
    expect(countCrossings(nodes, [{ source: 'p', target: 'y' }, { source: 'q', target: 'x' }, { source: 'p', target: 'x' }, { source: 'q', target: 'y' }])).toBe(1);
  });
});
