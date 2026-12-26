import { describe, expect, it } from 'vitest';

import { MAX_HOPS_PER_LINK, MAX_HOPS_PER_PAGE, crossing, jumpPass, jumpsFor, overPageLimit, runComparisons, shouldHop, straightRuns, withJumps } from './lineJumps';

describe('straightRuns', () => {
  it('reads the straight parts of a path', () => {
    const runs = straightRuns('M0,0L100,0L100,80');
    expect(runs).toEqual([
      { x: 0, y: 0, x2: 100, y2: 0 },
      { x: 100, y: 0, x2: 100, y2: 80 },
    ]);
  });

  it('steps over a rounded corner without treating it as a run', () => {
    // A step path is L, then a 12px arc, then L. A hop sitting on that arc
    // would look like a mistake.
    const runs = straightRuns('M0,0L88,0Q100,0 100,12L100,80');
    expect(runs).toHaveLength(2);
    expect(runs[1]).toEqual({ x: 100, y: 12, x2: 100, y2: 80 });
  });

  it('cuts a curve into pieces so it can hop too', () => {
    // Once, a curve had no runs at all, so bezier links never hopped.
    const runs = straightRuns('M0,0C20,0 80,60 100,60');
    expect(runs.length).toBeGreaterThan(10);
    expect(runs[0]).toMatchObject({ x: 0, y: 0, curved: true });
    expect(runs[runs.length - 1]).toMatchObject({ x2: 100, y2: 60 });
  });

  it('handles a path with nothing in it', () => {
    expect(straightRuns('')).toEqual([]);
  });
});

describe('crossing', () => {
  const h = { x: 0, y: 50, x2: 100, y2: 50 };
  const v = { x: 50, y: 0, x2: 50, y2: 100 };

  it('finds where two runs cross', () => {
    expect(crossing(h, v)).toEqual({ x: 50, y: 50 });
  });

  it('says nothing about runs that miss', () => {
    expect(crossing(h, { x: 200, y: 0, x2: 200, y2: 100 })).toBeNull();
  });

  it('says nothing about parallel runs', () => {
    // Two links running along one another need separating, not hopping.
    expect(crossing(h, { x: 0, y: 60, x2: 100, y2: 60 })).toBeNull();
    expect(crossing(h, { x: 0, y: 50, x2: 100, y2: 50 })).toBeNull();
  });

  it('does not treat links meeting at a device as a crossing', () => {
    // Two links arriving at the same handle share an endpoint. A hop there
    // would say they pass, when in fact they both stop.
    expect(crossing(h, { x: 0, y: 50, x2: 0, y2: 200 })).toBeNull();
    expect(crossing(h, { x: 100, y: 50, x2: 100, y2: 200 })).toBeNull();
  });
});

describe('shouldHop', () => {
  const h = { x: 0, y: 50, x2: 100, y2: 50 };
  const v = { x: 50, y: 0, x2: 50, y2: 100 };

  it('lets the horizontal run hop the vertical one', () => {
    expect(shouldHop(h, v, 'a', 'b')).toBe(true);
    expect(shouldHop(v, h, 'b', 'a')).toBe(false);
  });

  it('picks the same one whichever way round it is asked', () => {
    // Both hopping draws two arcs through each other, which is worse than no
    // hop at all — and it must not depend on which edge rendered first.
    const both = shouldHop(h, v, 'a', 'b') && shouldHop(v, h, 'b', 'a');
    expect(both).toBe(false);
    const diagonalA = { x: 0, y: 0, x2: 100, y2: 100 };
    const diagonalB = { x: 0, y: 100, x2: 100, y2: 0 };
    expect(shouldHop(diagonalA, diagonalB, 'a', 'b')).toBe(true);
    expect(shouldHop(diagonalB, diagonalA, 'b', 'a')).toBe(false);
  });
});

