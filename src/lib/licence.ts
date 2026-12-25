import { t } from '../i18n';
import type { LicenceLoadError, LicenceProblemKind, LicenceView } from './ipc';

/** How loudly a licence state is said: a trial quietly, an expiry soon as a
 *  warning, a trial's own end among them, read-only as plainly as anything
 *  in the chrome. */
export type LicenceTone = 'trial' | 'expiring' | 'readOnly';

/** The days left at which a trial's end is said as an expiry is: a trial is
 *  14 days in all, so not from the first of them. */
const TRIAL_NEAR_ITS_END = 3;

/** The sentence Settings → Licence leads with. */
export function licenceSentence(v: LicenceView): string {
  const customer = v.customer ?? '';
  const expiry = v.expiry ?? '';
  const count = v.daysLeft ?? 0;
  switch (v.state) {
    case 'trial': return t('licence.state.trial', { count, ends: v.trialEnds ?? '' });
    case 'licensed': return t('licence.state.licensed', { customer, expiry });
    case 'expiring': return count <= 0 ? t('licence.state.expiringToday', { customer, expiry }) : t('licence.state.expiring', { count, customer, expiry });
    case 'expired': return t('licence.state.expired', { customer, expiry });
    case 'trialOver': return t('licence.state.trialOver', { ends: v.trialEnds ?? '' });
  }
}

/** The notice for the start screen, and its shorter form for the top bar,
 *  or null when there is nothing to say (licensed). */
export function licenceNotice(v: LicenceView | null): { tone: LicenceTone; text: string; short: string } | null {
  if (!v) return null;
  if (v.readOnly) return { tone: 'readOnly', text: t('licence.notice.readOnly'), short: t('licence.notice.short.readOnly') };
  const count = v.daysLeft ?? 0;
  if (v.state === 'expiring') {
    return count <= 0
      ? { tone: 'expiring', text: t('licence.notice.expiringToday'), short: t('licence.notice.short.expiringToday') }
      : { tone: 'expiring', text: t('licence.notice.expiring', { count }), short: t('licence.notice.short.expiring', { count }) };
  }
  if (v.state === 'trial') return { tone: count <= TRIAL_NEAR_ITS_END ? 'expiring' : 'trial', text: t('licence.notice.trial', { count }), short: t('licence.notice.short.trial', { count }) };
  return null;
}

/** Why a licence is not used, in the page's own words where the reason is
 *  one it knows, and in the backend's sentence otherwise. */
export function licenceReason(kind: LicenceProblemKind | null | undefined, message: string, expiry?: string | null): string {
  switch (kind) {
    case 'otherComputer': return t('licence.reason.otherComputer');
    case 'unbound': return t('licence.reason.unbound');
    case 'signature': return t('licence.reason.signature');
    case 'expired': return expiry ? t('licence.reason.expired', { expiry }) : message;
    case 'noMachine': return t('licence.reason.noMachine');
    case 'malformed': return t('licence.reason.malformed');
    default: return message;
  }
}

/** The whole of what Settings says when a licence file was refused. A file
 *  that is no licence at all is said to be that and nothing more. */
export function licenceNotLoaded(e: unknown): string {
  const why = licenceLoadFailure(e);
  return e && typeof e === 'object' && (e as { kind?: unknown }).kind === 'malformed' ? why : t('licence.loadFailed', { why });
}

/** What a refused Load licence… is said as: the backend rejects with a
 *  reason and its sentence, or, where the message never reached it, with a
 *  sentence alone. */
export function licenceLoadFailure(e: unknown): string {
  if (e && typeof e === 'object' && 'kind' in e && 'message' in e) {
    const err = e as LicenceLoadError;
    return licenceReason(err.kind, String(err.message), err.expiry);
  }
  return String(e);
}
