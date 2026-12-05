import { describe, expect, it } from 'vitest';

import { chatReady, readAiSettings } from './aiSettings';
import type { AiSettingsDto } from './ipc';

const full = {
  chatEnabled: false,
  provider: 'anthropic',
  models: { anthropic: 'model-a', openai: 'model-b', ollama: 'model-c' },
  openaiBaseUrl: 'https://api.example.test/v1',
  openaiStyle: 'responses',
  ollamaBaseUrl: 'http://localhost:11434',
  maxToolCalls: 15,
  toolOutputChars: 12000,
  chatRetentionDays: 90,
  auditRetentionDays: 90,
  proposalTimeoutMinutes: 10,
  keys: { anthropic: false },
};

describe('readAiSettings', () => {
  it('passes a complete reply through unchanged', () => {
    expect(readAiSettings(full)).toEqual(full);
  });

  it('turns a reply without models or keys into an error the block can show, not a crash of Settings', () => {
    for (const bad of [[], {}, { ...full, models: undefined }, { ...full, keys: null }, { ...full, provider: 'other' }, 'x', 7]) {
      expect(() => readAiSettings(bad)).toThrow(/AI settings/);
    }
  });

  it('reads Snowflake Cortex as the chosen provider', () => {
    const sf = { ...full, provider: 'snowflake', models: { ...full.models, snowflake: 'claude-sonnet-5-5' }, snowflakeAccount: 'myorg-myaccount' };
    expect(readAiSettings(sf)).toEqual(sf);
  });

  it('leaves the browser preview, which has no backend, as no settings', () => {
    expect(readAiSettings(null)).toBeNull();
  });
});

describe('chatReady', () => {
  const ready = { ...full, chatEnabled: true, provider: 'ollama', agreed: true } as AiSettingsDto;

  it('is ready with the chat on, a provider that can answer and the person agreed', () => {
    expect(chatReady(ready)).toBe(true);
    expect(chatReady({ ...ready, provider: 'anthropic', keys: { anthropic: true } })).toBe(true);
  });

  it('is not ready with the chat off, without an agreement, or with a provider that has no key', () => {
    expect(chatReady(null)).toBe(false);
    expect(chatReady({ ...ready, chatEnabled: false })).toBe(false);
    expect(chatReady({ ...ready, agreed: false })).toBe(false);
    expect(chatReady({ ...ready, agreed: undefined })).toBe(false);
    expect(chatReady({ ...ready, provider: 'anthropic', keys: { anthropic: false } })).toBe(false);
  });

  it('is never ready for a remote provider, or an Ollama elsewhere, while local only is on', () => {
    expect(chatReady({ ...ready, localOnly: true })).toBe(true);
    expect(chatReady({ ...ready, localOnly: true, provider: 'anthropic', keys: { anthropic: true } })).toBe(false);
    expect(chatReady({ ...ready, localOnly: true, provider: 'openai', keys: { openai: true } })).toBe(false);
    expect(chatReady({ ...ready, localOnly: true, ollamaBaseUrl: 'http://192.0.2.7:11434' })).toBe(false);
    expect(chatReady({ ...ready, localOnly: true, ollamaBaseUrl: 'http://127.0.0.1:11434' })).toBe(true);
    expect(chatReady({ ...ready, localOnly: true, ollamaBaseUrl: 'http://[::1]:11434' })).toBe(true);
  });
});
