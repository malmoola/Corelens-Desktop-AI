/**
 * What may be selected as text is said twice, once with WebKit's prefix.
 *
 * WebKit, which draws the application's window on a Mac and on Linux, does
 * not know `user-select` without it: a rule that has only the plain name
 * does nothing there. The line numbers of a comparison went along with the
 * configuration copied from it.
 */
import { describe, expect, it } from 'vitest';

import { readText } from './sourceText.fixture';

const css = readText(new URL('../styles.css', import.meta.url)).replace(/\/\*[\s\S]*?\*\//g, '');

describe('user-select in the stylesheet', () => {
  it('is never without its WebKit name, with the same value', () => {
    const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter((m) => /(?:^|[;\s])user-select:/.test(m[2]!));
    expect(rules.length).toBeGreaterThan(5);
    const value = (body: string, name: string) => new RegExp(`(?:^|[;\\s])${name}:\\s*([a-z]+)`).exec(body)?.[1] ?? null;
    expect(rules.filter((m) => value(m[2]!, 'user-select') !== value(m[2]!, '-webkit-user-select')).map((m) => m[1]!.trim())).toEqual([]);
  });
});
