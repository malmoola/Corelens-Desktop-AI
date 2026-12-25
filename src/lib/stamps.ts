/**
 * The moments inside a sentence the backend wrote.
 *
 * A report is kept as it was written, each moment in it as
 * `2026-01-31 12:07 UTC`, which means the same wherever the file is read.
 * In the window every moment is shown the way the Times setting says, and
 * one inside a sentence is no exception: two forms on one screen look like
 * two clocks.
 */
const STAMP = /\b(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})(?::(\d{2}))? UTC\b/g;

/** `text` with each moment in it written by `when`; without seconds where
 *  the text gave none. */
export function restamp(text: string, when: (ms: number, seconds?: boolean) => string): string {
  return text.replace(STAMP, (all, y: string, mo: string, d: string, h: string, mi: string, s?: string) => {
    const ms = Date.UTC(+y, +mo - 1, +d, +h, +mi, +(s ?? 0));
    return Number.isFinite(ms) ? when(ms, s !== undefined) : all;
  });
}

/** The same for a line of evidence. What a device wrote is quoted as it
 *  wrote it; only the moment Corelens says it was collected is rewritten. */
export function restampEvidence(line: string, when: (ms: number, seconds?: boolean) => string): string {
  return line.replace(/\bcollected (\d{4}-\d{2}-\d{2} \d{2}:\d{2}(?::\d{2})? UTC)/gi, (all, at: string) => all.slice(0, -at.length) + restamp(at, when));
}
