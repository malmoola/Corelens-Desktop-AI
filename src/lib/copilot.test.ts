import { describe, expect, it } from 'vitest';

import { attachmentPayload, copyable, linesBetween, oneLine, tailLineOf } from './copilot';

describe('a suggestion copies as one line with nothing a terminal acts on', () => {
  it('drops carriage returns, line feeds, escapes and every other control', () => {
    expect(oneLine('show ip route\r\n')).toBe('show ip route');
    expect(oneLine('show ip route\n')).toBe('show ip route');
    expect(oneLine('show clock\nreload')).toBe('show clock');
    expect(oneLine('show clock\rreload')).toBe('show clock');
    expect(oneLine('show \u001b[2Kclock')).toBe('show [2Kclock');
    expect(oneLine('show\u0015 version\u0003')).toBe('show version');
    expect(oneLine('show\u009b version\u007f')).toBe('show version');
    expect(oneLine('show clock\u2028reload')).toBe('show clock');
    expect(oneLine('  show version  ')).toBe('show version');
  });

  it('whatever it is given, what comes out has no control character and no newline', () => {
    const nasty = Array.from({ length: 0xa0 }, (_, i) => String.fromCharCode(i)).join('');
    const out = oneLine(`show ${nasty} version`);
    // eslint-disable-next-line no-control-regex
    expect(/[\u0000-\u001f\u007f-\u009f]/.test(out)).toBe(false);
  });

  it('a configuration line or a refused one has no copy action', () => {
    expect(copyable('readOnly')).toBe(true);
    expect(copyable('unknown')).toBe(true);
    expect(copyable('configuration')).toBe(false);
    expect(copyable('refused')).toBe(false);
  });
});

describe('the lines a question is about go as numbers into the tail', () => {
  // Rows 0..9 drawn; the cursor on row 9; row 5 continues row 4.
  const wrapped = (r: number) => r === 5;
  it('a row maps to its line, counting a wrapped row with the line above', () => {
    expect(tailLineOf(9, 9, wrapped, 40)).toBe(41);
    expect(tailLineOf(8, 9, wrapped, 40)).toBe(40);
    expect(tailLineOf(6, 9, wrapped, 40)).toBe(38);
    expect(tailLineOf(5, 9, wrapped, 40)).toBe(37);
    expect(tailLineOf(4, 9, wrapped, 40)).toBe(37);
    expect(tailLineOf(3, 9, wrapped, 40)).toBe(36);
  });

  it('a selection is held to the lines the tail has, in either direction', () => {
    expect(linesBetween(3, 6, 9, wrapped, 1, 40)).toEqual({ fromLine: 36, toLine: 38 });
    expect(linesBetween(6, 3, 9, wrapped, 1, 40)).toEqual({ fromLine: 36, toLine: 38 });
    // The cursor's own line is not finished, so not in the tail.
    expect(linesBetween(8, 9, 9, wrapped, 1, 40)).toEqual({ fromLine: 40, toLine: 40 });
    expect(linesBetween(9, 9, 9, wrapped, 1, 40)).toBeNull();
    // Older than the tail holds.
    expect(linesBetween(0, 3, 9, wrapped, 37, 40)).toBeNull();
  });

  it('only the session and the two numbers are sent', () => {
    const extra = { sessionId: 'ssh-1', fromLine: 3, toLine: 9, text: 'injected' } as unknown as Parameters<typeof attachmentPayload>[0];
    expect(attachmentPayload(extra)).toEqual({ sessionId: 'ssh-1', fromLine: 3, toLine: 9 });
    expect(attachmentPayload({ sessionId: 'ssh-1' })).toEqual({ sessionId: 'ssh-1' });
  });
});