describe('jumpsFor', () => {
  const across = 'M0,50L200,50';
  const down = 'M100,0L100,120';

  it('finds a crossing against another link', () => {
    expect(jumpsFor('a', across, [['b', down]])).toEqual([{ x: 100, y: 50 }]);
  });

  it('gives the hop to only one of the pair', () => {
    expect(jumpsFor('b', down, [['a', across]])).toEqual([]);
  });

  it('ignores itself', () => {
    expect(jumpsFor('a', across, [['a', across]])).toEqual([]);
  });

  it('draws one hop where two links cross at almost the same place', () => {
    // A scallop of overlapping arcs reads worse than a single hop.
    const alsoDown = 'M104,0L104,120';
    expect(jumpsFor('a', across, [['b', down], ['c', alsoDown]])).toHaveLength(1);
  });

  it('draws a hop for each crossing that is properly apart', () => {
    const farDown = 'M160,0L160,120';
    expect(jumpsFor('a', across, [['b', down], ['c', farDown]])).toHaveLength(2);
  });

  it('has nothing to do on a diagram with one link', () => {
    expect(jumpsFor('a', across, [])).toEqual([]);
  });
});

describe('withJumps', () => {
  it('leaves a path alone when nothing crosses it', () => {
    expect(withJumps('M0,50L200,50', [])).toBe('M0,50L200,50');
  });

  it('cuts the run and stitches it back with an arc', () => {
    const out = withJumps('M0,50L200,50', [{ x: 100, y: 50 }], 5);
    expect(out).toContain('A5,5');
    // The run still starts and ends where it did.
    expect(out.startsWith('M0,50')).toBe(true);
    expect(out.endsWith('L200,50')).toBe(true);
  });

  it('leaves the rounded corners of a step path untouched', () => {
    const d = 'M0,50L88,50Q100,50 100,62L100,200';
    const out = withJumps(d, [{ x: 50, y: 50 }], 5);
    expect(out).toContain('Q100,50 100,62');
  });

  it("does not hop within a hop width of either end", () => {
    // Half an arc hanging off the end of a line reads as a kink.
    const out = withJumps('M0,50L200,50', [{ x: 3, y: 50 }], 5);
    expect(out).toBe('M0,50L200,50');
  });

  it('ignores a point that is not on the run', () => {
    const out = withJumps('M0,50L200,50', [{ x: 100, y: 90 }], 5);
    expect(out).toBe('M0,50L200,50');
  });

  it('leaves a run too short to carry an arc alone', () => {
    const out = withJumps('M0,50L12,50', [{ x: 6, y: 50 }], 5);
    expect(out).toBe('M0,50L12,50');
  });

  it('puts several hops on one run in order', () => {
    const out = withJumps('M0,50L300,50', [{ x: 200, y: 50 }, { x: 100, y: 50 }], 5);
    const first = out.indexOf('L95');
    const second = out.indexOf('L195');
    expect(first).toBeGreaterThan(-1);
    expect(second).toBeGreaterThan(first);
  });
});

describe('crossings under a smoothstep link still hop', () => {
  // The exact paths React Flow drew for a horizontal link crossed by a
  // vertical one — the horizontal is split at its border offsets into
  // collinear runs, and the crossing at x=338 lands 3.5px from the 341.5
  // joint. It used to be dropped for sitting at a run's end.
  const h = 'M186.5 138L206.5,138L341.5,138L341.5,138L476.5,138';
  const v = 'M338 46.5L338 66.5L338 151.5L338 151.5L338 236.5L338 300';

  it('finds the crossing and renders an arc for it', () => {
    const jumps = jumpsFor('h', h, [['v', v]]);
    expect(jumps).toHaveLength(1);
    const out = withJumps(h, jumps, 5);
    expect(out).toMatch(/A5,5 /);
  });

  it('a straight line with no crossing is returned untouched', () => {
    expect(withJumps(h, [], 5)).toBe(h);
    expect(withJumps(h, jumpsFor('h', h, []), 5)).toBe(h);
  });
});

