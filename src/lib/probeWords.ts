/**
 * What a check's running result says, in the words shown beside it.
 */
import { t } from '../i18n';
import type { Probe, ProbeRuntime } from '../types/domain';

/** How many times in a row a check has failed, and what that means: so many
 *  of the ones that make it down, or, once it is down, how many there were. */
export function missedInWords(r: Pick<ProbeRuntime, 'consecutiveFailures' | 'failureThreshold'>): string {
  return r.consecutiveFailures < r.failureThreshold
    ? t('probe.missedOf', { count: r.failureThreshold, missed: r.consecutiveFailures })
    : t('probe.failedInARow', { count: r.consecutiveFailures });
}

/** A device's result with the check named, where the check that speaks for
 *  the device is not its primary one: the result alone would read as the
 *  primary's. */
export function resultOf(deciding: Probe | undefined, own: readonly Probe[], result: string): string {
  if (!deciding || !result) return result;
  const primary = own.find((p) => p.isPrimary && p.enabled) ?? own.find((p) => p.enabled);
  if (deciding === primary) return result;
  return t('probe.named', { check: deciding.name.trim() || deciding.kind.toUpperCase(), result });
}
