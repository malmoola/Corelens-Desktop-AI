import { describe, expect, it } from 'vitest';

import { isThisComputer, sendsTo } from './aiConsent';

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
    for (const here of ['http://localhost:11434', 'http://LOCALHOST', 'http://127.0.0.1:11434', 'http://127.1.2.3', 'http://[::1]:11434']) {
      expect(isThisComputer(here), here).toBe(true);
    }
    for (const away of ['http://192.0.2.10:11434', 'http://localhost.example.test', 'http://127.0.0.1.example.test', 'not an address', '']) {
      expect(isThisComputer(away), away).toBe(false);
    }
  });
});
