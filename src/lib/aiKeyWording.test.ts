import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';
import { en } from '../i18n/en';
import { KEYED_PROVIDERS, lacksKey, saysNoKey } from './aiChat';
import { readText } from './sourceText.fixture';

/**
 * A provider's key is taken by one button, and every sentence that sends a
 * person to it names it as the button itself does.
 *
 * The button reads "Paste key from the clipboard". The sentences around it
 * said "press Paste key" and "press Paste": near enough to be found on the
 * page that holds the button, and not on the others (the chat, a refused
 * test), where a person looks for a button of that name and finds none.
 * Some of those sentences are written in Rust, which cannot read the
 * catalogue, so this holds the two together.
 */
const button = en['aiSettings.pasteKey'];

/** Each "press Paste…" in `text`, with what follows it. */
function presses(text: string): string[] {
  return [...text.matchAll(/press Paste[^.":]*/g)].map((m) => m[0]);
}

describe('the button that takes an AI provider’s key is called by its name', () => {
  it('in the page’s own hints', () => {
    const hints = ['aiSettings.keyHint', 'aiSettings.snowflakeKeyHint', 'aiSettings.localKeyHint'] as const;
    for (const key of hints) {
      const said = presses(en[key]);
      expect(said.length, `${key} tells the person what to press`).toBeGreaterThan(0);
      for (const s of said) expect(s, key).toContain(`press ${button}`);
    }
  });

  it('in what Rust says when no key is kept or the clipboard is empty', () => {
    let found = 0;
    for (const file of ['mod.rs', 'keys.rs']) {
      const source = readText(fileURLToPath(new URL(`../../src-tauri/src/ai/${file}`, import.meta.url)));
      // Doc comments describe the code; only what a person is told counts.
      const told = source.split('\n').filter((l) => !l.trim().startsWith('//')).join('\n');
      for (const s of presses(told)) {
        found += 1;
        expect(s, file).toContain(`press ${button}`);
      }
    }
    expect(found, 'the sentences this test is about are still there').toBeGreaterThanOrEqual(4);
  });

  it('and in the chat, where the button is a screen away', () => {
    expect(en['aiChat.noKey']).toContain(button);
  });
});

describe('a question refused for want of a key', () => {
  // The sentences Rust refuses with, read from its source.
  const source = readText(fileURLToPath(new URL('../../src-tauri/src/ai/mod.rs', import.meta.url)));
  const refusals = [...source.matchAll(/ok_or\("(No [^"]+ is kept yet[^"]*)"\)/g)].map((m) => m[1]!);

  it('is known for what it is, for each provider that needs a key', () => {
    expect(refusals).toHaveLength(KEYED_PROVIDERS.length);
    for (const said of refusals) expect(saysNoKey(said), said).toBe(true);
  });

  it('and nothing else is taken for it', () => {
    expect(saysNoKey('The system keychain could not be read: locked')).toBe(false);
    expect(saysNoKey('No Snowflake account is set yet: type it in Settings → AI → AI providers → Snowflake Cortex.')).toBe(false);
    expect(saysNoKey('A question is still being answered; wait for it, or press Stop.')).toBe(false);
  });

  it('the settings say a key is missing only for a provider that needs one', () => {
    const keys = { anthropic: false, openai: true, snowflake: false, local: false };
    expect(lacksKey({ provider: 'anthropic', keys })).toBe(true);
    expect(lacksKey({ provider: 'openai', keys })).toBe(false);
    expect(lacksKey({ provider: 'snowflake', keys })).toBe(true);
    expect(lacksKey({ provider: 'local', keys })).toBe(false);
    expect(lacksKey({ provider: 'ollama', keys })).toBe(false);
  });

  it('nor where the keychain could not be read, and nothing is known', () => {
    expect(lacksKey({ provider: 'anthropic', keys: { openai: false } })).toBe(false);
  });
});
