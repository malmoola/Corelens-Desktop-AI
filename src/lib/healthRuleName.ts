/**
 * What a link takes its health from, in words. A page made from a path by an
 * earlier version gave its links a rule that is none (`always-ok`): one with
 * no name here follows nothing, as one set by hand does. Looked up without
 * asking, it stopped the whole window from being drawn.
 */
import { t, type MessageKey } from '../i18n';
import { en } from '../i18n/en';

export function healthRuleName(type: string | undefined): string {
  const key = `dock.rule.${type ?? 'manual'}`;
  return t((key in en ? key : 'dock.rule.manual') as MessageKey);
}
