import { readdirSync, readFileSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { nextStop } from './keptKeyboard';

/**
 * The keyboard kept inside a dialog. The walk itself is driven in a real
 * browser by the harnesses (`e2e/kept-keyboard.mjs`); what is held here is
 * the rule for where Tab goes, and that no dialog over the window is drawn
 * without it.
 */
const stop = (name: string) => ({ name }) as unknown as HTMLElement;

describe('where Tab goes inside a dialog', () => {
  const a = stop('a');
  const b = stop('b');
  const c = stop('c');
  const stops = [a, b, c];

  it('goes round: from the last stop to the first, and back from the first to the last', () => {
    expect(nextStop(stops, c, false, true)).toBe(a);
    expect(nextStop(stops, a, true, true)).toBe(c);
  });

  it('leaves the browser to move between stops that are both inside', () => {
    expect(nextStop(stops, a, false, true)).toBeNull();
    expect(nextStop(stops, b, false, true)).toBeNull();
    expect(nextStop(stops, b, true, true)).toBeNull();
    expect(nextStop(stops, c, true, true)).toBeNull();
  });

  it('comes in from outside at the first stop, or at the last going back', () => {
    expect(nextStop(stops, stop('behind'), false, false)).toBe(a);
    expect(nextStop(stops, stop('behind'), true, false)).toBe(c);
    expect(nextStop(stops, null, false, false)).toBe(a);
  });

  it('stays on a dialog that has one stop', () => {
    expect(nextStop([a], a, false, true)).toBe(a);
    expect(nextStop([a], a, true, true)).toBe(a);
  });

  it('has nowhere to go in a dialog with no stop', () => {
    expect(nextStop([], null, false, false)).toBeNull();
  });
});

describe('every dialog drawn over the window', () => {
  const dir = fileURLToPath(new URL('../components', import.meta.url));
  const files = readdirSync(dir).filter((f) => f.endsWith('.tsx'));

  it('keeps the keyboard', () => {
    // A backdrop or a scrim is what says "what is behind is not in play".
    // Each one has a box, and each box keeps the keyboard.
    let found = 0;
    for (const f of files) {
      const text = readFileSync(join(dir, f), 'utf8');
      const over = (text.match(/className="cv-(modal-backdrop|help-scrim)"/g) ?? []).length;
      if (over === 0) continue;
      found += over;
      const kept = (text.match(/ref=\{keepKeyboardIn\}/g) ?? []).length;
      expect(kept, `${f}: ${over} drawn over the window, ${kept} keeping the keyboard`).toBe(over);
    }
    // The question, the change approval, the palette's and the start
    // screen's three, import, report, the two copies, About, the shortcut
    // list and the traceroute card.
    expect(found).toBeGreaterThanOrEqual(12);
  });
});
