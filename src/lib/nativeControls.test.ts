import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

/**
 * The controls the browser draws itself.
 *
 * Some parts of a form are not ours to paint: the scrollbars, a number field's
 * spinners, and the reveal button inside a password field — which WebView2
 * draws as `::-ms-reveal` and which no rule of ours can reach, because we do
 * not draw it.
 *
 * A page that declares no colour scheme is assumed to be light, so the engine
 * drew all of them for a light page. On this app's dark chrome the reveal eye
 * came out dark on dark and was reported as invisible, in every password field
 * at once. `color-scheme: dark` on `:root` is the whole fix and it is one
 * line, which is exactly the kind of line that gets deleted by accident.
 */
const css = readText(fileURLToPath(new URL('../styles.css', import.meta.url)))
  // The word appears in the prose explaining it, above the rule itself.
  .replace(/\/\*[\s\S]*?\*\//g, '');

/** The body of the first rule whose selector matches. */
function ruleBody(selector: string): string | null {
  const re = /([^{}]+)\{([^{}]*)\}/g;
  for (let m = re.exec(css); m; m = re.exec(css)) {
    if (m[1]!.trim().replace(/\s+/g, ' ') === selector) return m[2]!;
  }
  return null;
}

describe('what the browser draws for us follows the chrome', () => {
  it('declares a colour scheme at all, so nothing is drawn for a light page', () => {
    const root = ruleBody(':root');
    expect(root, ':root should exist').toBeTruthy();
    expect(root).toContain('color-scheme');
  });

  it('and the scheme is dark, because the chrome is dark always', () => {
    expect(ruleBody(':root')).toMatch(/color-scheme:\s*dark/);
  });

  it('paper goes back to light, because a printed page is white', () => {
    // The ground toggle moves the canvas, not the chrome — but print is not
    // the chrome, it is paper, and paper is light whatever the screen is.
    expect(css).toMatch(/color-scheme:\s*light/);
  });

  it('gives the reveal button a colour of ours as well', () => {
    // Belt and braces: the colour scheme is what fixes it, this makes sure a
    // future engine that ignores the scheme still gets a legible glyph.
    expect(css).toContain('::-ms-reveal');
  });

  it('keeps a dropdown\u2019s chosen text inside the dropdown', () => {
    // A dropdown drawn by us (`appearance: none`) whose chosen option is
    // longer than the control is wide: WebKitGTK counts the text past the
    // control's edge as the overflow of whatever holds the control, so the
    // panel around it scrolled sideways by the length of the option (640
    // pixels of form in a panel of 492). Chromium does not, which is why no
    // browser check sees it.
    const select = ruleBody('select.cv-input');
    expect(select, 'select.cv-input should exist').toBeTruthy();
    expect(select).toMatch(/overflow:\s*hidden/);
    expect(select).toMatch(/text-overflow:\s*ellipsis/);
  });

  it('draws a tick box and a round choice itself, dark where they are not chosen', () => {
    // WebKitGTK draws an empty one as a solid white square or disc whatever
    // the scheme. A tint of the engine's control (`accent-color`) reaches only
    // the chosen ones.
    const both = ruleBody('input[type="checkbox"], input[type="radio"]');
    expect(both, 'the rule for both should exist').toBeTruthy();
    expect(both).toMatch(/appearance:\s*none/);
    expect(both).toMatch(/background:\s*var\(--bg-raised\)/);
    expect(both).toMatch(/border:\s*1px solid var\(--edge-strong\)/);
    for (const chosen of ['input[type="checkbox"]:checked', 'input[type="checkbox"]:indeterminate', 'input[type="radio"]:checked']) expect(css, chosen).toContain(`${chosen}::before`);
  });

  it('draws its own eye as a control rather than as faint text', () => {
    // `--text-faint` is for text that is deliberately receding. A button is
    // not that, and this one was invisible for exactly that reason.
    const eye = ruleBody('.cv-eye');
    expect(eye, '.cv-eye should exist').toBeTruthy();
    expect(eye).not.toContain('var(--text-faint)');
  });

  // `scrollbar-width` hides a scrollbar in the engines that know it. WebKit
  // learned it in Safari 18.2; before that the same wish is said with
  // `::-webkit-scrollbar`, and a rule with only the first drew a scrollbar
  // across a row made 32 px tall on the understanding that there was none.
  it('hides a scrollbar both ways wherever it hides one', () => {
    const flat = css.replace(/\/\*[\s\S]*?\*\//g, '');
    const hidden = [...flat.matchAll(/([^{}]+)\{[^{}]*scrollbar-width:\s*none[^{}]*\}/g)]
      .flatMap((m) => m[1]!.split(',').map((sel) => sel.trim().replace(/\s+/g, ' ')))
      .filter(Boolean);
    expect(hidden.length).toBeGreaterThan(0);
    const squashed = flat.replace(/\s+/g, ' ');
    const missing = hidden.filter((sel) => !new RegExp(`${sel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}::-webkit-scrollbar \\{[^}]*display: none`).test(squashed));
    expect(missing).toEqual([]);
  });
});
