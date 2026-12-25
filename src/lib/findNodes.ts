/**
 * Finding a device on a diagram too big to scan by eye.
 *
 * Past a hundred nodes, panning around looking for one switch is the slowest
 * thing anyone does with a diagram. Typing its name should be enough.
 *
 * Matches on everything someone might have in their head: the name, any of
 * its addresses, a hostname, a MAC, a serial, the model, a tag. Which of those
 * they remember depends on why they are looking.
 */
import type { DeviceNodeData, NoteNodeData } from '../types/domain';
import type { TopoNode } from '../state/store';

export interface Match {
  id: string;
  label: string;
  /** What the text matched, so the list can say why a row is in it. */
  matchedOn: 'name' | 'address' | 'hostname' | 'mac' | 'serial' | 'model' | 'tag' | 'note';
  detail: string;
}

/** The best matches, and how many more there were than the list holds. */
export interface Found {
  matches: Match[];
  more: number;
}

/**
 * The serials a device carries: its own, and each stack member's. A member
 * line reads `1 active FOC0000TEST`; what follows the member's number and
 * holds a digit is its serial, which leaves the role out.
 */
export function deviceSerials(d: Pick<DeviceNodeData, 'serial' | 'stackMembers'>): string[] {
  const out: string[] = [];
  const own = d.serial?.trim();
  if (own) out.push(own);
  for (const line of (d.stackMembers ?? '').split('\n')) {
    for (const word of line.trim().split(/\s+/).slice(1)) {
      if (/\d/.test(word) && !out.includes(word)) out.push(word);
    }
  }
  return out;
}

/** Hex digits only, so a MAC typed with any punctuation finds one written with another. */
const bareHex = (s: string) => s.toLowerCase().replace(/[\s.:-]/g, '');

function matchesMac(mac: string, want: string): boolean {
  if (!mac) return false;
  if (mac.toLowerCase().includes(want)) return true;
  const typed = bareHex(want);
  return /^[0-9a-f]{4,}$/.test(typed) && bareHex(mac).includes(typed);
}

/** What on one node answers to the text, or nothing. */
function matchOne(n: TopoNode, want: string): Match | null {
  if (n.type === 'note') {
    const d = n.data as NoteNodeData;
    const text = `${d.title ?? ''} ${d.body ?? ''}`;
    if (!text.toLowerCase().includes(want)) return null;
    return {
      id: n.id,
      label: d.title?.trim() || 'Note',
      matchedOn: 'note',
      detail: firstLineContaining(d.body ?? '', want),
    };
  }

  const d = n.data as DeviceNodeData;
  const label = d.label ?? '';
  const addresses = d.addresses ?? [];
  const primary = addresses.find((a) => a.isPrimary)?.address ?? addresses[0]?.address ?? '';
  const has = (text: string | undefined) => (text ?? '').toLowerCase().includes(want);
  const at = (matchedOn: Match['matchedOn'], detail: string): Match => ({ id: n.id, label, matchedOn, detail });

  // Ordered by what someone is most likely to have typed, so the first hit
  // is usually the one they meant.
  if (has(label)) return at('name', primary);
  // Every address the device has, the primary first: a device reached on
  // its loopback is still the one that owns the address typed.
  const address = has(primary) ? primary : addresses.find((a) => has(a.address))?.address;
  if (address) return at('address', address);
  const hostname = [d.hostname, d.dnsName].find((h) => h && has(h));
  if (hostname) return at('hostname', hostname);
  const mac = [d.mac, d.chassisMac].find((m) => m && matchesMac(m, want));
  if (mac) return at('mac', mac);
  const serial = deviceSerials(d).find((s) => has(s));
  if (serial) return at('serial', serial);
  if (has(d.model)) return at('model', d.model ?? '');
  const tag = (d.tags ?? []).find((t) => has(t));
  if (tag) return at('tag', tag);
  return null;
}

/** Everything on the diagram that answers to this text, best first. */
export function matchNodes(nodes: TopoNode[], query: string): Match[] {
  const want = query.trim().toLowerCase();
  if (!want) return [];
  const out: Match[] = [];
  for (const n of nodes) {
    const m = matchOne(n, want);
    if (m) out.push(m);
  }
  // An exact name is what someone typing a full hostname wants at the top,
  // and a prefix beats a match buried in the middle of a longer name. The
  // sort is stable, so equals stay in page order.
  return out.sort((a, b) => rank(a, want) - rank(b, want));
}

/**
 * The best `limit` of them. Every match is ranked before the list is cut,
 * so the exact name is listed wherever on the page it sits; `more` is how
 * many were left out.
 */
export function findNodes(nodes: TopoNode[], query: string, limit = 20): Found {
  const all = matchNodes(nodes, query);
  return { matches: all.slice(0, limit), more: Math.max(0, all.length - limit) };
}

function rank(m: Match, want: string): number {
  const label = m.label.toLowerCase();
  if (label === want) return 0;
  if (label.startsWith(want)) return 1;
  if (m.matchedOn === 'name') return 2;
  if (m.matchedOn === 'address') return 3;
  return 4;
}

function firstLineContaining(body: string, want: string): string {
  const line = body.split('\n').find((l) => l.toLowerCase().includes(want));
  return (line ?? '').trim().slice(0, 60);
}
