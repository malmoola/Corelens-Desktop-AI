import { describe, expect, it } from 'vitest';

import { readText } from './sourceText.fixture';
import { fileURLToPath } from 'url';
import { vaultWaitingFor } from './vaultPassphrase';

// Obviously not a passphrase anybody uses.
const LONG = 'fixture fixture';

describe('why a vault cannot be made or opened yet', () => {
  const make = (passphrase: string, again = '') => vaultWaitingFor({ exists: false, minimum: 12, passphrase, again });

  it('says what is missing, one thing at a time', () => {
    expect(make('')).toBe('Type the vault passphrase.');
    expect(make('abcde')).toMatch(/^7 more characters .* at least 12\.$/);
    expect(make('abcdefghijk')).toMatch(/^1 more character /);
    expect(make(LONG)).toBe('Type the passphrase again to confirm it.');
    expect(make(LONG, 'fixture')).toBe('The two passphrases do not match.');
    expect(make(LONG, LONG)).toBeNull();
  });

  it('asks no more than a passphrase of a vault there is', () => {
    expect(vaultWaitingFor({ exists: true, minimum: 12, passphrase: 'abc', again: '' })).toBeNull();
  });

  it('is what both forms that make a vault say', () => {
    for (const file of ['VaultGate', 'VaultSettings']) {
      expect(readText(fileURLToPath(new URL(`../components/${file}.tsx`, import.meta.url))), file).toContain('vaultWaitingFor(');
    }
  });
});
