/**
 * The hand-run pictures of the layouts write into a folder outside the
 * repository unless told otherwise, so they cannot be swept into a commit;
 * and the script presses the four layouts the list offers, by the names
 * the list gives them.
 */
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

const script = readText(new URL('../../e2e/layoutshots.mjs', import.meta.url));
const toolbar = readText(new URL('../components/CanvasToolbar.tsx', import.meta.url));
const canvas = readText(new URL('../components/Canvas.tsx', import.meta.url));

describe('e2e/layoutshots.mjs', () => {
  it('writes into the system temporary folder by default', () => {
    const out = /const OUT = (.+);/.exec(script)?.[1] ?? '';
    expect(out).toMatch(/^process\.env\.OUT \?\? join\(tmpdir\(\), /);
    expect(script).toMatch(/import \{ tmpdir \} from "node:os";/);
  });

  it('presses the layouts the list offers, in the list’s order', () => {
    const pressed = [...script.matchAll(/region: "(layout-[a-z]+)"/g)].map((m) => m[1]);
    const offered = [...toolbar.matchAll(/data-region="(layout-[a-z]+)"/g)].map((m) => m[1]).filter((r) => r !== 'layout-menu');
    expect(pressed).toEqual(['layout-layers', 'layout-radial', 'layout-force', 'layout-tidy']);
    expect(offered).toEqual(pressed);
    // Tidy stands apart from the three that rearrange, under a line.
    expect(toolbar.indexOf('cv-menu-sep')).toBeGreaterThan(toolbar.indexOf('data-region="layout-force"'));
    expect(toolbar.indexOf('cv-menu-sep')).toBeLessThan(toolbar.indexOf('data-region="layout-tidy"'));
  });

  it('the command palette arranges by layer, and offers no layout that is gone', () => {
    expect(canvas).toMatch(/id: 'arrange',/);
    for (const gone of ['arrange-elk', 'elk-stop', 'layout-elk', 'layout-orthogonal']) {
      expect(canvas.includes(gone), gone).toBe(false);
      expect(toolbar.includes(gone), gone).toBe(false);
    }
  });
});