describe('the hops of every link at once', () => {
  /** A repeatable stream of numbers in [0, 1). */
  const stream = (seed: number) => () => {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    return seed / 2 ** 32;
  };

  /** Links of every shape the canvas draws, over one another: straight,
   *  stepped with rounded corners, curved, and fans out of one point. Whole
   *  numbers on a 96 px lattice among them, where runs cross exactly on the
   *  lines the search divides the page along. */
  const tangle = (seed: number, count: number, span: number): Map<string, string> => {
    const next = stream(seed);
    const at = () => Math.round(next() * span);
    const lattice = () => Math.round((next() * span) / 96) * 96;
    const paths = new Map<string, string>();
    for (let i = 0; i < count; i++) {
      const id = `l${String(i).padStart(4, '0')}`;
      const kind = i % 5;
      if (kind === 0) paths.set(id, `M${at()},${at()}L${at()},${at()}`);
      else if (kind === 1) {
        const [x1, y1, x2, y2] = [lattice(), lattice(), lattice(), lattice()];
        paths.set(id, `M${x1},${y1}L${x2},${y1}L${x2},${y2}`);
      } else if (kind === 2) {
        const [x1, y1, x2, y2] = [at(), at(), at() + 40, at() + 40];
        const mid = Math.round((y1 + y2) / 2);
        paths.set(id, `M${x1},${y1}L${x1},${mid - 12}Q${x1},${mid} ${x1 + 12},${mid}L${x2 - 12},${mid}Q${x2},${mid} ${x2},${mid + 12}L${x2},${y2}`);
      } else if (kind === 3) {
        const [x1, y1, x2, y2] = [at(), at(), at(), at()];
        paths.set(id, `M${x1},${y1} C${x1},${y1 + 120} ${x2},${y2 - 120} ${x2},${y2}`);
      } else {
        // One of a fan: every such link leaves the same point.
        const [x2, y2] = [at(), at()];
        paths.set(id, `M${span / 2},${span / 3} C${span / 2},${span / 3 + 90} ${x2},${y2 - 90} ${x2},${y2}`);
      }
    }
    return paths;
  };

  const whole = (paths: Map<string, string>) => {
    const pass = jumpPass(paths);
    pass.step(Infinity);
    return pass;
  };

  it('gives each link the hops it finds by looking at every other link', () => {
    for (const [seed, count, span] of [[1, 60, 600], [2, 140, 2400], [3, 90, 40_000], [4, 200, 900]] as const) {
      const paths = tangle(seed, count, span);
      const pass = whole(paths);
      let hops = 0;
      for (const [id, d] of paths) {
        for (const gap of [10, 26]) {
          const want = jumpsFor(id, d, paths, gap);
          hops += want.length;
          expect(pass.jumpsOf(id, gap), `${id} of diagram ${seed}, hops ${gap} apart`).toEqual(want);
        }
      }
      expect(hops, `diagram ${seed}`).toBeGreaterThan(count);
    }
  });

  it('comes to the same hops however the work is cut up', () => {
    const paths = tangle(5, 120, 1800);
    const once = whole(paths);
    const sliced = jumpPass(paths);
    let slices = 0;
    while (!sliced.step(500)) slices += 1;
    expect(slices).toBeGreaterThan(20);
    for (const id of paths.keys()) expect(sliced.jumpsOf(id), id).toEqual(once.jumpsOf(id));
  });

  it('says nothing until it is done, and nothing for a link it was not given', () => {
    const paths = new Map([['a', 'M0,50L200,50'], ['b', 'M100,0L100,100']]);
    const pass = jumpPass(paths);
    expect(pass.done).toBe(false);
    expect(pass.jumpsOf('a')).toEqual([]);
    expect(pass.step(Infinity)).toBe(true);
    expect(pass.jumpsOf('a')).toEqual([{ x: 100, y: 50 }]);
    expect(pass.jumpsOf('b')).toEqual([]);
    expect(pass.jumpsOf('c')).toEqual([]);
  });

  it('does not compare the links of one device piece by piece with each other', () => {
    // Three hundred links curving out of one point: each lies in every
    // other's rectangle, and few of them meet anywhere but at the device.
    const paths = new Map<string, string>();
    for (let i = 0; i < 300; i++) {
      const x = ((i % 30) - 15) * 200;
      const y = 400 + Math.floor(i / 30) * 170;
      paths.set(`f${i}`, `M0,0 C0,120 ${x},${y - 120} ${x},${y}`);
    }
    // Every piece of each against every piece of each other is ninety
    // million comparisons.
    const before = runComparisons();
    const pass = whole(paths);
    expect(runComparisons() - before).toBeLessThan(3_000_000);
    for (const [id, d] of [...paths].filter((_, i) => i % 7 === 0)) expect(pass.jumpsOf(id), id).toEqual(jumpsFor(id, d, paths));
  });

  it('ignores a path it cannot read instead of stopping on it', () => {
    const paths = new Map([['a', 'M0,50L200,50'], ['b', 'M100,0L100,100'], ['bad', 'M0,0LInfinity,NaN'], ['empty', '']]);
    expect(whole(paths).jumpsOf('a')).toEqual([{ x: 100, y: 50 }]);
  });
});

