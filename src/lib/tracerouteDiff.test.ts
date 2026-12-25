import { describe, expect, it } from 'vitest';
import { changedHops as changedBetween, comparedUpTo } from './tracerouteDiff';
import type { TracerouteHopDto } from './ipc';

const hop = (n: number, hosts: (string | null)[]): TracerouteHopDto => ({
  hop: n,
  probes: hosts.map((host) => ({ host, rttMs: host ? 10 : null })),
});

const whole = (hops: TracerouteHopDto[]) => ({ hops, complete: true });
const cut = (hops: TracerouteHopDto[]) => ({ hops, complete: false });
const changedHops = (previous: TracerouteHopDto[] | null, current: TracerouteHopDto[]) =>
  changedBetween(previous && whole(previous), whole(current));

describe('changedHops', () => {
  it('is empty with no previous run', () => {
    expect(changedHops(null, [hop(1, ['a']), hop(2, ['b'])])).toEqual(new Set());
  });

  it('is empty when every hop answers from the same routers', () => {
    const previous = [hop(1, ['a']), hop(2, ['b', 'b', 'c'])];
    const current = [hop(1, ['a']), hop(2, ['c', 'b', 'b'])];
    expect(changedHops(previous, current)).toEqual(new Set());
  });

  it('flags a hop whose router changed', () => {
    const previous = [hop(1, ['a']), hop(2, ['b'])];
    const current = [hop(1, ['a']), hop(2, ['x'])];
    expect(changedHops(previous, current)).toEqual(new Set([2]));
  });

  it('flags a hop that started answering', () => {
    const previous = [hop(1, ['a']), hop(2, [null, null, null])];
    const current = [hop(1, ['a']), hop(2, ['b', 'b', 'b'])];
    expect(changedHops(previous, current)).toEqual(new Set([2]));
  });

  it('flags a hop that stopped answering', () => {
    const previous = [hop(1, ['a']), hop(2, ['b'])];
    const current = [hop(1, ['a']), hop(2, [null, null, null])];
    expect(changedHops(previous, current)).toEqual(new Set([2]));
  });

  it('flags a new hop with no prior counterpart', () => {
    const previous = [hop(1, ['a'])];
    const current = [hop(1, ['a']), hop(2, ['new'])];
    expect(changedHops(previous, current)).toEqual(new Set([2]));
  });

  it('is order-independent for which router answered which probe', () => {
    const previous = [hop(1, ['a', 'b', 'a'])];
    const current = [hop(1, ['b', 'a', 'a'])];
    expect(changedHops(previous, current)).toEqual(new Set());
  });
});

describe('a trace that was cut short', () => {
  const stars = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => hop(from + i, [null, null, null]));

  it('says nothing of the hops it never came to', () => {
    expect(changedBetween(cut(stars(1, 11)), whole(stars(1, 30)))).toEqual(new Set());
    expect(changedBetween(cut([hop(1, ['a']), hop(2, ['b'])]), whole([hop(1, ['a']), hop(2, ['b']), hop(3, ['c'])]))).toEqual(new Set());
    expect(comparedUpTo(cut(stars(1, 11)), whole(stars(1, 30)))).toEqual({ hop: 11, lastWasCut: true });
  });

  it('still shows a hop it did come to as changed', () => {
    expect(changedBetween(cut([hop(1, ['a']), hop(2, ['b']), hop(3, ['c'])]), whole([hop(1, ['a']), hop(2, ['x']), hop(3, ['c']), hop(4, ['d'])]))).toEqual(new Set([2]));
    expect(changedBetween(cut([hop(1, ['a']), hop(2, ['b'])]), whole([hop(1, ['a']), hop(2, ['x'])]))).toEqual(new Set([2]));
  });

  it('may have been waiting for the rest of its last hop', () => {
    expect(changedBetween(cut([hop(1, ['a']), hop(2, [null])]), whole([hop(1, ['a']), hop(2, ['b', 'b', 'b'])]))).toEqual(new Set());
    expect(changedBetween(whole([hop(1, ['a']), hop(2, ['b', 'c'])]), cut([hop(1, ['a']), hop(2, ['b'])]))).toEqual(new Set());
    // Asked in full, the same hop gone silent is a change.
    expect(changedBetween(cut([hop(1, ['a']), hop(2, ['b'])]), whole([hop(1, ['a']), hop(2, [null, null])]))).toEqual(new Set([2]));
  });

  it('is compared as far as both went, and whole traces are compared whole', () => {
    expect(comparedUpTo(whole(stars(1, 30)), cut(stars(1, 4)))).toEqual({ hop: 4, lastWasCut: false });
    expect(comparedUpTo(cut(stars(1, 4)), cut(stars(1, 4)))).toBeNull();
    expect(comparedUpTo(whole(stars(1, 3)), whole(stars(1, 9)))).toBeNull();
  });
});
