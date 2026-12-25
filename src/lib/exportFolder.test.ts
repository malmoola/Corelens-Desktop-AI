/**
 * An export goes to the open project's export folder where one is chosen.
 * Eight places wrote theirs without naming it, so the save dialog came up
 * though the project had answered where its exports go. The folder is an
 * argument nobody may leave out, and the few that ask on purpose say null.
 */
import { readdirSync, statSync } from 'fs';
import { join, relative } from 'path';
import { fileURLToPath } from 'url';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';

import { fileStamp } from './exports';
import { readText } from './sourceText.fixture';

const root = fileURLToPath(new URL('..', import.meta.url));

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name) ? [path] : [];
  });
}

/** Every call of saveExport, with what it gives for the folder. */
function calls(): { file: string; folder: string | null }[] {
  const found: { file: string; folder: string | null }[] = [];
  for (const path of files(root)) {
    const text = readText(path);
    if (!text.includes('saveExport(')) continue;
    const source = ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true);
    const look = (n: ts.Node): void => {
      if (ts.isCallExpression(n) && n.expression.getText() === 'saveExport') {
        found.push({ file: relative(root, path).replace(/\\/g, '/'), folder: n.arguments[3]?.getText() ?? null });
      }
      ts.forEachChild(n, look);
    };
    look(source);
  }
  return found;
}

describe('the folder an export goes to', () => {
  it('is named by every export', () => {
    const all = calls();
    expect(all.length).toBeGreaterThan(30);
    expect(all.filter((c) => c.folder === null).map((c) => c.file)).toEqual([]);
  });

  it('is asked for only where no project is open', () => {
    expect([...new Set(calls().filter((c) => c.folder === 'null').map((c) => c.file))].sort())
      .toEqual(['components/ProjectScreen.tsx', 'components/Workspaces.tsx']);
  });

  it('never takes a record that can be cleared or trimmed over an earlier file of it', () => {
    // A conversation, the AI record, the ledger, the log of credential use:
    // in the folder nobody is asked before a file is replaced.
    for (const name of ['AiChat', 'AiSettings', 'AuditSettings', 'VaultSettings']) {
      const names = readText(join(root, 'components', `${name}.tsx`)).match(/`\$\{[^\n]*\.(?:jsonl|csv|md|json|\$\{format\})`/g) ?? [];
      expect(names.length, name).toBeGreaterThan(0);
      // The file of logins to carry over is asked for each time.
      expect(names.filter((n) => !n.includes('${fileStamp()}') && !n.includes('-logins.json')), name).toEqual([]);
    }
  });

  it('gives one of many files a name of its own', () => {
    expect(fileStamp(new Date(2026, 0, 2, 3, 4, 5))).toBe('2026-01-02-030405');
  });
});
