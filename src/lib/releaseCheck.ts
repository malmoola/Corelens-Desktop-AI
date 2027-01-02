/** Which devices answer for their own newest release, and their answer in words. */
import { t } from '../i18n';
import type { ReleaseAsk, ReleaseChecked } from './ipc';

type Device = { label: string; address: string; vendor: string; model: string; software: string };

/** How a device is asked, or null where its vendor's devices do not answer. */
export function releaseAsk(d: Device): ReleaseAsk | null {
  const target = d.address || d.label;
  if (!target) return null;
  const what = `${d.model} ${d.software}`;
  if (/palo\s*alto/i.test(d.vendor) || /pan-?os/i.test(d.software)) return { target, vendor: 'panos' };
  // Fortinet's switches and access points have no such list.
  if (/fortinet/i.test(d.vendor) && !/forti(switch|ap)|^(fs|fap|s\d)/i.test(d.model.trim()) && (!what.trim() || /forti(gate|os|wifi)|\b(fg|fwf)/i.test(what))) return { target, vendor: 'fortios' };
  return null;
}

/** The answer for a table cell: short, with the rest in its title. */
export function releaseSaid(c: ReleaseChecked, when: string): { text: string; title: string; behind: boolean } {
  const s = c.standing;
  const newest = s.kind === 'noAnswer' ? '' : `${c.newest ?? ''}${s.listed.maturity ? ` (${t(`releaseCheck.${s.listed.maturity}`)})` : ''}`;
  const text = t(`releaseCheck.${s.kind}`, { newest });
  const title = [
    t(c.vendor === 'panos' ? 'releaseCheck.fromPanos' : 'releaseCheck.fromFortios', { when }),
    c.next ? t('releaseCheck.next', { next: c.next }) : '',
  ].filter(Boolean).join(' ');
  return { text, title, behind: s.kind === 'behind' };
}
