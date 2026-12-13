import { fileURLToPath } from 'url';
import { describe, expect, it } from 'vitest';

import { agreementFor, isThisComputer, sendsTo } from './aiConsent';
import type { AiProviderId } from './ipc';
import { readText } from './sourceText.fixture';

const settings = { openaiBaseUrl: 'https://api.openai.com/v1', ollamaBaseUrl: 'http://localhost:11434', snowflakeAccount: '' };

describe('where the question says a provider is', () => {
  it('names Anthropic and OpenAI by their names', () => {
    expect(sendsTo(settings, 'anthropic')).toBe('Anthropic');
    expect(sendsTo(settings, 'openai')).toBe('OpenAI');
  });

  it('names a compatible server by its address, since it is not OpenAI', () => {
    const where = sendsTo({ ...settings, openaiBaseUrl: 'https://lab.example.test/v1' }, 'openai');
    expect(where).toContain('https://lab.example.test/v1');
    expect(where).not.toBe('OpenAI');
    // An address that only looks like OpenAI's is not OpenAI's.
    expect(sendsTo({ ...settings, openaiBaseUrl: 'https://api.openai.com.example.test/v1' }, 'openai')).toContain('example.test');
  });

  it('says whether Ollama is this computer or another machine', () => {
    expect(sendsTo(settings, 'ollama')).toMatch(/on this computer/);
    expect(sendsTo({ ...settings, ollamaBaseUrl: 'http://127.0.0.1:11434' }, 'ollama')).toMatch(/on this computer/);
    const away = sendsTo({ ...settings, ollamaBaseUrl: 'http://192.0.2.10:11434' }, 'ollama');
    expect(away).toContain('http://192.0.2.10:11434');
    expect(away).toMatch(/another machine/);
  });

  it('names the Snowflake account once there is one', () => {
    expect(sendsTo(settings, 'snowflake')).toBe('Snowflake Cortex');
    expect(sendsTo({ ...settings, snowflakeAccount: ' myorg-myaccount ' }, 'snowflake')).toContain('myorg-myaccount');
  });
});

describe('what counts as this computer', () => {
  it('is its loopback names and addresses, and nothing that resembles them', () => {
    // The cases Rust's test reads too: a request to an address the page
    // calls this computer is the one Rust keeps from every proxy.
    const file = fileURLToPath(new URL('../../src-tauri/fixtures/this-computer-cases.json', import.meta.url));
    const { here, away } = JSON.parse(readText(file)) as { here: string[]; away: string[] };
    expect(here.length).toBeGreaterThanOrEqual(5);
    expect(away.length).toBeGreaterThanOrEqual(5);
    for (const address of here) expect(isThisComputer(address), address).toBe(true);
    for (const address of away) expect(isThisComputer(address), address).toBe(false);
  });
});

describe('what the page tells Rust its question named', () => {
  // The cases Rust's own test reads: what is sent here for a question has
  // to be the very text Rust keeps for the same settings.
  const file = fileURLToPath(new URL('../../src-tauri/fixtures/ai-agreement-cases.json', import.meta.url));
  const { cases } = JSON.parse(readText(file)) as {
    cases: { provider: AiProviderId; openaiBaseUrl: string; ollamaBaseUrl: string; localBaseUrl?: string; snowflakeAccount: string; kept: string }[];
  };

  it('is the provider and where its requests go, as Rust keeps it', () => {
    expect(cases.length).toBeGreaterThanOrEqual(8);
    for (const c of cases) expect(agreementFor(c, c.provider), JSON.stringify(c)).toBe(c.kept);
  });

  it('differs when the address differs, so an answer to an older question is told apart', () => {
    const here = { openaiBaseUrl: 'https://api.openai.com/v1', ollamaBaseUrl: 'http://localhost:11434', snowflakeAccount: '' };
    expect(agreementFor(here, 'ollama')).not.toBe(agreementFor({ ...here, ollamaBaseUrl: 'http://192.0.2.10:11434' }, 'ollama'));
    expect(agreementFor(here, 'openai')).not.toBe(agreementFor({ ...here, openaiBaseUrl: 'https://lab.example.test/v1' }, 'openai'));
    // Anthropic has one address: what the other providers are set to changes nothing.
    expect(agreementFor(here, 'anthropic')).toBe(agreementFor({ ...here, ollamaBaseUrl: 'http://192.0.2.10:11434' }, 'anthropic'));
  });
});
