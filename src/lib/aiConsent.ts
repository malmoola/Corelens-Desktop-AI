/**
 * Asking before a question goes to an AI provider.
 *
 * Turning the chat on, choosing another provider while it is on, and the
 * first question after either the provider or its address changed all ask
 * the same question, in the window's own dialog: where the questions will
 * go and what a question carries. The page tells Rust what its question
 * named (`agreementFor`); Rust keeps that only while it is still what is
 * chosen, and refuses to send to anything else, so an address saved while
 * the question was open, or a setting changed some other way, sends
 * nothing.
 * Turning on assistants asks once, in its own words: there it is the
 * assistant, not Corelens, that passes things on.
 *
 * What is not asked about: Test connection and Refresh models, which a
 * person presses and which carry the provider's key to its address and
 * nothing of the project or the conversation.
 */
import { t } from '../i18n';
import { confirmInApp } from './ask';
import type { AiProviderId, AiSettingsDto } from './ipc';

/** Whether an address is this computer's own. */
export function isThisComputer(address: string): boolean {
  try {
    const host = new URL(address).hostname.toLowerCase();
    return host === 'localhost' || host === '[::1]' || host === '::1' || /^127(\.\d{1,3}){3}$/.test(host);
  } catch {
    return false;
  }
}

/** Where a provider's questions go, in the words the question uses. */
export function sendsTo(settings: Pick<AiSettingsDto, 'openaiBaseUrl' | 'ollamaBaseUrl' | 'localBaseUrl' | 'snowflakeAccount'>, provider: AiProviderId): string {
  switch (provider) {
    case 'anthropic':
      return t('aiAgree.anthropic');
    case 'openai': {
      let own: boolean;
      try {
        own = new URL(settings.openaiBaseUrl).hostname.toLowerCase() === 'api.openai.com';
      } catch {
        own = false;
      }
      return own ? t('aiAgree.openai') : t('aiAgree.openaiAt', { address: settings.openaiBaseUrl });
    }
    case 'ollama':
      return isThisComputer(settings.ollamaBaseUrl)
        ? t('aiAgree.ollamaHere', { address: settings.ollamaBaseUrl })
        : t('aiAgree.ollamaAt', { address: settings.ollamaBaseUrl });
    case 'local': {
      const address = settings.localBaseUrl ?? '';
      return isThisComputer(address) ? t('aiAgree.localHere', { address }) : t('aiAgree.localAt', { address });
    }
    case 'snowflake': {
      const account = (settings.snowflakeAccount ?? '').trim();
      return account ? t('aiAgree.snowflake', { account }) : t('aiAgree.snowflakeUnset');
    }
  }
}

/**
 * What an agreement is kept as: the provider and where its requests go, in
 * the very text Rust keeps (`ai::agreement`). Written from the settings the
 * question was drawn from, so Rust can tell an answer to a question that no
 * longer names what is chosen. `src-tauri/fixtures/ai-agreement-cases.json`
 * holds the two to each other.
 */
export function agreementFor(settings: Pick<AiSettingsDto, 'openaiBaseUrl' | 'ollamaBaseUrl' | 'localBaseUrl' | 'snowflakeAccount'>, provider: AiProviderId): string {
  switch (provider) {
    case 'openai':
      return `openai ${settings.openaiBaseUrl}`;
    case 'ollama':
      return `ollama ${settings.ollamaBaseUrl}`;
    case 'local':
      return `local ${settings.localBaseUrl ?? ''}`;
    case 'snowflake':
      return `snowflake ${(settings.snowflakeAccount ?? '').trim()}`;
    case 'anthropic':
      return provider;
  }
}

/** The question itself. Resolves true only when the person agreed. */
export function agreeToSend(settings: AiSettingsDto, provider: AiProviderId, yes: string): Promise<boolean> {
  return confirmInApp(t('aiAgree.chat', { where: sendsTo(settings, provider) }), { yes, no: t('aiAgree.no') });
}

/** The question before assistants on this computer may use Corelens. */
export function agreeToAssistants(): Promise<boolean> {
  return confirmInApp(t('aiAgree.assistants'), { yes: t('aiAgree.assistantsYes'), no: t('aiAgree.no') });
}
