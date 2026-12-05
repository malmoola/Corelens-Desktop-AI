/**
 * Tests that read the project's own files, to scan source, workflows,
 * changelogs or fixtures, read them through one function that gives LF
 * line ends, so that a match on `\n` means the same on a checkout that
 * wrote CR LF. Bytes read without an encoding are left as they are.
 */
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

const root = new URL('../', import.meta.url);

/** Whether a source calls readFileSync with an encoding, so gets a string. */
function readsText(source: string): boolean {
  for (let at = source.indexOf('readFileSync('); at >= 0; at = source.indexOf('readFileSync(', at + 1)) {
    let depth = 0;
    let end = at + 'readFileSync'.length;
    for (; end < source.length; end++) {
      if (source[end] === '(') depth++;
      else if (source[end] === ')' && --depth === 0) break;
    }
    if (/['"]utf-?8['"]|encoding/.test(source.slice(at, end))) return true;
  }
  return false;
}

describe('reading the project text in tests', () => {
  it('gives LF line ends for a file written with CR LF', () => {
    const file = join(mkdtempSync(join(tmpdir(), 'source-text-')), 'build.yml');
    writeFileSync(file, 'on:\r\n  workflow_dispatch:\r\njobs:\r\n  mac:\r\n    timeout-minutes: 60\r\n\r\nnext\r\n');
    const text = readText(file);
    expect(text).not.toContain('\r');
    expect(text).toMatch(/on:\s*\n\s*workflow_dispatch:/);
    expect(text).toMatch(/timeout-minutes: 60\n/);
    expect(text.indexOf('\n\n')).toBeGreaterThan(0);
  });

  it('is how every test reads text', () => {
    const tests = readdirSync(root, { recursive: true, encoding: 'utf8' })
      .map((f) => f.replaceAll('\\', '/'))
      .filter((f) => /\.test\.tsx?$/.test(f) && f !== 'lib/sourceText.test.ts');
    expect(tests.length).toBeGreaterThan(20);
    const raw = tests.filter((f) => readsText(readFileSync(new URL(f, root), 'utf8')));
    expect(raw, 'these read text without the LF line ends readText gives').toEqual([]);
  });
});
