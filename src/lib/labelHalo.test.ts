import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * The halo behind the canvas's text is one outline, not a stack of shadows.
 *
 * Every shadow on a piece of text is another pass over it each time
 * anything near it is painted, and a page holds a name, an address and two
 * port labels for every device and link. Six shadows a text were most of a
 * frame. This reads the stylesheets and fails when a text of the canvas is
 * given a halo of several shadows that the outline does not replace.
 */
const strip = (file: string) => readText(fileURLToPath(new URL(file, import.meta.url))).replace(/\/\*[\s\S]*?\*\//g, '');
const sheets = { main: strip('../styles.css'), blueprint: strip('../themes/blueprint-classic.css') };

interface Rule { selectors: string[]; body: string; outlined: boolean }

/** Every rule of a sheet, with whether it sits in the block used where the
 *  engine paints an outline under the letters. */
function rules(css: string): Rule[] {
  const out: Rule[] = [];
  const blocks: { from: number; to: number }[] = [];
  const open = /@supports\s*\(paint-order:\s*stroke fill\)[^{]*\{/g;
  for (let m = open.exec(css); m; m = open.exec(css)) {
    let depth = 1;
    let i = open.lastIndex;
    for (; i < css.length && depth > 0; i++) depth += css[i] === '{' ? 1 : css[i] === '}' ? -1 : 0;
    blocks.push({ from: m.index, to: i });
  }
  const re = /([^{}]+)\{([^{}]*)\}/g;
  for (let m = re.exec(css); m; m = re.exec(css)) {
    const selector = m[1]!.trim().replace(/\s+/g, ' ');
    if (selector.startsWith('@')) continue;
    out.push({
      selectors: selector.split(',').map((s) => s.trim()),
      body: m[2]!,
      outlined: blocks.some((b) => m!.index > b.from && m!.index < b.to),
    });
  }
  return out;
}

/** How many shadows a rule's `text-shadow` lists. */
function shadows(body: string): number {
  const m = /text-shadow:\s*([^;]+);/.exec(body);
  if (!m || m[1]!.trim() === 'none') return 0;
  return m[1]!.split(/,(?![^(]*\))/).length;
}

describe('the halo behind canvas text', () => {
  for (const [name, css] of Object.entries(sheets)) {
    const all = rules(css);
    const stacked = all.filter((r) => !r.outlined && shadows(r.body) > 1);

    it(`${name}: finds the haloed texts at all`, () => {
      expect(stacked.length).toBeGreaterThan(0);
    });

    it(`${name}: every text haloed with several shadows is given one outline instead`, () => {
      const missing: string[] = [];
      for (const r of stacked) {
        for (const selector of r.selectors) {
          const over = all.find((o) => o.outlined && o.selectors.includes(selector) && /text-shadow:\s*none/.test(o.body));
          if (!over) missing.push(selector);
        }
      }
      expect(missing).toEqual([]);
    });

    it(`${name}: the outline is painted under the letters, in a colour of the ground`, () => {
      const outlined = all.filter((r) => r.outlined && /text-shadow:\s*none/.test(r.body));
      expect(outlined.length).toBeGreaterThan(0);
      for (const r of outlined) {
        expect(r.body, r.selectors.join(', ')).toMatch(/-webkit-text-stroke:\s*\d+px var\(--(label-halo|desk|bp-canvas)\)/);
      }
    });
  }

  it('the outline is ordered under the fill wherever it is drawn', () => {
    const outlined = rules(sheets.main).filter((r) => r.outlined && /-webkit-text-stroke:\s*[1-9]/.test(r.body));
    expect(outlined.length).toBeGreaterThan(0);
    for (const r of outlined) expect(r.body, r.selectors.join(', ')).toMatch(/paint-order:\s*stroke fill/);
  });

  it('is used only where the engine is known to order an outline of HTML text', () => {
    // `paint-order` alone is also true of engines that order it only in SVG.
    for (const css of Object.values(sheets)) {
      const tests = css.match(/@supports[^{]*\{/g) ?? [];
      for (const t of tests.filter((x) => x.includes('paint-order'))) {
        expect(t).toMatch(/light-dark\(/);
        expect(t).toMatch(/-apple-system-body/);
      }
    }
  });
});
