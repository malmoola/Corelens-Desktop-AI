import { afterEach, describe, expect, it, vi } from 'vitest';

import { MAX_HOPS_PER_LINK, MAX_HOPS_PER_PAGE, jumpsFor, runComparisons } from '../../lib/lineJumps';
import {
  MAX_EDGES_FOR_JUMPS, allPaths, forgetPath, hopsLimited, jumpPointsOf, jumpsPending, pathStart, pathVersion, rankAtStart, registerPath, resetPaths, subscribeHopLimit, subscribeJumps, subscribeTooManyForHops, tooManyForHops,
} from './pathRegistry';

afterEach(() => {
  resetPaths();
  vi.useRealTimers();
});

/** The old way: walk every registered path. */
const slowRank = (id: string, d: string) => {
  let rank = 0;
  for (const [otherId, otherPath] of allPaths()) {
    if (otherId !== id && pathStart(otherPath) === pathStart(d) && otherId < id) rank += 1;
  }
  return rank;
};

describe('ranking links that leave from one point', () => {
  it('agrees with walking every path, for every link', () => {
    vi.useFakeTimers();
    const paths: [string, string][] = [
      ['e3', 'M0,0L10,0L10,10'], ['e1', 'M0,0L20,0'], ['e2', 'M0,0L30,5'], ['x', 'M5,5L9,9'], ['e0', 'M0,0 C1,1 2,2 3,3'],
    ];
    for (const [id, d] of paths) registerPath(id, d);
    vi.runAllTimers();
    expect(pathVersion()).toBeGreaterThan(0);
    for (const [id, d] of paths) expect(rankAtStart(id, d), id).toBe(slowRank(id, d));
    expect(rankAtStart('e3', 'M0,0L10,0L10,10')).toBe(2);
    expect(rankAtStart('x', 'M5,5L9,9')).toBe(0);
  });

  it('re-ranks once the registry settles after a link is added', () => {
    vi.useFakeTimers();
    registerPath('b', 'M0,0L5,0');
    vi.runAllTimers();
    expect(rankAtStart('b', 'M0,0L5,0')).toBe(0);
    registerPath('a', 'M0,0L9,9');
    vi.runAllTimers();
    expect(rankAtStart('b', 'M0,0L5,0')).toBe(1);
  });
});

describe('hops on a large diagram', () => {
  /** One device with a link curving down to each of `count` devices in rows
   *  under it, as a discovered switch and what is plugged into it are drawn. */
  const fan = (name: string, hubX: number, hubY: number, count: number): [string, string][] =>
    Array.from({ length: count }, (_, i) => {
      const x = hubX + ((i % 30) - 15) * 200;
      const y = hubY + 400 + Math.floor(i / 30) * 170;
      return [`${name}-${String(i).padStart(3, '0')}`, `M${hubX},${hubY} C${hubX},${hubY + 120} ${x},${y - 120} ${x},${y}`];
    });

  it('finds the hops of a thousand links without comparing every link with every other', () => {
    vi.useFakeTimers();
    const fans = [...fan('north', 0, 0, 300), ...fan('east', 9000, 0, 300), ...fan('south', 18000, 0, 300)];
    // A hundred links that do cross the fans: half straight across all three,
    // half curving through them.
    const through: [string, string][] = Array.from({ length: 100 }, (_, i) =>
      i % 2 === 0
        ? [`across-${i}`, `M-4000,${300 + i * 17} L22000,${300 + i * 17}`]
        : [`curve-${i}`, `M${-3500 + i * 240},150 C${-3500 + i * 240},900 ${i * 240},1300 ${i * 240},2100`]);
    const before = runComparisons();
    for (const [id, d] of [...fans, ...through]) registerPath(id, d);
    vi.runAllTimers();
    // Every link asks, as each does when it is drawn; the answer may come in
    // a later turn.
    for (const [id] of [...fans, ...through]) jumpPointsOf(id, 10);
    vi.runAllTimers();
    const found = new Map(through.map(([id]) => [id, jumpPointsOf(id, 10)]));
    // Each fan alone was 300 links against 300, every piece of one curve
    // against every piece of the other: some ninety million comparisons.
    expect(runComparisons() - before).toBeLessThan(5_000_000);
    // And the hops are the ones a link finds by looking at every other link,
    // as many of them as one link is drawn with.
    let hops = 0;
    let most = 0;
    for (const [id, d] of through) {
      const want = jumpsFor(id, d, allPaths(), 10);
      most = Math.max(most, want.length);
      hops += Math.min(want.length, MAX_HOPS_PER_LINK);
      expect(found.get(id), id).toEqual(want.slice(0, MAX_HOPS_PER_LINK));
    }
    expect(most).toBeGreaterThan(MAX_HOPS_PER_LINK);
    expect(hops).toBeGreaterThan(1000);
    expect(hops).toBeLessThanOrEqual(MAX_HOPS_PER_PAGE);
  });
});

