/**
 * The project's list of known devices: the MACs, and the makers' prefixes
 * (OUIs), an engineer says belong on the network. A MAC a run saw that
 * matches none of them is "not on the known list". Checked here, on this
 * computer, against what a run already collected; nothing is looked up
 * anywhere and nothing is sent to a device.
 *
 * Kept as the project setting `knownEndpoints`, a JSON list of
 * `{ value, note }` with `value` as its hex digits: twelve for one MAC, six
 * for a maker's prefix. The endpoint history matches the same list the
 * same way in Rust.
 */
import { ipc } from './ipc';
import { macKey } from './topology';

export interface KnownEntry {
  /** Twelve hex digits for a MAC, six for a maker's prefix; lower case. */
  value: string;
  /** What the engineer wrote after it: a name, a room, a ticket. */
  note: string;
}

/** An entry as its hex digits, however it is punctuated; null when it is
 *  neither a whole MAC nor a maker's prefix. */
export function knownValue(raw: string): string | null {
  const t = raw.trim();
  if (!t || !/^[0-9a-fA-F:.\- ]+$/.test(t)) return null;
  const hex = t.replace(/[^0-9a-fA-F]/g, '').toLowerCase();
  return hex.length === 6 || hex.length === 12 ? hex : null;
}

/** The value written the way most people read one: `00:00:5e` or `00:00:5e:00:53:01`. */
export function formatKnown(value: string): string {
  return (value.match(/.{2}/g) ?? [value]).join(':');
}

/**
 * The list typed into the box, one entry a line: the MAC or prefix first,
 * then anything after a space or a `#` is its note. Blank lines and lines
 * that start with `#` are skipped. A line whose first word is neither a MAC
 * nor a prefix comes back in `bad`, as typed, so it can be shown rather
 * than dropped without a word. A value listed twice is kept once.
 */
export function parseKnownList(text: string): { entries: KnownEntry[]; bad: string[] } {
  const entries: KnownEntry[] = [];
  const bad: string[] = [];
  for (const line of text.split(/\r?\n/)) {
    const l = line.trim();
    if (!l || l.startsWith('#')) continue;
    // A MAC may be written with spaces between its bytes; the note starts
    // at the first word that is not hex, or at a `#`.
    const [head = '', ...hashNote] = l.split('#');
    const words = head.trim().split(/\s+/);
    let take = 0;
    while (take < words.length && /^[0-9a-fA-F:.-]+$/.test(words[take] ?? '')) take++;
    let value: string | null = null;
    let used = 0;
    for (let n = take; n > 0 && value === null; n--) {
      value = knownValue(words.slice(0, n).join(' '));
      used = n;
    }
    if (value === null) {
      bad.push(l);
      continue;
    }
    const note = [words.slice(used).join(' '), hashNote.join('#')].map((s) => s.trim()).filter(Boolean).join(' ');
    if (!entries.some((e) => e.value === value)) entries.push({ value, note });
  }
  return { entries, bad };
}

/** The list as the box shows it again, one entry a line. */
export function knownListText(entries: KnownEntry[]): string {
  return entries.map((e) => (e.note ? `${formatKnown(e.value)} ${e.note}` : formatKnown(e.value))).join('\n');
}

/** The stored setting as entries; none when it does not read as a list. */
export function readKnownEndpoints(raw: string | null | undefined): KnownEntry[] {
  if (!raw) return [];
  try {
    const v: unknown = JSON.parse(raw);
    if (!Array.isArray(v)) return [];
    const out: KnownEntry[] = [];
    for (const x of v) {
      if (!x || typeof x !== 'object') continue;
      const value = knownValue(String((x as Record<string, unknown>).value ?? ''));
      const note = (x as Record<string, unknown>).note;
      if (value) out.push({ value, note: typeof note === 'string' ? note : '' });
    }
    return out;
  } catch {
    return [];
  }
}

/** The entry `mac` matches: itself, or its maker's prefix. */
export function knownMatch(mac: string | null | undefined, entries: readonly KnownEntry[]): KnownEntry | null {
  const key = macKey(mac);
  if (!key) return null;
  return entries.find((e) => (e.value.length === 12 ? e.value === key : key.startsWith(e.value))) ?? null;
}

/** Views that judge by the list and must read it again once it is saved. */
const listeners = new Set<() => void>();

/** Calls `fn` each time the list is saved; the returned function stops it. */
export function onKnownEndpointsSaved(fn: () => void): () => void {
  listeners.add(fn);
  return () => { listeners.delete(fn); };
}

/** Keeps the list as the project's setting (none kept when it is empty)
 *  and tells every view that judges by it. A save that fails tells no one. */
export async function saveKnownEndpoints(entries: readonly KnownEntry[]): Promise<void> {
  await ipc.setSetting('knownEndpoints', entries.length ? JSON.stringify(entries) : null);
  for (const fn of [...listeners]) fn();
}
