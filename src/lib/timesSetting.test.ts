/**
 * Every time the window shows is written the way the Times setting says.
 *
 * Settings → Display → Times offers four ways to write a timestamp, and
 * `timeFormat.ts` is the one formatter that honours the choice. A component
 * that formats a date itself shows the machine's locale instead, whatever
 * was chosen; some thirty places did. This fails on the next one. A time
 * goes through `formatTime`, `formatClock` or `formatDay` (in a component,
 * `useTimes()`), and a file that must keep one fixed form writes ISO 8601
 * and says why beside it.
 */
import { readdirSync, statSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { readText } from './sourceText.fixture';

const root = fileURLToPath(new URL('..', import.meta.url));

/** A date formatted by the machine's locale: the date-only and time-only
 *  calls, which only a date has, and the general one on a date just made. */
const BY_LOCALE = /\.toLocale(?:Date|Time)String\(|new Date\([^()]*\)\.toLocaleString\(/;

/** Fixed on purpose, and saying so where it is: the date in the name a new
 *  map is given, which the project keeps. */
const FIXED = new Set(['lib/startScreen.ts']);

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

describe('the Times setting', () => {
  it('is the only way a time is written for a person to read', () => {
    const offenders: string[] = [];
    let read = 0;
    for (const path of sources(root)) {
      const file = path.slice(root.length).replace(/\\/g, '/');
      if (FIXED.has(file)) continue;
      read += 1;
      // Code only: a comment may name the call it warns against.
      const code = readText(path).replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
      for (const [i, line] of code.split('\n').entries()) {
        if (BY_LOCALE.test(line)) offenders.push(`${file}:${i + 1}`);
      }
    }
    expect(read).toBeGreaterThan(300);
    expect(offenders, 'write it with formatTime, formatClock or formatDay (useTimes() in a component)').toEqual([]);
  });

  it('still finds the calls it is there to stop', () => {
    expect(BY_LOCALE.test('{new Date(r.startedMs).toLocaleString()}')).toBe(true);
    expect(BY_LOCALE.test('const at = new Date(ms).toLocaleTimeString(undefined, { hour: "2-digit" });')).toBe(true);
    expect(BY_LOCALE.test('when.toLocaleDateString()')).toBe(true);
    // A number written with its thousands separators is not a time.
    expect(BY_LOCALE.test('{r.info.hosts.toLocaleString()} addresses')).toBe(false);
    expect(BY_LOCALE.test('formatTime(ms, timeFormat)')).toBe(false);
  });
});