describe('when a link learns of its hops', () => {
  const across = 'M0,50L200,50';
  const down = 'M100,0L100,100';

  it('has them in the turn the paths settle, on a diagram of ordinary size', () => {
    vi.useFakeTimers();
    const told = vi.fn();
    subscribeJumps('a', told);
    expect(jumpPointsOf('a', 10)).toEqual([]);
    registerPath('a', across);
    registerPath('b', down);
    vi.advanceTimersByTime(90);
    expect(told).toHaveBeenCalledTimes(1);
    expect(jumpPointsOf('a', 10)).toEqual([{ x: 100, y: 50 }]);
    expect(jumpsPending()).toBe(false);
  });

  it('is told only when its own hops change, and keeps the same array until then', () => {
    vi.useFakeTimers();
    const toldA = vi.fn();
    const toldC = vi.fn();
    subscribeJumps('a', toldA);
    subscribeJumps('c', toldC);
    jumpPointsOf('a', 10);
    jumpPointsOf('c', 10);
    registerPath('a', across);
    registerPath('b', down);
    registerPath('c', 'M0,500L200,500');
    registerPath('d', 'M100,450L100,550');
    vi.runAllTimers();
    const first = jumpPointsOf('a', 10);
    expect(first).toEqual([{ x: 100, y: 50 }]);
    expect(toldA).toHaveBeenCalledTimes(1);
    expect(toldC).toHaveBeenCalledTimes(1);
    // The link that crosses `c` moves along it; nothing near `a` does.
    registerPath('d', 'M150,450L150,550');
    vi.runAllTimers();
    expect(jumpPointsOf('c', 10)).toEqual([{ x: 150, y: 500 }]);
    expect(toldC).toHaveBeenCalledTimes(2);
    expect(toldA).toHaveBeenCalledTimes(1);
    expect(jumpPointsOf('a', 10)).toBe(first);
    // And a link that no longer crosses anything is told that too.
    forgetPath('d');
    vi.runAllTimers();
    expect(toldC).toHaveBeenCalledTimes(3);
    expect(jumpPointsOf('c', 10)).toEqual([]);
  });

  it('searches for nothing while no link draws hops, and catches up when one asks', () => {
    vi.useFakeTimers();
    const before = runComparisons();
    registerPath('a', across);
    registerPath('b', down);
    vi.runAllTimers();
    expect(runComparisons()).toBe(before);
    expect(jumpPointsOf('a', 10)).toEqual([]);
    vi.runAllTimers();
    expect(jumpPointsOf('a', 10)).toEqual([{ x: 100, y: 50 }]);
    // The last link to stop drawing hops ends the searching again.
    subscribeJumps('a', () => {})();
    registerPath('b', 'M120,0L120,100');
    vi.runAllTimers();
    expect(runComparisons()).toBe(before + 1);
  });

  it('goes on finding hops for a link that stops listening and starts again', () => {
    vi.useFakeTimers();
    registerPath('a', across);
    registerPath('b', down);
    const stop = subscribeJumps('a', () => {});
    jumpPointsOf('a', 10);
    // As when the link is given a new way of listening: the new one begins
    // after the old one has ended, and the link is not drawn in between.
    stop();
    const told = vi.fn();
    subscribeJumps('a', told);
    vi.runAllTimers();
    expect(told).toHaveBeenCalledTimes(1);
    expect(jumpPointsOf('a', 10)).toEqual([{ x: 100, y: 50 }]);
  });

  it('answers at once for hops kept a different distance apart, with nothing moved', () => {
    vi.useFakeTimers();
    jumpPointsOf('a', 10);
    registerPath('a', 'M0,50L300,50');
    registerPath('b', 'M100,0L100,100');
    registerPath('c', 'M118,0L118,100');
    vi.runAllTimers();
    expect(jumpPointsOf('a', 10)).toHaveLength(2);
    // A wider line keeps its hops further apart: the second is too close.
    const wide = jumpPointsOf('a', 26);
    expect(wide).toEqual([{ x: 100, y: 50 }]);
    expect(jumpPointsOf('a', 26)).toBe(wide);
    expect(jumpsPending()).toBe(false);
  });

  it('does a large diagram a turn at a time, telling a few links in each, and keeps the old hops meanwhile', () => {
    vi.useFakeTimers();
    // Four hundred links across sixty: every one of the first crosses every
    // one of the second, well clear of both links' ends. As many hops as a
    // page is drawn with.
    const rows: [string, string][] = Array.from({ length: 400 }, (_, i) => [`row-${i}`, `M-2000,${40 + i * 40}L18040,${40 + i * 40}`]);
    const columns: [string, string][] = Array.from({ length: 60 }, (_, i) => [`column-${i}`, `M${40 + i * 40},-2000L${40 + i * 40},18040`]);
    expect(rows.length * columns.length).toBe(MAX_HOPS_PER_PAGE);
    let calls = 0;
    for (const [id] of rows) {
      subscribeJumps(id, () => { calls += 1; });
      jumpPointsOf(id, 10);
    }
    for (const [id, d] of [...rows, ...columns]) registerPath(id, d);
    vi.advanceTimersByTime(90);
    // The paths have settled and the search has begun, but is not over.
    expect(jumpsPending()).toBe(true);
    expect(jumpPointsOf('row-0', 10)).toEqual([]);
    let turns = 0;
    let most = 0;
    while (jumpsPending()) {
      const before = calls;
      vi.advanceTimersToNextTimer();
      most = Math.max(most, calls - before);
      turns += 1;
    }
    expect(turns).toBeGreaterThan(10);
    expect(calls).toBe(400);
    expect(most).toBeLessThanOrEqual(100);
    expect(jumpPointsOf('row-399', 10)).toHaveLength(60);

    // One column moves a little: while that is searched for, every row keeps
    // the hops it has.
    const had = jumpPointsOf('row-7', 10);
    registerPath('column-0', 'M60,-2000L60,18040');
    vi.advanceTimersByTime(90);
    expect(jumpsPending()).toBe(true);
    expect(jumpPointsOf('row-7', 10)).toBe(had);
    vi.runAllTimers();
    expect(jumpPointsOf('row-7', 10)[0]).toEqual({ x: 60, y: 320 });
  });

  it('draws no hops at all past the size where they stop helping', () => {
    vi.useFakeTimers();
    const told = vi.fn();
    subscribeJumps('a', told);
    jumpPointsOf('a', 10);
    registerPath('a', across);
    registerPath('b', down);
    vi.runAllTimers();
    expect(jumpPointsOf('a', 10)).toHaveLength(1);
    for (let i = 0; i < MAX_EDGES_FOR_JUMPS; i++) registerPath(`far-${i}`, `M${i * 10},900L${i * 10},950`);
    vi.runAllTimers();
    expect(jumpPointsOf('a', 10)).toEqual([]);
    expect(told).toHaveBeenCalledTimes(2);
  });
});

