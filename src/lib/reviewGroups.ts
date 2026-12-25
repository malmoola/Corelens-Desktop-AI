/**
 * The review of a crawl's changes, as it is listed: by kind, each kind
 * counted, and narrowed by what is typed into its filter box.
 *
 * A second crawl of a large page lists every moved device unticked and every
 * one not found. Accepting all the moves was one click a device, and the one
 * change looked for was somewhere in a list of hundreds.
 */
import type { Change } from './reconcile';

/** The kinds, in the order the review lists them. */
export const REVIEW_KINDS = ['added', 'changed', 'part', 'moved', 'removed'] as const;
export type ReviewKind = (typeof REVIEW_KINDS)[number];

/** The heading a change is listed under: a device that was only read in
 *  part is not one that changed. */
export const reviewKind = (c: Pick<Change, 'kind' | 'onlyInPart'>): ReviewKind => (c.onlyInPart ? 'part' : c.kind);

/** A review of more changes than this has a filter box: fewer are read at a glance. */
export const REVIEW_FILTER_FROM = 30;

export interface ReviewGroup {
  kind: ReviewKind;
  /** Every change of the kind, whatever the filter says. */
  total: number;
  /** How many of those are ticked. */
  ticked: number;
  /** The ones the filter leaves, in the review's order. */
  shown: Change[];
}

/** Every word typed is in the change's title or its details, in any order
 *  and without regard to case. */
export function changeMatches(change: Pick<Change, 'title' | 'details'>, query: string): boolean {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const text = [change.title, ...change.details].join(' ').toLowerCase();
  return words.every((w) => text.includes(w));
}

/**
 * The review's groups. A kind with no change is not a group; under a filter,
 * neither is one the filter leaves nothing of, though its changes stay as
 * they were ticked.
 */
export function reviewGroups(changes: readonly Change[], ticked: ReadonlySet<string>, query = ''): ReviewGroup[] {
  const filtering = query.trim() !== '';
  const groups: ReviewGroup[] = [];
  for (const kind of REVIEW_KINDS) {
    const all = changes.filter((c) => reviewKind(c) === kind);
    if (all.length === 0) continue;
    const shown = filtering ? all.filter((c) => changeMatches(c, query)) : all;
    if (filtering && shown.length === 0) continue;
    groups.push({ kind, total: all.length, ticked: all.filter((c) => ticked.has(c.id)).length, shown });
  }
  return groups;
}

/** The ticks after these changes are all ticked, or all unticked; every
 *  other change stays as it was. */
export function withTicks(ticked: ReadonlySet<string>, ids: readonly string[], on: boolean): Set<string> {
  const next = new Set(ticked);
  for (const id of ids) {
    if (on) next.add(id);
    else next.delete(id);
  }
  return next;
}
