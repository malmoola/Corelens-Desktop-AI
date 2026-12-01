/**
 * Asking before anything goes to an AI provider.
 *
 * Turning the chat on, choosing another provider while it is on, and the
 * first question after either the provider or its address changed all ask
 * the same question, in the window's own dialog: where the questions will
 * go and what a question carries. Rust keeps what was agreed and refuses to
 * send to anything else, so a setting changed some other way sends nothing.
 * Turning on assistants asks once, in its own words: there it is the
 * assistant, not Corelens, that passes things on.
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
export function sendsTo(settings: Pick<AiSettingsDto, 'openaiBaseUrl' | 'ollamaBaseUrl' | 'snowflakeAccount'>, provider: AiProviderId): string {
  switch (provider) {
    case 'anthropic':
      return t('aiAgree.anthropic');
    case 'openai': {
      let own = false;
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
    case 'snowflake': {
      const account = (settings.snowflakeAccount ?? '').trim();
      return account ? t('aiAgree.snowflake', { account }) : t('aiAgree.snowflakeUnset');
    }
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
