/**
 * Every dialog closes on Escape. A dialog drawn over the window marks the
 * button Escape presses with `data-escape` (see lib/keptKeyboard.ts), or
 * listens for Escape itself; a dialog with neither is the next one that a
 * person cannot leave with the key every other dialog answers to. This
 * fails on it.
 */
import { readdirSync, statSync } from 'fs';
import { join, relative } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { readText } from '../lib/sourceText.fixture';

const root = fileURLToPath(new URL('.', import.meta.url));

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return /\.tsx$/.test(name) ? [path] : [];
  });
}

/**
 * Dialogs that hear Escape themselves, each for a reason of its own, and
 * how many of their file's dialogs do.
 */
const OWN_ESCAPE: Record<string, { dialogs: number; why: string; heardIn?: string }> = {
  'CommandPalette.tsx': { dialogs: 1, why: 'its own field takes the keys' },
  'CrashBanner.tsx': { dialogs: 1, why: 'listens on the window' },
  'DiagnosticBundle.tsx': { dialogs: 1, why: 'listens on the window' },
  'Drawer.tsx': { dialogs: 1, why: 'a drawer beside the diagram, closed by its own keys' },
  'ImportDialog.tsx': { dialogs: 1, why: 'listens on the window' },
  'MigrateDialog.tsx': { dialogs: 1, why: 'listens on the window' },
  'NeighboursDialog.tsx': { dialogs: 1, why: 'listens on the window' },
  'PageNavigator.tsx': { dialogs: 1, why: 'its own list takes the keys' },
  'ReportDialog.tsx': { dialogs: 1, why: 'listens on the window' },
  'ScreenFrame.tsx': { dialogs: 1, why: 'a screen: Escape goes back to the diagram' },
  'ShortcutHelp.tsx': { dialogs: 1, why: 'closed by the diagram’s own Escape', heardIn: 'Canvas.tsx' },
  'Welcome.tsx': { dialogs: 1, why: 'Escape is Skip' },
};

/**
 * Dialogs Escape does not close, on purpose: a question with two answers
 * and no third, where Escape choosing one of them would be a guess.
 */
const NO_ESCAPE: Record<string, { dialogs: number; why: string }> = {
  'DiscoveryApproval.tsx': { dialogs: 1, why: 'a proposal that waits for a decision: see the rule below' },
  'Investigations.tsx': { dialogs: 1, why: 'a proposal that waits for a decision: see the rule below' },
  'MerakiLiveApproval.tsx': { dialogs: 1, why: 'a proposal that waits for a decision: see the rule below' },
};

/** A button's opening tag, arrows in its handlers included. */
const BUTTON = /<button\b(?:=>|[^>])*>/g;

describe('every dialog closes on Escape', () => {
  it('marks the button Escape presses, or hears Escape itself', () => {
    const missing: string[] = [];
    for (const path of files(root)) {
      if (path.endsWith('.test.tsx')) continue;
      const name = relative(root, path);
      const text = readText(path);
      const dialogs = (text.match(/role="dialog"/g) ?? []).length;
      if (dialogs === 0) continue;
      const marked = (text.match(/\bdata-escape\b/g) ?? []).length;
      const own = OWN_ESCAPE[name];
      const none = NO_ESCAPE[name];
      if (own && !/'Escape'/.test(own.heardIn ? readText(join(root, own.heardIn)) : text)) missing.push(`${name}: listed as hearing Escape itself, and does not`);
      const covered = marked + (own?.dialogs ?? 0) + (none?.dialogs ?? 0);
      if (covered < dialogs) missing.push(`${name}: ${dialogs} dialog(s), ${covered} with a way out on Escape`);
    }
    expect(missing).toEqual([]);
  });

  /**
   * A proposal that somebody else raised (a change, a discovery, an
   * investigation, a Meraki live tool) opens its dialog by itself, over whatever was being
   * done: a terminal with an editor open in it, a field being typed in.
   * Escape pressed there was meant for that, and the dialog on top hears
   * it first. So the button Escape presses never decides a proposal: a
   * denial is recorded, and would be of something nobody had read.
   */
  it('never presses a button that decides a proposal', () => {
    const deciding: string[] = [];
    for (const path of files(root)) {
      if (path.endsWith('.test.tsx')) continue;
      for (const tag of readText(path).match(BUTTON) ?? []) {
        if (/\bdata-escape\b/.test(tag) && /\bdecide\(/.test(tag)) deciding.push(`${relative(root, path)}: ${(/data-action="([^"]+)"/.exec(tag) ?? [])[1] ?? tag}`);
      }
    }
    expect(deciding).toEqual([]);
  });

  /** The same, for a dialog that would listen for the key by itself. */
  it('is not heard by a dialog that decides a proposal', () => {
    const hearing: string[] = [];
    for (const path of files(root)) {
      if (path.endsWith('.test.tsx')) continue;
      const text = readText(path);
      if (/role="dialog"/.test(text) && /\bconst decide = /.test(text) && /\.key [!=]== 'Escape'/.test(text)) hearing.push(relative(root, path));
    }
    expect(hearing).toEqual([]);
  });
});