describe('a page with more crossings than are drawn with hops', () => {
  /** `across` links over `down` links, every one of the first crossing every
   *  one of the second. */
  const grid = (across: number, down: number) => {
    const ids: string[] = [];
    for (let i = 0; i < across; i++) {
      ids.push(`row-${i}`);
      registerPath(`row-${i}`, `M0,${100 + i * 20}L${down * 20 + 200},${100 + i * 20}`);
    }
    for (let i = 0; i < down; i++) {
      ids.push(`col-${i}`);
      registerPath(`col-${i}`, `M${100 + i * 20},0L${100 + i * 20},${across * 20 + 200}`);
    }
    return ids;
  };
  const drawn = (ids: string[]) => ids.reduce((sum, id) => sum + jumpPointsOf(id, 10).length, 0);

  it('draws every hop of a page within the limit and says nothing', () => {
    vi.useFakeTimers();
    const said = vi.fn();
    const stop = subscribeHopLimit(said);
    const ids = grid(150, 150);
    for (const id of ids) jumpPointsOf(id, 10);
    vi.runAllTimers();
    expect(drawn(ids)).toBe(150 * 150);
    expect(hopsLimited()).toBe(false);
    expect(said).not.toHaveBeenCalled();
    stop();
  });

  it('draws no more than the page limit, leaves the busiest links plain, and says so once', () => {
    vi.useFakeTimers();
    const said = vi.fn();
    const stop = subscribeHopLimit(said);
    // 130 links across 190: 24,700 crossings, 190 on each link across.
    const ids = grid(130, 190);
    for (const id of ids) jumpPointsOf(id, 10);
    vi.runAllTimers();
    expect(130 * 190).toBeGreaterThan(MAX_HOPS_PER_PAGE);
    const total = drawn(ids);
    expect(total).toBeLessThanOrEqual(MAX_HOPS_PER_PAGE);
    expect(total).toBeGreaterThan(MAX_HOPS_PER_PAGE - 190);
    // A link is drawn with all its hops or with none.
    for (let i = 0; i < 130; i++) expect([0, 190]).toContain(jumpPointsOf(`row-${i}`, 10).length);
    expect(hopsLimited()).toBe(true);
    expect(said).toHaveBeenCalledTimes(1);
    // Searched again with the page still over: not said again.
    registerPath('col-0', 'M101,0L101,2800');
    vi.runAllTimers();
    expect(hopsLimited()).toBe(true);
    expect(said).toHaveBeenCalledTimes(1);
    // Back within the limit, and over it once more: said again.
    for (let i = 0; i < 10; i++) forgetPath(`row-${i}`);
    vi.runAllTimers();
    expect(hopsLimited()).toBe(false);
    expect(drawn(ids.filter((id) => !/^row-\d$/.test(id)))).toBe(120 * 190);
    for (let i = 0; i < 10; i++) {
      registerPath(`row-${i}`, `M0,${100 + i * 20}L4000,${100 + i * 20}`);
      jumpPointsOf(`row-${i}`, 10);
    }
    vi.runAllTimers();
    expect(said).toHaveBeenCalledTimes(2);
    stop();
  });

  it('says so too when one link has more crossings than a link is drawn with', () => {
    vi.useFakeTimers();
    const said = vi.fn();
    const stop = subscribeHopLimit(said);
    const ids = grid(1, MAX_HOPS_PER_LINK + 40);
    for (const id of ids) jumpPointsOf(id, 10);
    vi.runAllTimers();
    expect(jumpPointsOf('row-0', 10)).toHaveLength(MAX_HOPS_PER_LINK);
    expect(hopsLimited()).toBe(true);
    expect(said).toHaveBeenCalledTimes(1);
    stop();
  });
});

