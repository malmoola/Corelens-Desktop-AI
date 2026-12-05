import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * The linter runs in CI. Its rules (hooks called in order, no `any`, no
 * constant loops) are kept at error, and a rule switched off for a line says
 * why; none of that holds if nothing but a developer's own habit runs it.
 */
const root = fileURLToPath(new URL('../..', import.meta.url));
const read = (p: string) => readText(join(root, p));
const build = read('.github/workflows/build.yml');

/** A job's text, from its key to the next job. */
function job(name: string): string {
  const from = build.indexOf(`\n  ${name}:\n`);
  expect(from, name).toBeGreaterThan(-1);
  const next = build.slice(from + 1).search(/\n {2}[a-z][a-z-]*:\n/);
  return build.slice(from, next === -1 ? undefined : from + 1 + next);
}

describe('lint in CI', () => {
  it('the lint script fails on a warning as well as an error', () => {
    const pkg = JSON.parse(read('package.json')) as { scripts: Record<string, string> };
    expect(pkg.scripts.lint).toMatch(/^eslint src\b/);
    expect(pkg.scripts.lint).toMatch(/--max-warnings[ =]0\b/);
  });

  it('the test job runs the lint script after npm ci, on the Linux leg', () => {
    const test = job('test');
    const ci = test.indexOf('\n      - run: npm ci\n');
    expect(ci).toBeGreaterThan(-1);
    const step = test.match(/\n {6}- name: Lint\n((?: {8}.*\n)+)/);
    expect(step, 'a Lint step in the test job').not.toBeNull();
    expect(step![1]).toMatch(/^ {8}run: npm run lint$/m);
    expect(step![1]).toMatch(/^ {8}if: matrix\.os == 'ubuntu-latest'$/m);
    expect(test.indexOf(step![0])).toBeGreaterThan(ci);
  });
});
