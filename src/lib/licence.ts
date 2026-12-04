import { t } from '../i18n';
import type { LicenceView } from './ipc';

/** How loudly a licence state is said: a trial quietly, an expiry soon as a
 *  warning, read-only as plainly as anything in the chrome. */
export type LicenceTone = 'trial' | 'expiring' | 'readOnly';

/** The sentence Settings → Licence leads with. */
export function licenceSentence(v: LicenceView): string {
  const customer = v.customer ?? '';
  const expiry = v.expiry ?? '';
  const count = v.daysLeft ?? 0;
  switch (v.state) {
    case 'notRequired': return t('licence.state.notRequired');
    case 'trial': return t('licence.state.trial', { count, ends: v.trialEnds ?? '' });
    case 'licensed': return t('licence.state.licensed', { customer, expiry });
    case 'expiring': return count <= 0 ? t('licence.state.expiringToday', { customer, expiry }) : t('licence.state.expiring', { count, customer, expiry });
    case 'expired': return t('licence.state.expired', { customer, expiry });
    case 'trialOver': return t('licence.state.trialOver', { ends: v.trialEnds ?? '' });
  }
}

/** The notice for the start screen, and its shorter form for the top bar,
 *  or null when there is nothing to say (licensed, or the App Store's copy). */
export function licenceNotice(v: LicenceView | null): { tone: LicenceTone; text: string; short: string } | null {
  if (!v) return null;
  if (v.readOnly) return { tone: 'readOnly', text: t('licence.notice.readOnly'), short: t('licence.notice.short.readOnly') };
  const count = v.daysLeft ?? 0;
  if (v.state === 'expiring') {
    return count <= 0
      ? { tone: 'expiring', text: t('licence.notice.expiringToday'), short: t('licence.notice.short.expiringToday') }
      : { tone: 'expiring', text: t('licence.notice.expiring', { count }), short: t('licence.notice.short.expiring', { count }) };
  }
  if (v.state === 'trial') return { tone: 'trial', text: t('licence.notice.trial', { count }), short: t('licence.notice.short.trial', { count }) };
  return null;
}
