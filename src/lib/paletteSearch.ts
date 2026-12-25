/**
 * The palette's search.
 *
 * One rule for every group of the palette (the device classes, the
 * boundaries, the notes, a project's own shapes, the shape library, a folder
 * of icons): a thing is listed while what was typed is somewhere in one of
 * its names. The notes were a group the search did not reach, so they stayed
 * listed under any search, and a search that matched nothing looked like one
 * that had found three things.
 */

/** What was typed, as it is compared: without the spaces round it, in lower case. */
export const searchOf = (typed: string): string => typed.trim().toLowerCase();

/** Whether what was typed is in any of a thing's names. Nothing typed, everything is. */
export function matchesSearch(q: string, ...names: (string | undefined)[]): boolean {
  return !q || names.some((name) => name !== undefined && name.toLowerCase().includes(q));
}

/** The notes of the palette: what a drop of each carries, and the glyph it is listed with. */
export const PALETTE_NOTES = [
  { payload: 'note', label: 'palette.note', glyph: 'note' },
  { payload: 'change-note', label: 'palette.changeNote', glyph: 'pen' },
  { payload: 'sticky-note', label: 'palette.stickyNote', glyph: 'sticky' },
] as const;
