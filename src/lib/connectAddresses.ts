/**
 * What the terminal's Connect form offers on its address field: the
 * project's devices by name and address, then the addresses this project
 * opened a session to from the form before.
 *
 * Those are kept with the project as one setting, addresses only: never a
 * user name, a password or a port, and only what the form would dial (an
 * IPv4 or IPv6 address or a host name), so nothing else that might be read
 * into a setting is offered back. Newest first, each once, at most twenty.
 */
import type { TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';
import { primaryAddressOf } from './tableCsv';
import { parseTerminalTarget } from './terminalTarget';
import { isDevice } from './deviceKind';

/** How many addresses are kept. */
export const RECENT_KEPT = 20;

/** Whether a string is an address the form would dial, as it is. */
function dialable(text: string): boolean {
  const target = parseTerminalTarget(text);
  return target.ok && target.host === text;
}

/** The addresses kept, newest first; nothing of a setting it cannot read. */
export function recentFromSetting(value: string | null | undefined): string[] {
  if (!value) return [];
  try {
    const kept: unknown = JSON.parse(value);
    if (!Array.isArray(kept)) return [];
    const out: string[] = [];
    for (const a of kept) {
      if (typeof a === 'string' && dialable(a) && !out.includes(a)) out.push(a);
      if (out.length === RECENT_KEPT) break;
    }
    return out;
  } catch {
    return [];
  }
}

/** The addresses as a setting: nothing for none. */
export function recentToSetting(addresses: readonly string[]): string | null {
  const kept = recentFromSetting(JSON.stringify(addresses));
  return kept.length ? JSON.stringify(kept) : null;
}

/** The list with `host` first, once, and the oldest let go past the cap.
 *  Anything the form would not dial is not added. */
export function withRecent(addresses: readonly string[], host: string): string[] {
  if (!dialable(host)) return [...addresses];
  return [host, ...addresses.filter((a) => a !== host)].slice(0, RECENT_KEPT);
}

/** One offer on the address field: the address, and what it is. */
export type AddressOffer = { address: string; label: string };

/**
 * The offers: each device of the project with an address it would dial,
 * by name, in name order; then the addresses connected to before that no
 * device has, newest first.
 */
export function connectOffers(nodes: readonly TopoNode[], recent: readonly string[], recentLabel: string): AddressOffer[] {
  const devices: AddressOffer[] = [];
  const seen = new Set<string>();
  for (const n of nodes) {
    if (!isDevice(n)) continue;
    const d = (n.data ?? {}) as Partial<DeviceNodeData>;
    const address = primaryAddressOf(d as DeviceNodeData)?.address?.trim() ?? '';
    if (!address || seen.has(address) || !dialable(address)) continue;
    seen.add(address);
    devices.push({ address, label: (typeof d.label === 'string' && d.label.trim()) || address });
  }
  devices.sort((a, b) => a.label.localeCompare(b.label, undefined, { numeric: true, sensitivity: 'base' }));
  const earlier = recent.filter((a) => !seen.has(a)).map((address) => ({ address, label: recentLabel }));
  return [...devices, ...earlier];
}
