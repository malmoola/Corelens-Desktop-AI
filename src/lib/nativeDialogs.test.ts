/**
 * The window asks its own questions.
 *
 * `window.confirm`, `window.prompt` and `window.alert` are the engine's, and
 * in the installed application they are not what they are in a browser. The
 * dialog plugin replaces `confirm` and `alert` with functions that return a
 * promise, so `if (!window.confirm(…)) return` never returns: what it
 * guarded went ahead with no question asked. `prompt` is drawn by WebView2
 * and not by WKWebView, where it answers null and nothing happens. Every
 * check that ran in a browser passed, because a browser's are the real ones.
 *
 * So a component asks through `lib/ask`, which is drawn by the window, and
 * this fails on the next native dialog in one.
 */
import { readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

import { describe, expect, it } from 'vitest';
import { readText } from './sourceText.fixture';

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.(ts|tsx)$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

describe('native dialogs', () => {
  it('are not used by the page', () => {
    const found: string[] = [];
    for (const file of sources(join(process.cwd(), 'src'))) {
      readText(file)
        .split('\n')
        .forEach((line, n) => {
          // What a comment says about them is not a use of them.
          if (/^\s*(\*|\/\*|\/\/)/.test(line)) return;
          const code = line.replace(/\/\/.*$/, '');
          if (/\bwindow\.(confirm|prompt|alert)\s*\(/.test(code) || /(^|[^.\w])(confirm|prompt|alert)\s*\(\s*t\(/.test(code)) {
            found.push(`${file.slice(process.cwd().length + 1)}:${n + 1}`);
          }
        });
    }
    expect(found).toEqual([]);
  });
});
