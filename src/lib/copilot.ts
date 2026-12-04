/**
 * The terminal copilot's page side: which lines of a session a question
 * is about, by their numbers in the session's tail, and what a suggestion
 * copies as.
 *
 * The lines go to Rust as numbers only; Rust reads them from the session
 * itself, cleaned, and never takes their text from the page. A suggestion
 * comes back classified by Rust. Only one Rust found read-only, or one it
 * could not judge, is copied, and then as one line with nothing in it a
 * terminal would act on: pasted, it sits at the prompt until the engineer
 * presses Enter.
 */

export type SuggestionClass = 'readOnly' | 'configuration' | 'unknown' | 'refused';

export interface Suggestion {
  command: string;
  class: SuggestionClass;
  reason: string;
}

/** What the page sends with a copilot question: a session and two line
 *  numbers, nothing else. */
export interface TerminalAttachment {
  sessionId: string;
  fromLine?: number;
  toLine?: number;
}

/** Exactly the fields Rust's attachment declares. */
export function attachmentPayload(a: TerminalAttachment): TerminalAttachment {
  const out: TerminalAttachment = { sessionId: a.sessionId };
  if (a.fromLine !== undefined) out.fromLine = a.fromLine;
  if (a.toLine !== undefined) out.toLine = a.toLine;
  return out;
}

/** Whether a chip of this class has a copy action. A configuration line
 *  is shown and never copied; a refused one neither. */
export function copyable(c: SuggestionClass): boolean {
  return c === 'readOnly' || c === 'unknown';
}

/**
 * A command as it is copied: one line, with every C0 and C1 control
 * character (carriage return, line feed and escape among them), delete and
 * the Unicode line and paragraph separators taken out, and no trailing
 * newline or space. Where the command had more than one line, only the
 * first is kept.
 */
export function oneLine(command: string): string {
  const first = command.split(/\r\n|\r|\n|\u2028|\u2029/)[0] ?? '';
  // eslint-disable-next-line no-control-regex
  return first.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/g, '').trim();
}

/**
 * The number in the session's tail of the line drawn on buffer row `row`
 * (counted from 0), given the row the cursor is on, which rows continue a
 * line wrapped from the row above, and the number of the last whole line
 * the tail holds. The cursor's row is the line not yet ended, `last + 1`;
 * each line that starts below `row` and at or above the cursor is one
 * line further on.
 */
export function tailLineOf(row: number, cursorRow: number, wrapped: (row: number) => boolean, last: number): number {
  let after = 0;
  for (let r = row + 1; r <= cursorRow; r++) if (!wrapped(r)) after++;
  return last + 1 - after;
}

/**
 * The tail's lines between two buffer rows, held to what the tail has:
 * the first line no earlier than `first`, the last no later than `last`.
 * Null when nothing between them is a whole line the tail holds.
 */
export function linesBetween(fromRow: number, toRow: number, cursorRow: number, wrapped: (row: number) => boolean, first: number, last: number): { fromLine: number; toLine: number } | null {
  const [a, b] = fromRow <= toRow ? [fromRow, toRow] : [toRow, fromRow];
  const fromLine = Math.max(first, tailLineOf(a, cursorRow, wrapped, last));
  const toLine = Math.min(last, tailLineOf(Math.min(b, cursorRow), cursorRow, wrapped, last));
  return fromLine <= toLine ? { fromLine, toLine } : null;
}
