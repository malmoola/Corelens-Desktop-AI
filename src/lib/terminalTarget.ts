/**
 * An address typed into the terminal's Connect form: a device that is not
 * on the diagram, reached by its IPv4 or IPv6 address or by a host name.
 *
 * Read strictly, before anything is sent. A session's address goes to the
 * resolver and to the login's memory of which host accepted which login,
 * so a typed `user@host`, a URL, a list of addresses or a word that starts
 * with a dash is refused here with the reason rather than tried. Pure, so
 * the rules are tested without a network.
 */

export type TargetProblem = 'empty' | 'spaces' | 'login' | 'scheme' | 'invalid' | 'port';

export type TerminalTarget =
  | { ok: true; host: string; kind: 'ipv4' | 'ipv6' | 'name' }
  | { ok: false; problem: TargetProblem };

/** Four decimal octets, 0 to 255, without leading zeros that some
 *  resolvers read as octal. */
export function isIpv4(text: string): boolean {
  const parts = text.split('.');
  if (parts.length !== 4) return false;
  return parts.every((p) => /^(0|[1-9]\d{0,2})$/.test(p) && Number(p) <= 255);
}

/** An IPv6 address in any of its written forms, a zone after `%` allowed
 *  (`fe80::1%eth0`) and an IPv4 tail (`::ffff:192.0.2.1`). */
export function isIpv6(text: string): boolean {
  const [addr, zone, extra] = text.split('%');
  if (extra !== undefined || addr === undefined) return false;
  if (zone !== undefined && !/^[A-Za-z0-9_.-]{1,32}$/.test(zone)) return false;
  if (!addr.includes(':')) return false;
  let groups = addr;
  const lastColon = addr.lastIndexOf(':');
  const last = addr.slice(lastColon + 1);
  if (last.includes('.')) {
    if (!isIpv4(last)) return false;
    // The four octets stand for two groups.
    groups = addr.slice(0, lastColon + 1) + '0:0';
  }
  const halves = groups.split('::');
  if (halves.length > 2) return false;
  const words = (s: string) => (s === '' ? [] : s.split(':'));
  const head = words(halves[0]!);
  const rest = halves.length === 2 ? words(halves[1]!) : [];
  const all = [...head, ...rest];
  if (!all.every((w) => /^[0-9A-Fa-f]{1,4}$/.test(w))) return false;
  const count = all.length;
  return halves.length === 2 ? count <= 7 : count === 8;
}

/** A DNS host name: labels of letters, digits and hyphens, none starting
 *  or ending with a hyphen, each 1 to 63 long, 253 in all; a trailing dot
 *  allowed. A name of digits and dots alone is not a name: it is an
 *  address mistyped, and saying so is more use than a failed lookup. */
export function isHostName(text: string): boolean {
  const name = text.endsWith('.') ? text.slice(0, -1) : text;
  if (name.length === 0 || name.length > 253) return false;
  if (/^[\d.]+$/.test(name)) return false;
  return name.split('.').every((label) => /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?$/.test(label));
}

/** What was typed, as an address the session can dial, or why not. */
export function parseTerminalTarget(typed: string): TerminalTarget {
  const text = typed.trim();
  if (text === '') return { ok: false, problem: 'empty' };
  if (/\s/.test(text)) return { ok: false, problem: 'spaces' };
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(text)) return { ok: false, problem: 'scheme' };
  if (text.includes('@')) return { ok: false, problem: 'login' };
  // An IPv6 address may be written in brackets, as in a URL.
  const bare = /^\[(.+)\]$/.exec(text)?.[1] ?? text;
  if (isIpv4(bare)) return { ok: true, host: bare, kind: 'ipv4' };
  if (isIpv6(bare)) return { ok: true, host: bare, kind: 'ipv6' };
  if (bare === text && isHostName(text)) return { ok: true, host: text, kind: 'name' };
  return { ok: false, problem: 'invalid' };
}

/** A port typed beside it: blank for the protocol's own, else 1 to 65535. */
export function parseTerminalPort(typed: string): { ok: true; port: number | undefined } | { ok: false; problem: 'port' } {
  const text = typed.trim();
  if (text === '') return { ok: true, port: undefined };
  if (!/^\d{1,5}$/.test(text)) return { ok: false, problem: 'port' };
  const port = Number(text);
  return port >= 1 && port <= 65_535 ? { ok: true, port } : { ok: false, problem: 'port' };
}
