/**
 * One kept ping sweep against the one before it.
 *
 * "What is new on this subnet since last week, which addresses went quiet,
 * and which one now answers with another MAC": the questions a sweep that
 * is forgotten when the project closes could never answer. Nothing runs on
 * its own: a person chooses a kept sweep and asks.
 *
 * The sweep before is the newest earlier one of the **same subnets**, as a
 * set, and only one that ran to its end. A stopped sweep did not try every
 * address, so comparing against it would call the untried ones gone.
 */
import { toCsv } from './csv';
import { normaliseCidr, toValue } from './ipam';
import { macKey } from './ipamSightings';

export interface ComparedHost {
  ip: string;
  mac?: string | null;
  hostname?: string | null;
  vendor?: string | null;
}

export type SweepChange = 'new' | 'gone' | 'mac-changed';

export interface SweepChangeRow {
  ip: string;
  change: SweepChange;
  macBefore?: string;
  macAfter?: string;
  hostname?: string;
}

/** What changed between two sweeps of the same subnets, in address order. */
export function compareSweeps(before: readonly ComparedHost[], after: readonly ComparedHost[]): SweepChangeRow[] {
  const was = new Map(before.map((h) => [h.ip, h]));
  const now = new Map(after.map((h) => [h.ip, h]));
  const rows: SweepChangeRow[] = [];
  const name = (h: ComparedHost) => (h.hostname ? { hostname: h.hostname } : {});
  for (const h of after) {
    const old = was.get(h.ip);
    if (!old) {
      rows.push({ ip: h.ip, change: 'new', ...name(h) });
      continue;
    }
    // Only when both sides saw a MAC: one that could not see it (behind a
    // router, or this computer itself) says nothing about a change.
    const a = macKey(old.mac);
    const b = macKey(h.mac);
    if (a && b && a !== b) {
      rows.push({ ip: h.ip, change: 'mac-changed', macBefore: old.mac!, macAfter: h.mac!, ...name(h) });
    }
  }
  for (const h of before) {
    if (!now.has(h.ip)) rows.push({ ip: h.ip, change: 'gone', ...name(h) });
  }
  const order = (ip: string) => toValue(ip) ?? Number.MAX_SAFE_INTEGER;
  return rows.sort((x, y) => order(x.ip) - order(y.ip));
}

/** Whether two sweeps tried the same subnets, however each was typed. */
export function sameSubnets(a: readonly string[], b: readonly string[]): boolean {
  const key = (xs: readonly string[]) =>
    [...new Set(xs.map((x) => normaliseCidr(x.trim()) ?? x.trim()))].sort().join(' ');
  return key(a) === key(b);
}

/** The sweep to compare `of` with: the newest earlier one of the same
 *  subnets that ran to its end. Null when there is none. */
export function previousSweep<T extends { id: string; takenAt: number; subnets: string[]; complete: boolean }>(
  runs: readonly T[],
  of: T,
): T | null {
  return [...runs]
    .filter((r) => r.id !== of.id && r.complete && r.takenAt < of.takenAt && sameSubnets(r.subnets, of.subnets))
    .sort((a, b) => b.takenAt - a.takenAt)[0] ?? null;
}

const CHANGE_WORDS: Record<SweepChange, string> = {
  'new': 'New',
  'gone': 'Gone',
  'mac-changed': 'MAC changed',
};

/** The comparison as CSV, a row per change. */
export function sweepChangesCsv(rows: readonly SweepChangeRow[]): string {
  return toCsv([
    ['Address', 'Change', 'MAC before', 'MAC after', 'Name'],
    ...rows.map((r) => [r.ip, CHANGE_WORDS[r.change], r.macBefore ?? '', r.macAfter ?? '', r.hostname ?? '']),
  ]);
}