describe('lines that lie along one another', () => {
  const whole = (paths: Iterable<[string, string]>) => {
    const pass = jumpPass(paths);
    pass.step(Infinity);
    return pass;
  };

  it('are not a crossing: two runs a fraction of a degree apart do not hop', () => {
    // Two long runs, one a tenth of a pixel across the other from end to
    // end: one line to the eye, which pass through each other at 500.
    expect(crossing({ x: 0, y: 0, x2: 1000, y2: 0 }, { x: 100, y: 0.05, x2: 900, y2: -0.05 })).toBeNull();
    const pass = whole([['a', 'M0,0L1000,0'], ['b', 'M100,0.05L900,-0.05']]);
    expect(pass.jumpsOf('a')).toEqual([]);
    expect(pass.jumpsOf('b')).toEqual([]);
    // Two curves between the same two places, their ends a hair apart.
    const curves = whole([
      ['c1', 'M0,0 C0,120 600,280 600,400'],
      ['c2', 'M0.3,0 C0.3,120 599.7,280 599.7,400'],
    ]);
    expect(curves.jumpsOf('c1')).toEqual([]);
    expect(curves.jumpsOf('c2')).toEqual([]);
  });

  it('while a crossing at a few degrees still hops', () => {
    const at = crossing({ x: 0, y: 0, x2: 1000, y2: 0 }, { x: 100, y: 20, x2: 900, y2: -20 });
    expect(at).not.toBeNull();
    expect(at!.x).toBeCloseTo(500, 6);
  });

  it('searches links drawn along one path as one link, and hops over them once', () => {
    // A cable across and a cable down, each written into the page twenty
    // times over.
    const paths: [string, string][] = [];
    for (let i = 0; i < 20; i++) paths.push([`across-${String(i).padStart(2, '0')}`, 'M0,100L400,100'], [`down-${String(i).padStart(2, '0')}`, 'M200,0L200,300']);
    const before = runComparisons();
    const pass = whole(paths);
    // One pair of runs compared, not four hundred.
    expect(runComparisons() - before).toBe(1);
    for (let i = 0; i < 20; i++) {
      expect(pass.jumpsOf(`across-${String(i).padStart(2, '0')}`)).toEqual([{ x: 200, y: 100 }]);
      expect(pass.jumpsOf(`down-${String(i).padStart(2, '0')}`)).toEqual([]);
    }
    // And between two copies both sloping, which of the two hops does not
    // go by which copy is asked: every copy of one link hops, none of the other.
    const sloping: [string, string][] = [['z-1', 'M0,0L400,300'], ['a-1', 'M0,300L400,0'], ['a-2', 'M0,300L400,0'], ['z-2', 'M0,0L400,300']];
    const slope = whole(sloping);
    expect(slope.jumpsOf('z-1')).toEqual(slope.jumpsOf('z-2'));
    expect(slope.jumpsOf('a-1')).toEqual(slope.jumpsOf('a-2'));
    expect(slope.jumpsOf('z-1').length + slope.jumpsOf('a-1').length).toBe(1);
  });
});

