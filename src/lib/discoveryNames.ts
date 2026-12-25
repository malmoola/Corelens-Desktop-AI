/**
 * The names a person reads for what a collection run stores and sends by
 * identifier: a platform (`cisco_ios`, one per catalog), a discovery table
 * (`mac_table`) and a role (`access_switch`); and, of the plan and the
 * command log, a capability (`vxlan_evpn`), the condition a command is sent
 * on (`cap.routing && cap.bgp`), what reads a reply
 * (`textfsm:cisco_ios_show_version`), how a command came back
 * (`parse_error`) and what saw a link (`inferred_mac`). The identifier stays
 * what is kept and sent; only what is shown changes. One that has no name
 * here (a platform string a neighbour reported, say) is shown as it is.
 */
import { en } from '../i18n/en';
import { t, type MessageKey } from '../i18n';

const named = (prefix: string, id: string | null | undefined): string | null => {
  if (!id) return null;
  const key = `${prefix}.${id}`;
  return key in en ? t(key as MessageKey) : null;
};

/** `Cisco IOS / IOS-XE` for `cisco_ios`; anything else as it came. */
export function platformName(id: string): string;
export function platformName(id: string | null | undefined): string | undefined;
export function platformName(id: string | null | undefined): string | undefined {
  if (id == null) return undefined;
  return named('platform', id) ?? id;
}

/** `MAC table` for `mac_table`; anything else as it came. */
export function tableName(id: string): string {
  return named('discoveryTable', id) ?? id;
}

/** `Access switch` for `access_switch`; anything else as it came. */
export function roleName(id: string): string {
  return named('discoveryRole', id) ?? id;
}

/** Words of a column's name that are written in capitals. */
const CAPITALS = new Set(['acl', 'arp', 'as', 'asn', 'bgp', 'fqdn', 'id', 'ip', 'lag', 'mac', 'mtu', 'nat', 'os', 'ospf', 'poe', 'stp', 'ttl', 'vlan', 'vni', 'vrf']);

/** A table's column as a person reads it: the command a row was read from
 *  for `_cmd`, the device for `device_id`; any other in the words its name
 *  is made of (`forwarding VLANs` for `forwarding_vlans`). */
export function columnName(id: string): string {
  return named('discoveryColumn', id)
    ?? id.split('_').filter(Boolean).map((w) => (CAPITALS.has(w) ? w.toUpperCase() : CAPITALS.has(w.replace(/s$/, '')) ? `${w.slice(0, -1).toUpperCase()}s` : w)).join(' ');
}

/** The columns of a changed fact that say something of the device: the
 *  command it was read from and its place in the reply are what the fact
 *  is cited to, not part of what changed. */
export function factColumns<C extends { column: string }>(columns: readonly C[]): C[] {
  return columns.filter((c) => !c.column.startsWith('_'));
}

/** `VXLAN and EVPN` for `vxlan_evpn`, with or without its `cap.`. */
export function capabilityName(id: string): string {
  const bare = id.replace(/^cap\./, '');
  return named('discoveryCap', bare) ?? bare.replace(/_/g, ' ');
}

/** What a plan sends a command on, as words: `cap.routing && !cap.bgp` is
 *  "routing and not BGP". */
export function gateName(gate: string): string {
  return gate
    .replace(/(!?)\b(cap|role)\.([\w-]+)|\balways\b|&&|\|\|/g, (whole, not: string | undefined, kind: string | undefined, id: string | undefined) => {
      if (whole === '&&') return t('gate.and');
      if (whole === '||') return t('gate.or');
      if (whole === 'always') return t('gate.always');
      const what = kind === 'role' ? t('gate.role', { role: roleName(id!) }) : capabilityName(id!);
      return not ? t('gate.not', { what }) : what;
    });
}

/** Why a command was not sent: a condition the device did not meet in
 *  words, any other reason as it is written. */
export function skippedReason(reason: string): string {
  const gate = /^gate `(.+)` is not met$/.exec(reason)?.[1];
  return gate ? t('gate.notMet', { gate: gateName(gate) }) : reason;
}

/** What turns a reply into rows. Which template or reader it is stays in
 *  the identifier, which the cell's title gives. */
export function parserName(id: string): string {
  return named('discoveryParser', id.split(':')[0]) ?? id;
}

/** How a command came back, as the command log and the live log say it. */
export function commandStatus(id: string): string {
  return named('commandStatus', id) ?? id.replace(/_/g, ' ');
}

/** How well a command's reading is proved. */
export function verifiedName(id: string): string {
  return named('discoveryVerified', id) ?? id;
}

/** What saw a link: a protocol by its name, anything worked out in words. */
export function linkKindName(id: string): string {
  return named('discoveryLink', id) ?? id.replace(/_/g, ' ');
}
