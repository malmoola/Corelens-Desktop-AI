/**
 * Whether macOS looks to be keeping Corelens off the local network.
 *
 * macOS asks before a program may reach addresses on the local network
 * (System Settings > Privacy & Security > Local Network). Until it is
 * allowed, every send to a private address is refused at once with "No
 * route to host" (or, from some sockets, "Operation not permitted"), while
 * addresses out on the internet still answer. Read as check results, that
 * is every device on the drawing down and the network looking fine, which
 * it is: the fix is a switch on the Mac, not anything on the network.
 *
 * Pure: the checks' targets and what each last said in, a yes or no out.
 */
import type { Probe, ProbeRuntime } from '../types/domain';

/** One live check as the banner sees it: where it points, whether it has
 *  answered in this run, and what it last said. */
export type CheckSeen = { target: string; answered: boolean; said: string | null };

/** Which side of the Mac's local network permission an address is on.
 *  `private`: RFC 1918, IPv4 link-local, IPv6 unique local and link-local.
 *  `public`: any other unicast address. Null for a name, loopback,
 *  multicast, the unspecified address, or text that is not an address. */
export function addressScope(target: string): 'private' | 'public' | null {
  const text = target.trim().replace(/^\[|\]$/g, '').replace(/%.*$/, '').toLowerCase();
  const v4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(text);
  if (v4) {
    const octets = v4.slice(1).map(Number);
    if (octets.some((n) => n > 255)) return null;
    const [a = 0, b = 0] = octets;
    if (a === 0 || a === 127 || a >= 224) return null;
    if (a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254)) return 'private';
    return 'public';
  }
  if (!text.includes(':') || !/^[0-9a-f:.]+$/.test(text)) return null;
  if (text === '::' || text === '::1' || text.startsWith('ff')) return null;
  if (/^f[cd][0-9a-f]{0,2}:/.test(text) || /^fe[89ab][0-9a-f]?:/.test(text)) return 'private';
  return 'public';
}

/** What macOS says to a send it will not let onto the local network. */
const REFUSED_LOCALLY = /no route to host|operation not permitted|\bos error (?:65|1)\b/i;

/**
 * True only on macOS, when at least one private address has been checked,
 * every private address checked failed with the refusal above and none
 * answered, and either some public address answered or none was checked.
 * Names are left out: only an address says which network it is on.
 */
export function localNetworkBlocked(os: string | null | undefined, seen: readonly CheckSeen[]): boolean {
  if (os !== 'macos') return false;
  const scoped = seen.map((s) => ({ ...s, scope: addressScope(s.target) }));
  const privates = scoped.filter((s) => s.scope === 'private');
  const publics = scoped.filter((s) => s.scope === 'public');
  if (privates.length === 0) return false;
  if (!privates.every((s) => !s.answered && REFUSED_LOCALLY.test(s.said ?? ''))) return false;
  return publics.length === 0 || publics.some((s) => s.answered);
}

/** The checks that have run, each with its target. A manual check never
 *  reaches the network and says nothing about it. */
export function checksSeen(probes: readonly Probe[], runtime: ReadonlyMap<string, ProbeRuntime>): CheckSeen[] {
  const seen: CheckSeen[] = [];
  for (const p of probes) {
    if (p.kind === 'manual') continue;
    const r = runtime.get(p.id);
    if (!r) continue;
    seen.push({ target: p.target, answered: r.lastSuccessMs !== null, said: r.lastSummary });
  }
  return seen;
}
