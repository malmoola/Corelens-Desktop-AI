import { describe, expect, it } from 'vitest';

import { hunkChanges, hunkPath, hunkRange, limitHunks } from './configDiff';
import type { DiffHunk, HunkLine } from './ipc';

const line = (kind: HunkLine['kind'], value: string, old: number | null, nw: number | null): HunkLine =>
  ({ kind, value, old, new: nw });

// Invented for the test.
const hunk: DiffHunk = {
  path: ['router bgp 65000', 'address-family ipv4'],
  oldStart: 27, oldLines: 6, newStart: 26, newLines: 7, skippedBefore: 9,
  lines: [
    line('same', ' address-family ipv4', 28, 27),
    line('same', '  network 198.51.100.0 mask 255.255.255.0', 29, 28),
    line('added', '  network 203.0.113.0 mask 255.255.255.0', null, 29),
    line('removed', '  neighbor 192.0.2.1 shutdown', 30, null),
    line('same', ' exit-address-family', 31, 30),
  ],
};

describe('a configuration diff in hunks', () => {
  it('names a hunk by its sections, outermost first', () => {
    expect(hunkPath(hunk)).toBe('router bgp 65000 > address-family ipv4');
    expect(hunkPath({ ...hunk, path: [] })).toBe('');
  });

  it('gives its ranges as a unified diff does', () => {
    expect(hunkRange(hunk)).toBe('-27,6 +26,7');
  });

  it('counts only the changed lines', () => {
    expect(hunkChanges(hunk)).toBe(2);
  });

  it('cuts at a number of changed lines and keeps the context before the cut', () => {
    const two = [hunk, { ...hunk, oldStart: 50, newStart: 50 }];
    expect(limitHunks(two, 4)).toEqual({ hunks: two, cut: false });
    const { hunks, cut } = limitHunks(two, 3);
    expect(cut).toBe(true);
    expect(hunks).toHaveLength(2);
    expect(hunks[1]!.lines.map((l) => l.kind)).toEqual(['same', 'same', 'added']);
    expect([hunks[1]!.oldLines, hunks[1]!.newLines]).toEqual([2, 3]);
    expect(limitHunks(two, 2).hunks).toHaveLength(1);
  });
});