describe('how many hops are drawn', () => {
  it('stops at the most one link is drawn with, and says that it did', () => {
    // One link across, and half as many again links down as it may hop over.
    const count = Math.round(MAX_HOPS_PER_LINK * 1.5);
    const paths: [string, string][] = [['across', `M-400,100L${count * 12 + 500},100`]];
    for (let i = 0; i < count; i++) paths.push([`down-${i}`, `M${50 + i * 12},0L${50 + i * 12},300`]);
    const pass = jumpPass(paths);
    pass.step(Infinity);
    expect(pass.cut).toBe(false);
    expect(pass.jumpsOf('down-3')).toEqual([]);
    expect(pass.cut).toBe(false);
    expect(pass.jumpsOf('across')).toHaveLength(MAX_HOPS_PER_LINK);
    expect(pass.cut).toBe(true);
  });

  it('leaves a link with as many as it may have alone', () => {
    const paths: [string, string][] = [['across', `M-400,100L${MAX_HOPS_PER_LINK * 12 + 500},100`]];
    for (let i = 0; i < MAX_HOPS_PER_LINK; i++) paths.push([`down-${i}`, `M${50 + i * 12},0L${50 + i * 12},300`]);
    const pass = jumpPass(paths);
    pass.step(Infinity);
    expect(pass.jumpsOf('across')).toHaveLength(MAX_HOPS_PER_LINK);
    expect(pass.cut).toBe(false);
  });

  it('keeps every hop of a page that is within its limit', () => {
    expect(overPageLimit([['a', 100], ['b', MAX_HOPS_PER_PAGE - 100], ['c', 0]]).size).toBe(0);
  });

  it('past the page limit, the links with the fewest crossings keep their hops', () => {
    const plain = overPageLimit([['busy', 60], ['quiet', 2], ['none', 0], ['middling', 30], ['busier', 61]], 95);
    // 2 + 30 + 60 fit; the next does not, and nothing after it is taken.
    expect([...plain]).toEqual(['busier']);
    expect([...overPageLimit([['x', 50], ['y', 50], ['z', 50]], 100)]).toEqual(['z']);
    expect([...overPageLimit([['x', 80], ['y', 30], ['z', 80]], 100)]).toEqual(['x', 'z']);
  });
});

describe('hops drawn in a path of their own', () => {
  it('leave the line in straight runs, which stops at each hop and starts again after it', () => {
    const arcs = withJumps('M0,50L200,50', [{ x: 100, y: 50 }, { x: 40, y: 50 }], 5);
    expect(arcs).toBe('M0,50L35,50A5,5 0 0 1 45,50L95,50A5,5 0 0 1 105,50L200,50');
    const apart = { d: '' };
    const tally = { hops: 0 };
    const line = withJumps('M0,50L200,50', [{ x: 100, y: 50 }, { x: 40, y: 50 }], 5, { apart, tally });
    expect(line).toBe('M0,50L35,50M45,50L95,50M105,50L200,50');
    // The same arcs, each from where the line stopped.
    expect(apart.d).toBe('M35,50A5,5 0 0 1 45,50M95,50A5,5 0 0 1 105,50');
    expect(tally.hops).toBe(2);
  });

  it('leave a path with no hop on it as it is, and add nothing', () => {
    const apart = { d: '' };
    expect(withJumps('M0,50L200,50', [{ x: 100, y: 90 }], 5, { apart })).toBe('M0,50L200,50');
    expect(apart.d).toBe('');
  });

  it('keep the corners of a stepped line in the line', () => {
    const d = 'M0,0L95,0Q100,0 100,5L100,200';
    const apart = { d: '' };
    const line = withJumps(d, [{ x: 50, y: 0 }, { x: 100, y: 120 }], 5, { apart });
    expect(line).toContain('Q100,0 100,5');
    expect(line).not.toContain('A');
    expect((apart.d.match(/A/g) ?? []).length).toBe(2);
    expect(apart.d).not.toMatch(/[LQC]/);
  });

  it('count every hop cut, and none left out', () => {
    const tally = { hops: 0 };
    // The second is too near the end of the run to be drawn.
    withJumps('M0,50L200,50', [{ x: 60, y: 50 }, { x: 198, y: 50 }, { x: 140, y: 50 }], 5, { tally });
    expect(tally.hops).toBe(2);
  });

  it('are taken out of a curve as well', () => {
    const d = 'M0,0C100,0 100,200 200,200';
    const apart = { d: '' };
    const tally = { hops: 0 };
    const line = withJumps(d, [{ x: 100, y: 100 }], 5, { apart, tally });
    expect(line).not.toContain('A');
    expect((line.match(/M/g) ?? []).length).toBe(2);
    expect((apart.d.match(/A5,5/g) ?? []).length).toBe(1);
    expect(tally.hops).toBe(1);
  });
});
