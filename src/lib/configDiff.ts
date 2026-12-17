// A configuration diff drawn in hunks: each headed by the sections it is in
// and its line ranges, its lines numbered on both sides. The hunks
// themselves are computed in Rust (`confdiff.rs`); this is what the
// interface needs to draw and cut them.
import type { DiffHunk } from './ipc';

/** The sections a hunk is in, outermost first: `router bgp 65000 > address-family ipv4`.
 *  Empty at the top level. */
export function hunkPath(h: DiffHunk): string {
  return h.path.join(' > ');
}

/** A hunk's line ranges as a unified diff writes them: `-11,4 +11,5`. */
export function hunkRange(h: DiffHunk): string {
  return `-${h.oldStart},${h.oldLines} +${h.newStart},${h.newLines}`;
}

/** How many lines of a hunk are changes. */
export function hunkChanges(h: DiffHunk): number {
  return h.lines.reduce((n, l) => n + (l.kind === 'same' ? 0 : 1), 0);
}

/** The hunks cut down to at most `max` changed lines, the last cut part way
 *  if need be; `cut` says whether anything was left out. */
export function limitHunks(hunks: readonly DiffHunk[], max: number): { hunks: DiffHunk[]; cut: boolean } {
  const out: DiffHunk[] = [];
  let left = max;
  for (const h of hunks) {
    const changes = hunkChanges(h);
    if (changes <= left) {
      out.push(h);
      left -= changes;
      continue;
    }
    if (left > 0) {
      let seen = 0;
      const end = h.lines.findIndex((l) => l.kind !== 'same' && ++seen > left);
      const lines = end < 0 ? h.lines : h.lines.slice(0, end);
      out.push({
        ...h,
        lines,
        oldLines: lines.filter((l) => l.old !== null).length,
        newLines: lines.filter((l) => l.new !== null).length,
      });
    }
    return { hunks: out, cut: true };
  }
  return { hunks: out, cut: false };
}
