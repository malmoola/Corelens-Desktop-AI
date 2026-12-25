/**
 * A number typed into a field, read the way a person types it.
 *
 * Read at every keystroke and corrected at once, a field fights the person
 * typing: with sizes from 8 to 32, the "1" of "14" became 8 and the "4"
 * then made it 84, held at 32; a port that fell back to 22 the moment it was
 * empty could not be emptied to type another. So the text is left as typed.
 * While it is being typed, a whole number that is already in range is taken
 * as it stands, so the arrows and a form sent at once see it; anything else
 * waits until the field is left or Enter is pressed, and only then is it put
 * in range, or the value it had is put back.
 *
 * Enter is the field left and, in a form, the form sent. A number the field
 * had to correct is not the one the person typed, so that Enter corrects
 * and sends nothing (`onEnter`'s `corrected`); the next one sends what is
 * then shown. Escape puts back the value the field had when it was entered,
 * whatever was taken on the way. A field whose number acts on something as
 * soon as it is taken (a setting sent to every open session) takes nothing
 * while it is typed: see `NumberField`'s `live`.
 */

export interface NumberRule {
  min?: number;
  max?: number;
  /** Whether no number at all is an answer (the field may be left empty). */
  optional?: boolean;
}

/** What the field shows for a value. */
export function shown(value: number | null | undefined): string {
  return value === null || value === undefined || !Number.isFinite(value) ? '' : String(value);
}

function whole(text: string): number | null {
  const trimmed = text.trim();
  if (!/^[+-]?\d+$/.test(trimmed)) return null;
  const n = Number(trimmed);
  return Number.isSafeInteger(n) ? n : null;
}

function inRange(n: number, rule: NumberRule): boolean {
  return (rule.min === undefined || n >= rule.min) && (rule.max === undefined || n <= rule.max);
}

/**
 * What the text means while it is still being typed: `{ value }` to take
 * now, or `null` to wait for the field to be left.
 */
export function whileTyping(text: string, rule: NumberRule): { value: number | null } | null {
  if (text.trim() === '') return rule.optional ? { value: null } : null;
  const n = whole(text);
  return n !== null && inRange(n, rule) ? { value: n } : null;
}

/**
 * What the field holds once it is left: the number typed, put in range; no
 * number where none is an answer; else the value it had before.
 */
export function onLeave(text: string, before: number | null, rule: NumberRule): number | null {
  if (text.trim() === '') return rule.optional ? null : before;
  const n = whole(text);
  if (n === null) return before;
  let v = n;
  if (rule.min !== undefined) v = Math.max(v, rule.min);
  if (rule.max !== undefined) v = Math.min(v, rule.max);
  return v;
}

/**
 * What Enter makes of the text: the value the field then holds, as
 * `onLeave` has it, and whether that is not what was typed (put in
 * range, or put back), in which case nothing should be sent with it yet.
 */
export function onEnter(text: string, before: number | null, rule: NumberRule): { value: number | null; corrected: boolean } {
  const value = onLeave(text, before, rule);
  if (text.trim() === '') return { value, corrected: value !== null };
  const typed = whole(text);
  return { value, corrected: typed === null || typed !== value };
}
