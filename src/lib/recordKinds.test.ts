import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { en } from '../i18n/en';
import { recordKind } from './recordKinds';
import { readText } from './sourceText.fixture';

const RUST = fileURLToPath(new URL('../../src-tauri/src/', import.meta.url));

/** The kinds the backend names as constants in the files that write records. */
const NAMED: [string, RegExp][] = [
  ['device_ledger.rs', /^pub const \w+: &str = "([a-z_]+\.[a-z_]+)";/gm],
  ['advisories.rs', /^pub const \w+: &str = "(advisories\.[a-z_]+)";/gm],
  ['kept.rs', /^pub const \w+_KIND: &str = "([a-z_.]+)";/gm],
  ['mcp/ledger.rs', /^pub const \w+_KIND: &str = "([a-z_.]+)";/gm],
  ['mcp/ledger_sign.rs', /^pub const \w*KIND: &str = "([a-z_.]+)";/gm],
  ['mcp/ledger_file.rs', /^pub const RECORD_EXPORTED: &str = "([a-z_.]+)";/gm],
  ['mcp/forward.rs', /^pub const \w+_KIND: &str = "([a-z_.]+)";/gm],
  ['mcp/discovery.rs', /^pub const \w+: &str = "(discovery\.[a-z_]+)";/gm],
  ['mcp/diagram.rs', /^pub const \w+: &str = "(diagram\.[a-z_]+)";/gm],
  ['mcp/changes/wire.rs', /^pub const \w+: &str = "(change\.[a-z_]+)";/gm],
];

describe('the ledger’s record kinds', () => {
  it('has words for every kind the backend names', () => {
    const missing: string[] = [];
    let seen = 0;
    for (const [file, pattern] of NAMED) {
      const kinds = [...readText(RUST + file).matchAll(pattern)].map((m) => m[1]!);
      expect(kinds.length, file).toBeGreaterThan(0);
      for (const kind of kinds) {
        seen += 1;
        if (!(`audit.kind.${kind}` in en)) missing.push(`${file}: ${kind}`);
      }
    }
    expect(seen).toBeGreaterThan(30);
    expect(missing).toEqual([]);
  });

  it('says a kind in words, and one it does not know without its dots and underscores', () => {
    expect(recordKind('signing_key_destroyed')).toBe('Signing key destroyed');
    expect(recordKind('credential.used')).toBe('Saved login used');
    expect(recordKind('tool.call')).toBe('Assistant’s call');
    expect(recordKind('a_later.kind_of_record')).toBe('A later kind of record');
  });

  // Two kinds with one wording could not be told apart in the filter.
  it('gives no two kinds the same words', () => {
    const words = Object.entries(en).filter(([k]) => k.startsWith('audit.kind.')).map(([, v]) => String(v));
    expect(words.length).toBeGreaterThan(60);
    expect(new Set(words).size).toBe(words.length);
  });
});
