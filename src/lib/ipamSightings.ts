/**
 * The register checked against what the kept runs heard.
 *
 * The register stores what was declared and derives the rest; it never keeps
 * a second copy of the network to drift out of date. So nothing here is
 * stored. When it is asked, this reads the runs the project already keeps
 * (crawls, collection runs' topologies and ping sweeps) and answers four
 * questions about the addresses the register holds:
 *
 * - **When was each address last heard**, and by which run. The newest
 *   sighting only, never a history of them.
 * - **Is a held address answering with a MAC other than the one it is held
 *   for**: a swap, or somebody squatting on a reservation.
 * - **Did one run hear two MACs on one address**: the duplicate that takes
 *   a host off the network for whoever loses the ARP race.
 * - **Has a held address gone quiet**: none of the newest N runs that could
 *   have heard it did. A report, never a release: an address that stops
 *   answering is something for a person to look at, not something to recycle.
 *
 * A run "could have heard" an address when it went to its end and either
 * swept a subnet holding the address, or is a crawl that heard something else
 * in the register subnet the address sits in. A crawl reads ARP and MAC
 * tables and leases; one that heard nothing in a subnet says nothing about
 * what is quiet there.
 */
import type { EntryKind, IpamEntry } from './ipam';
import { parseCidr, toValue } from './ipam';
import type { IngestCandidate } from './ipamIngest';

/** Where a kept run came from. A collection run's topology is kept as a
 *  crawl; it is told apart so a person can tell which they are reading. */
export type RunKind = 'crawl' | 'collection' | 'sweep';

/** A kept run, read for what it heard. */
export interface ObservedRun {
  id: string;
  /** Epoch milliseconds. */
  at: number;
  kind: RunKind;
  /** Whether it ran to its end. A stopped run says what it heard, but not
   *  what was silent. */
  complete: boolean;
  /** The subnets a sweep tried. Absent for a crawl. */
  subnets?: string[];
  sightings: IngestCandidate[];
}

export interface LastSeen {
  runId: string;
  at: number;
  kind: RunKind;
  mac?: string;
  seenOn: string;
}

export interface MacMismatch {
  address: string;
  entryId: string;
  label: string;
  /** The MAC the register holds the address for, as it was typed. */
  expected: string;
  /** The MAC the newest run that saw one heard on it. */
  seen: string;
  runId: string;
  at: number;
  seenOn: string;
}

export interface TwoMacs {
  address: string;
  runId: string;
  at: number;
  /** Each MAC as first written in the run, in the order heard. */
  macs: string[];
  seenOn: string[];
}

export interface QuietAddress {
  address: string;
  entryId: string;
  label: string;
  kind: EntryKind;
  /** The newest run that did hear it, however long ago; null if none did. */
  lastSeen: LastSeen | null;
  /** How many runs that could have heard it did not. */
  runs: number;
}

export interface Reconciled {
  /** By address. Only addresses the register can hold. */
  lastSeen: Map<string, LastSeen>;
  macMismatches: MacMismatch[];
  twoMacs: TwoMacs[];
  quiet: QuietAddress[];
  runsRead: number;
}

export interface ReconcileOptions {
  /** How many of the newest runs that could have heard an address must
   *  all have missed it before it is reported quiet. */
  quietAfter?: number;
  /** The register's subnets, for working out which crawls covered an
   *  address. */
  subnets?: readonly string[];
}

/** A MAC as twelve lower-case hex digits, however it was written; null for
 *  anything that is not one. */
export function macKey(mac: string | null | undefined): string | null {
  const hex = (mac ?? '').toLowerCase().replace(/[^0-9a-f]/g, '');
  return hex.length === 12 ? hex : null;
}

/** Whether two MACs are the same address written two ways. */
export function sameMac(a: string | null | undefined, b: string | null | undefined): boolean {
  const ka = macKey(a);
  return ka !== null && ka === macKey(b);
}

type Span = { from: number; to: number };

const spanOf = (cidr: string): Span | null => {
  const p = parseCidr(cidr);
  return p ? { from: p.network, to: p.network + 2 ** (32 - p.prefix) - 1 } : null;
};

const inSpan = (v: number, s: Span) => v >= s.from && v <= s.to;

/** What each run heard, by address, with what it would take for the checks. */
interface RunIndex {
  run: ObservedRun;
  /** Address → sightings of it in this run, in the order heard. */
  heard: Map<string, IngestCandidate[]>;
  values: number[];
  sweptSpans: Span[];
}

