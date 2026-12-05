/**
 * The hand-run pictures of the layered (ELK) layout write into a folder
 * outside the repository unless told otherwise, so they cannot be swept
 * into a commit.
 */
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

const script = readText(new URL('../../e2e/elkshots.mjs', import.meta.url));

describe('e2e/elkshots.mjs', () => {
  it('writes into the system temporary folder by default', () => {
    const out = /const OUT = (.+);/.exec(script)?.[1] ?? '';
    expect(out).toMatch(/^process\.env\.OUT \?\? join\(tmpdir\(\), /);
    expect(script).toMatch(/import \{ tmpdir \} from "node:os";/);
  });
});
