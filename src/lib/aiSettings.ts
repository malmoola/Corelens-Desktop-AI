/**
 * The AI settings as the page receives them. The backend always sends the
 * whole shape; a reply without it (a stand-in backend, a mismatched build)
 * becomes an error the AI block shows, instead of an undefined read that
 * takes the whole Settings screen down with it.
 */
import { t } from '../i18n';
import type { AiProviderId, AiSettingsDto } from './ipc';

const PROVIDERS: readonly AiProviderId[] = ['anthropic', 'openai', 'ollama', 'snowflake', 'local'];
/** Every backend since the chat began sends these; Snowflake came later. */
const ALWAYS: readonly AiProviderId[] = ['anthropic', 'openai', 'ollama'];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

export function readAiSettings(v: unknown): AiSettingsDto | null {
  if (v === null || v === undefined) return null;
  if (
    !isRecord(v) ||
    !PROVIDERS.includes(v.provider as AiProviderId) ||
    !isRecord(v.models) ||
    !ALWAYS.every((p) => typeof (v.models as Record<string, unknown>)[p] === 'string') ||
    !isRecord(v.keys)
  ) {
    throw new Error(t('aiSettings.unreadable'));
  }
  return v as unknown as AiSettingsDto;
}

/** Whether an address's host is this computer: localhost, 127.x.x.x or ::1, as the backend reads it. */
function onThisComputer(url: string): boolean {
  let host: string;
  try {
    host = new URL(url.trim()).hostname.replace(/^\[|\]$/g, '').toLowerCase();
  } catch {
    return false;
  }
  return host === 'localhost' || host === '::1' || /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host);
}

/**
 * Whether a panel may offer to hand something to the chat: the chat is on,
 * the person agreed to what is chosen now, the provider can answer (Ollama,
 * a local AI server with a model chosen, or a key is kept), and, while local
 * only is on, the questions would go to Ollama or a local AI server on this
 * computer and nowhere else. The backend refuses the rest
 * again when the question is sent; this keeps the offer from being made.
 */
export function chatReady(s: AiSettingsDto | null): boolean {
  if (!s || !s.chatEnabled || s.agreed !== true) return false;
  // Ollama and a local AI server answer without a key.
  if (s.provider !== 'ollama' && s.provider !== 'local' && s.keys[s.provider] !== true) return false;
  if (s.provider === 'local' && !(s.models.local ?? '').trim()) return false;
  const address = s.provider === 'ollama' ? s.ollamaBaseUrl : s.provider === 'local' ? (s.localBaseUrl ?? '') : null;
  if (s.localOnly && !(address !== null && onThisComputer(address))) return false;
  return true;
}
