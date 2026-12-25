import { describe, expect, it } from 'vitest';

import { onEnter, onLeave, shown, whileTyping } from './numberDraft';

const size = { min: 8, max: 32 };
const port = { min: 1, max: 65535 };

/** The values taken, keystroke by keystroke, of `typed` into a field. */
function typing(typed: string, rule: typeof size & { optional?: boolean }, start: number | null) {
  let value = start;
  const taken: (number | null)[] = [];
  for (let i = 1; i <= typed.length; i++) {
    const now = whileTyping(typed.slice(0, i), rule);
    if (now) value = now.value;
    taken.push(value);
  }
  return { value, taken };
}

describe('a number typed into a field', () => {
  it('takes 14 typed into a size of 8 to 32 without making the 1 an 8', () => {
    const { value, taken } = typing('14', size, 12);
    expect(taken).toEqual([12, 14]);
    expect(onLeave('14', value, size)).toBe(14);
  });

  it('puts a size out of range in range only when the field is left', () => {
    expect(whileTyping('40', size)).toBeNull();
    expect(onLeave('40', 12, size)).toBe(32);
    expect(onLeave('3', 12, size)).toBe(8);
  });

  it('lets a port be emptied and typed again, and puts the old one back if left empty', () => {
    expect(whileTyping('', port)).toBeNull();
    expect(typing('2262', port, 22).value).toBe(2262);
    expect(onLeave('', 22, port)).toBe(22);
  });

  it('takes no number where none is an answer', () => {
    expect(whileTyping('', { ...port, optional: true })).toEqual({ value: null });
    expect(onLeave(' ', 443, { ...port, optional: true })).toBeNull();
  });

  it('keeps the value it had for text that is no whole number', () => {
    expect(whileTyping('1.5', size)).toBeNull();
    expect(whileTyping('1e1', size)).toBeNull();
    expect(onLeave('abc', 12, size)).toBe(12);
    expect(onLeave('9.5', 12, size)).toBe(12);
  });

  // Enter in a form sends the form. A port of 70000 was put to 65535 and a
  // budget of 0 to 1 in the field while the run started with neither.
  it('says on Enter whether the number is the one typed or one it had to correct', () => {
    expect(onEnter('8443', 22, port)).toEqual({ value: 8443, corrected: false });
    expect(onEnter(' 8443 ', 22, port)).toEqual({ value: 8443, corrected: false });
    expect(onEnter('70000', 7000, port)).toEqual({ value: 65535, corrected: true });
    expect(onEnter('0', 12, { min: 1, optional: true })).toEqual({ value: 1, corrected: true });
    expect(onEnter('abc', 12, size)).toEqual({ value: 12, corrected: true });
    // Emptied where none is an answer is what was typed; where a number
    // is needed, the one before is put back.
    expect(onEnter('', 443, { ...port, optional: true })).toEqual({ value: null, corrected: false });
    expect(onEnter('', 22, port)).toEqual({ value: 22, corrected: true });
  });

  it('shows nothing for no value', () => {
    expect(shown(null)).toBe('');
    expect(shown(12)).toBe('12');
  });
});
