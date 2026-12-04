/**
 * "What's new" after an update: whether to offer the release notes, and
 * which part of them.
 *
 * The notes are `docs/RELEASE-NOTES.md`, compiled into the page, so offering
 * them sends nothing anywhere. The setting `lastSeenVersion` holds the last
 * version whose notes were offered. A copy installed before the setting
 * existed and already holding projects is given `"0"` by the schema's step,
 * so its first start on this version counts as an upgrade; a first install
 * has no value at all and shows nothing.
 */
import { helpSections, type HelpBlock } from './helpDoc';

/** A version's numbers, `2.22.16` → `[2, 22, 16]`; anything after a `-` or
 *  `+` is ignored. `null` when it is not a version at all. */
export function versionParts(v: string): number[] | null {
  const core = v.trim().split(/[-+]/)[0] ?? '';
  if (!/^\d+(\.\d+)*$/.test(core)) return null;
  return core.split('.').map(Number);
}

/** Negative when `a` is older than `b`, zero when the same, positive when
 *  newer. Missing parts count as zero, so `0` is older than any release. */
export function compareVersions(a: number[], b: number[]): number {
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) {
    const d = (a[i] ?? 0) - (b[i] ?? 0);
    if (d !== 0) return d;
  }
  return 0;
}

export interface WhatsNewDecision {
  /** Offer this version's notes. */
  show: boolean;
  /** Store the running version as the last seen. */
  record: boolean;
}

/**
 * What to do at start, from the stored value and the running version.
 *
 * - Nothing stored: a first install. Nothing is shown; the version is kept.
 * - Older than this one: an upgrade. Shown once, and the version is kept.
 * - The same: nothing.
 * - Newer (a copy put back to an older version): nothing shown, and the
 *   running version is kept so the next upgrade is told of.
 * - A running version that is not a version, as a copy run outside the
 *   desktop shell reports: nothing at all.
 */
export function decideWhatsNew(lastSeen: string | undefined, running: string): WhatsNewDecision {
  const now = versionParts(running);
  if (!now) return { show: false, record: false };
  if (lastSeen === undefined || lastSeen.trim() === '') return { show: false, record: true };
  const then = versionParts(lastSeen);
  // A stored value that cannot be read is replaced, and nothing is offered:
  // whether it was older is not known.
  if (!then) return { show: false, record: true };
  const d = compareVersions(then, now);
  if (d < 0) return { show: true, record: true };
  if (d > 0) return { show: false, record: true };
  return { show: false, record: false };
}

export interface ReleaseNotesSection {
  version: string;
  /** As the heading gives it, `2026-12-02`, or empty. */
  date: string;
  /** The section's Markdown below its heading, a wrapped line joined to
   *  the bullet or paragraph it continues. */
  body: string;
}

/**
 * The section of the release notes for one version: from its `## X.Y.Z`
 * heading to the next `## ` heading. `null` when the notes have none.
 */
export function releaseNotesFor(markdown: string, version: string): ReleaseNotesSection | null {
  const lines = markdown.split('\n');
  const escaped = version.trim().replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const heading = new RegExp(`^## ${escaped}(?![\\w.])\\s*(?:[\\u2014-]+\\s*(.*))?$`);
  const start = lines.findIndex((l) => heading.test(l));
  if (start < 0) return null;
  const date = (heading.exec(lines[start]!)?.[1] ?? '').trim();
  let end = lines.findIndex((l, i) => i > start && /^## /.test(l));
  if (end < 0) end = lines.length;
  return { version: version.trim(), date, body: unwrap(lines.slice(start + 1, end)).join('\n').trim() };
}

/** A section's body as the blocks the guide is drawn with. The guide's
 *  reader keeps only what is under a `##` heading, so the body is given one. */
export function releaseNoteBlocks(section: ReleaseNotesSection): HelpBlock[] {
  return helpSections(`## ${section.version}\n${section.body}`)[0]?.blocks ?? [];
}

/** An indented line continues the line above it; the notes are wrapped for
 *  reading in a terminal and the window re-wraps them. */
function unwrap(lines: string[]): string[] {
  const out: string[] = [];
  for (const line of lines) {
    const prev = out[out.length - 1];
    if (/^\s+\S/.test(line) && prev !== undefined && prev.trim() !== '' && !/^\s*```/.test(line)) {
      out[out.length - 1] = `${prev} ${line.trim()}`;
    } else {
      out.push(line);
    }
  }
  return out;
}
