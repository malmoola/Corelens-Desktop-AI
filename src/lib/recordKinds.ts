/**
 * The ledger's record kinds in words, for the Audit page. A record keeps its
 * kind as the program writes it (`signing_key_destroyed`), which an export
 * and a filter go by; what a person reads says what happened.
 */
import { t, type MessageKey } from '../i18n';
import { en } from '../i18n/en';

/** A kind in words. One this version has no words for, as a later
 *  version's, is written as words rather than as the program's own name. */
export function recordKind(kind: string): string {
  const key = `audit.kind.${kind}`;
  if (key in en) return t(key as MessageKey);
  const words = kind.replace(/[._]+/g, ' ').trim();
  return words ? words.charAt(0).toUpperCase() + words.slice(1) : kind;
}