describe('a page with more links than hops are found for', () => {
  /** A page of `count` links: all but one side by side, and one across the
   *  first hundred of them. */
  const page = (count: number) => {
    registerPath('across', 'M-10,925L995,925');
    for (let i = 0; i < count - 1; i++) registerPath(`far-${i}`, `M${i * 10},900L${i * 10},950`);
  };

  it('says so once, and not again while the page stays that size', () => {
    vi.useFakeTimers();
    const said = vi.fn();
    const stop = subscribeTooManyForHops(said);
    const told = vi.fn();
    subscribeJumps('across', told);
    jumpPointsOf('across', 10);
    page(MAX_EDGES_FOR_JUMPS);
    vi.runAllTimers();
    expect(jumpPointsOf('across', 10).length).toBeGreaterThan(90);
    expect(tooManyForHops()).toBe(false);
    expect(said).not.toHaveBeenCalled();
    registerPath('one-more', 'M-5,900L-5,950');
    vi.runAllTimers();
    expect(jumpPointsOf('across', 10)).toEqual([]);
    expect(tooManyForHops()).toBe(true);
    expect(said).toHaveBeenCalledTimes(1);
    // A link moved, the page as large as it was: not said again.
    registerPath('one-more', 'M-6,900L-6,950');
    vi.runAllTimers();
    expect(said).toHaveBeenCalledTimes(1);
    // Fewer links drawn and the hops are back; more again and it is said again.
    forgetPath('one-more');
    vi.runAllTimers();
    expect(tooManyForHops()).toBe(false);
    expect(jumpPointsOf('across', 10).length).toBeGreaterThan(90);
    registerPath('one-more', 'M-5,900L-5,950');
    vi.runAllTimers();
    expect(said).toHaveBeenCalledTimes(2);
    stop();
  });

  it('says nothing while no link draws hops, and says so when hops are switched on', () => {
    vi.useFakeTimers();
    const said = vi.fn();
    const stop = subscribeTooManyForHops(said);
    page(MAX_EDGES_FOR_JUMPS + 1);
    vi.runAllTimers();
    expect(tooManyForHops()).toBe(false);
    expect(said).not.toHaveBeenCalled();
    // Hops switched on: every link asks, and nothing has moved.
    const off = subscribeJumps('across', () => undefined);
    jumpPointsOf('across', 10);
    expect(said).not.toHaveBeenCalled();
    vi.runAllTimers();
    expect(tooManyForHops()).toBe(true);
    expect(said).toHaveBeenCalledTimes(1);
    // Switched off, and on again: said again, as the answer to the press.
    off();
    expect(tooManyForHops()).toBe(false);
    subscribeJumps('across', () => undefined);
    jumpPointsOf('across', 10);
    vi.runAllTimers();
    expect(said).toHaveBeenCalledTimes(2);
    stop();
  });

  it('says so for the next page as well', () => {
    vi.useFakeTimers();
    const said = vi.fn();
    const stop = subscribeTooManyForHops(said);
    page(MAX_EDGES_FOR_JUMPS + 1);
    subscribeJumps('across', () => undefined);
    jumpPointsOf('across', 10);
    vi.runAllTimers();
    expect(said).toHaveBeenCalledTimes(1);
    for (const id of [...allPaths().keys()]) forgetPath(id);
    vi.runAllTimers();
    expect(tooManyForHops()).toBe(false);
    page(MAX_EDGES_FOR_JUMPS + 1);
    subscribeJumps('across', () => undefined);
    jumpPointsOf('across', 10);
    vi.runAllTimers();
    expect(said).toHaveBeenCalledTimes(2);
    stop();
  });
});
