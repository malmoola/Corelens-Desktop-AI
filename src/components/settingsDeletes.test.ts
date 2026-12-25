/**
 * Every action in Settings that takes away something a person made or
 * saved (chats, the AI's activity record, a key, a login, a connection, a
 * kept copy, the vault) asks first, in the window's own question
 * (lib/ask.ts), so that each asks the same way: what goes, a button that
 * keeps it in front, and one that goes ahead. One click on Clear all chats
 * used to delete every project's conversations with no question asked.
 *
 * The rule read from the source: the handler that sends such a command
 * awaits `confirmInApp` before it.
 */
import { existsSync, readdirSync } from 'fs';
import { join } from 'path';
import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { readText } from '../lib/sourceText.fixture';

const root = fileURLToPath(new URL('.', import.meta.url));

/** The components the Settings pages are made of: what `SettingsView`
 *  draws, whatever the file is called. A device's own login is one, and
 *  its file's name does not say Settings. */
const DRAWN = [...readText(join(root, 'SettingsView.tsx')).matchAll(/from '\.\/(\w+)'/g)]
  .map((m) => `${m[1]}.tsx`)
  .filter((name) => existsSync(join(root, name)));

/** The files Settings is drawn from. */
const SETTINGS = [...new Set([...readdirSync(root).filter((name) => /^(\w*Settings\w*|SettingsView)\.tsx$/.test(name)), ...DRAWN])].sort();

/** Commands that take something away. */
const TAKES_AWAY = /(Delete|Clear|Forget|Discard)|^(delete|clear|forget|discard)/;

/** Ones that are not a person's work to lose, and why. */
const NOT_ASKED: Record<string, string> = {
  forgetVaultKey: 'a tick box that stops remembering the passphrase on this computer; the vault and its logins stay',
};

/** The line where the handler around `at` starts. */
function handlerStart(lines: string[], at: number): number {
  for (let i = at; i >= 0 && i > at - 30; i--) {
    if (/^\s*(const \w+ = (useCallback\()?(async )?\(|(async )?function \w+)/.test(lines[i] ?? '')) return i;
  }
  return -1;
}

/** The commands a file sends that take something away without its handler
 *  having asked first. A call may be written over two lines, `ipc` on one
 *  and the command on the next. */
function unaskedIn(name: string, text: string): string[] {
  const unasked: string[] = [];
  const lines = text.split('\n');
  for (const m of text.matchAll(/\bipc\s*\.\s*(\w+)\(/g)) {
    const command = m[1] ?? '';
    if (!TAKES_AWAY.test(command) || command in NOT_ASKED) continue;
    const at = text.slice(0, m.index).split('\n').length - 1;
    const start = handlerStart(lines, at);
    const before = start < 0 ? '' : `${lines.slice(start, at).join('\n')}\n${text.slice(text.lastIndexOf('\n', m.index) + 1, m.index)}`;
    if (!/await confirmInApp\(/.test(before)) unasked.push(`${name}:${at + 1} ${command}`);
  }
  return unasked;
}

describe('Settings asks before it deletes', () => {
  it('finds the files', () => {
    expect(SETTINGS).toContain('AiSettings.tsx');
    expect(SETTINGS).toContain('VaultSettings.tsx');
    expect(SETTINGS).toContain('CredentialOverride.tsx');
    expect(SETTINGS.length).toBeGreaterThan(8);
  });

  it('reads a call written over two lines, and one that asked first', () => {
    const two = ['  const clear = () => {', '    void ipc', '      .deleteCredential(id)', '      .then(done);', '  };'].join('\n');
    expect(unaskedIn('Example.tsx', two)).toEqual(['Example.tsx:2 deleteCredential']);
    const asked = ['  const clear = async () => {', '    if (!(await confirmInApp(q, words))) return;', '    await ipc', '      .deleteCredential(id);', '  };'].join('\n');
    expect(unaskedIn('Example.tsx', asked)).toEqual([]);
  });

  it('every command that takes something away is sent from a handler that asked first', () => {
    expect(SETTINGS.flatMap((name) => unaskedIn(name, readText(join(root, name))))).toEqual([]);
  });
});
