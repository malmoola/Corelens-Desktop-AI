/**
 * Addresses that are in use and that no one device owns: the virtual address
 * of a first-hop redundancy group, an anycast gateway, a virtual IP of a
 * firewall or a load balancer, a translated address. A run reads them off the
 * devices that answer for them; the register holds each as what it is.
 */
import { t } from '../i18n';
import type { AssignmentType } from './ipam';
import type { VirtualAddress } from '../types/domain';

/** The table a virtual address of a kind is read from. */
const tableOf = (v: VirtualAddress): string =>
  (!v.own ? 'arp' : v.kind === 'nat' || v.kind === 'vip' ? 'nat_rule' : isAnycast(v) ? 'tunnel' : 'fhrp');

const isAnycast = (v: VirtualAddress): boolean => v.own && (v.kind === 'anycast' || v.kind === 'anycast-gateway');

/**
 * A device's virtual addresses after another reading of it: what the reading
 * names, and what an earlier one named out of a table this one did not read.
 *
 * Not every reading reads every table. The classic crawler hears gateways in
 * the ARP table and reads neither the redundancy groups nor the translations,
 * and a reading that was stopped may have got to none of them: what is
 * missing from those is not gone, and its address is not free. What is
 * missing from a table that was read is gone.
 *
 * Whether an address is an anycast one is told from two devices together, so
 * a reading of one of them says nothing of it: it stays while the device
 * still has the address (`has`), unless the run had both devices and their
 * tables (`judged`) and does not call it that.
 */
export function virtualsAfter(
  now: readonly VirtualAddress[] | undefined,
  read: readonly string[] | undefined,
  earlier: readonly VirtualAddress[] | undefined,
  anycast: { has: (address: string) => boolean; judged: (address: string) => boolean },
): VirtualAddress[] {
  const same = (a: VirtualAddress, b: VirtualAddress) => a.address === b.address && (a.to ?? null) === (b.to ?? null);
  const kept = (earlier ?? []).filter((v) => {
    if ((now ?? []).some((n) => same(n, v) && (n.own || !v.own))) return false;
    if (isAnycast(v)) return anycast.has(v.address) && !anycast.judged(v.address);
    return !read?.includes(tableOf(v));
  });
  // The word of the device that answers for one, over having heard it.
  return [...(now ?? []).filter((n) => !kept.some((v) => same(n, v))), ...kept];
}

/** What a virtual address is, as a row's name says it. */
export function virtualName(v: Pick<VirtualAddress, 'kind' | 'group' | 'name'>): string {
  const name = v.name ?? '';
  switch (v.kind) {
    case 'anycast-gateway': return t('ipam.virtual.anycastGateway');
    case 'anycast': return t('ipam.virtual.anycast');
    case 'vip': return t('ipam.virtual.vip', { name }).trim();
    case 'nat': return t('ipam.virtual.nat', { name }).trim();
    default: {
      const protocol = v.kind === 'gateway' ? '' : v.kind.toUpperCase();
      return protocol && v.group ? t('ipam.virtual.group', { protocol, group: v.group }) : t('ipam.virtual.router', { protocol }).trim();
    }
  }
}

/** What it is used as. */
export const virtualAssignment = (kind: string): AssignmentType =>
  (kind === 'anycast' || kind === 'vip' || kind === 'nat' ? 'virtual-ip' : 'gateway');

/** Whether an address of the kind is on several devices by design. */
export const sharedByDesign = (kind: string): boolean => kind !== 'nat' && kind !== 'vip';