function indexRun(run: ObservedRun): RunIndex {
  const heard = new Map<string, IngestCandidate[]>();
  const values: number[] = [];
  for (const s of run.sightings) {
    const address = s.address.trim();
    const v = toValue(address);
    if (v === null) continue;
    const had = heard.get(address);
    if (had) had.push(s);
    else {
      heard.set(address, [s]);
      values.push(v);
    }
  }
  const sweptSpans = (run.subnets ?? []).map(spanOf).filter((s): s is Span => s !== null);
  return { run, heard, values, sweptSpans };
}

/** Each distinct MAC heard on an address in one run, first spelling kept. */
function macsOf(sightings: readonly IngestCandidate[]): { mac: string; seenOn: string }[] {
  const out: { mac: string; seenOn: string }[] = [];
  const keys = new Set<string>();
  for (const s of sightings) {
    const k = macKey(s.mac);
    if (!k || keys.has(k)) continue;
    keys.add(k);
    out.push({ mac: s.mac!, seenOn: s.seenOn });
  }
  return out;
}

/** The register's holdings against the kept runs. Changes nothing. */
export function reconcile(
  entries: readonly IpamEntry[],
  runs: readonly ObservedRun[],
  options: ReconcileOptions = {},
): Reconciled {
  const quietAfter = Math.max(1, Math.floor(options.quietAfter ?? 3));
  const subnetSpans = (options.subnets ?? []).map(spanOf).filter((s): s is Span => s !== null);
  // Newest first, which is the order every question here is asked in.
  const indexed = [...runs].sort((a, b) => b.at - a.at).map(indexRun);

  const lastSeen = new Map<string, LastSeen>();
  const twoMacs: TwoMacs[] = [];
  const twoMacsAt = new Set<string>();
  for (const { run, heard } of indexed) {
    for (const [address, sightings] of heard) {
      const macs = macsOf(sightings);
      if (!lastSeen.has(address)) {
        const first = sightings[0]!;
        lastSeen.set(address, {
          runId: run.id, at: run.at, kind: run.kind, seenOn: macs[0]?.seenOn ?? first.seenOn,
          ...(macs[0] ? { mac: macs[0].mac } : {}),
        });
      }
      if (macs.length > 1 && !twoMacsAt.has(address)) {
        twoMacsAt.add(address);
        twoMacs.push({ address, runId: run.id, at: run.at, macs: macs.map((m) => m.mac), seenOn: macs.map((m) => m.seenOn) });
      }
    }
  }

  const macMismatches: MacMismatch[] = [];
  const quiet: QuietAddress[] = [];
  for (const e of entries) {
    const address = e.address.trim();
    const value = toValue(address);
    if (value === null) continue;

    // The newest run that heard a MAC on it decides. Two MACs in that run
    // is the other fault, reported there, not this one.
    if (macKey(e.mac)) {
      for (const { run, heard } of indexed) {
        const macs = macsOf(heard.get(address) ?? []);
        if (macs.length === 0) continue;
        if (macs.length === 1 && !sameMac(macs[0]!.mac, e.mac)) {
          macMismatches.push({
            address, entryId: e.id, label: e.label, expected: e.mac!, seen: macs[0]!.mac,
            runId: run.id, at: run.at, seenOn: macs[0]!.seenOn,
          });
        }
        break;
      }
    }

    if (e.kind === 'excluded') continue;
    // The most specific register subnet that holds it: a crawl that heard
    // something there could have heard this.
    const home = subnetSpans
      .filter((s) => inSpan(value, s))
      .sort((a, b) => (a.to - a.from) - (b.to - b.from))[0];
    const covering = indexed.filter(({ run, values, sweptSpans }) => {
      if (!run.complete) return false;
      if (run.kind === 'sweep') return sweptSpans.some((s) => inSpan(value, s));
      return home !== undefined && values.some((v) => inSpan(v, home));
    });
    if (covering.length < quietAfter) continue;
    const newest = covering.slice(0, quietAfter);
    if (newest.some(({ heard }) => heard.has(address))) continue;
    quiet.push({ address, entryId: e.id, label: e.label, kind: e.kind, lastSeen: lastSeen.get(address) ?? null, runs: quietAfter });
  }

  const byAddress = <T extends { address: string }>(xs: T[]) =>
    xs.sort((a, b) => toValue(a.address)! - toValue(b.address)!);
  return {
    lastSeen,
    macMismatches: byAddress(macMismatches),
    twoMacs: byAddress(twoMacs),
    quiet: byAddress(quiet),
    runsRead: runs.length,
  };
}
