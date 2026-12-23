/**
 * Which of a discovery run's devices a drawing is narrowed to.
 *
 * A run is drawn whole, or only the devices named, or around a device: the
 * device and what it saw, out to a number of hops. A hop follows what one
 * device says of another in either direction, since a neighbour that was
 * never logged in to says nothing itself and is known only by who saw it.
 *
 * The answer is rows of the run's table (a name and an address each), which
 * is what the review's own filter (`keptIdentities`, `reviewable`) takes:
 * narrowing a drawing is the ticks of the review made for the person.
 *
 * Pure: a run in, rows out.
 */
import type { CrawledDevice, Neighbor } from './ipc';
import { namedBy } from './neighbourKinds';
import { identity, type TopologySource } from './topology';

/** One device of a run as its table lists it. */
export interface RunRow {
  name: string;
  address: string;
}

const low = (s: string | null | undefined) => (s ?? '').trim().toLowerCase();

/** Everything one device of the run answers to. */
interface Known {
  row: RunRow;
  names: Set<string>;
  addresses: Set<string>;
  /** The device itself, when the run logged in to it. */
  visited?: CrawledDevice;
}

function nameKey(name: string): string | null {
  const key = identity(name, '');
  return key.startsWith('n:') ? key : null;
}

function ofDevice(d: CrawledDevice): Known {
  const names = new Set<string>();
  const key = nameKey(d.hostname);
  if (key) names.add(key);
  const addresses = new Set([d.address, d.probeTarget, ...(d.addresses ?? []).map((a) => a.ip)].map(low).filter(Boolean));
  return { row: { name: d.hostname, address: d.address }, names, addresses, visited: d };
}

function ofNeighbor(n: Neighbor): Known {
  const names = new Set<string>();
  for (const name of [n.shortName, n.deviceId]) {
    const key = nameKey(name ?? '');
    if (key) names.add(key);
  }
  const addresses = new Set((n.addresses ?? []).map((a) => low(a.ip)).filter(Boolean));
  return { row: { name: n.shortName || n.deviceId, address: n.addresses?.[0]?.ip ?? '' }, names, addresses };
}

const same = (a: Known, b: Known) =>
  [...a.addresses].some((x) => b.addresses.has(x)) || [...a.names].some((x) => b.names.has(x));

/** Every device of the run once: those logged in to, then those only seen. */
function table(src: TopologySource): Known[] {
  const out = src.devices.map(ofDevice);
  for (const n of src.notVisited) {
    const k = ofNeighbor(n);
    if (!out.some((x) => same(x, k))) out.push(k);
  }
  return out;
}

/** The run's table: what `keptIdentities` is given as every row. */
export function runRows(src: TopologySource): RunRow[] {
  return table(src).map((k) => k.row);
}

export interface Narrowed {
  /** The rows to draw. */
  picked: RunRow[];
  /** The names asked for that the run does not hold, as they were given. */
  missing: string[];
}

/**
 * The rows a narrowed drawing keeps. Each device asked for is given as the
 * names it may go by (what the caller wrote, and what the project knows it
 * as: its label, its hostname, its addresses); the first is the one quoted
 * back when the run does not hold it.
 */
export function narrowRows(src: TopologySource, asked: { only?: string[][]; around?: string[][]; hops?: number }): Narrowed {
  const all = table(src);
  const missing: string[] = [];
  const find = (aliases: string[]): Known | undefined => {
    const addresses = new Set(aliases.map(low).filter(Boolean));
    const names = new Set(aliases.map(nameKey).filter((k): k is string => !!k));
    return all.find((k) => [...k.addresses].some((a) => addresses.has(a))) ?? all.find((k) => [...k.names].some((n) => names.has(n)));
  };
  const start: Known[] = [];
  for (const aliases of asked.only ?? asked.around ?? []) {
    const hit = find(aliases);
    if (!hit) missing.push(aliases[0] ?? '');
    else if (!start.includes(hit)) start.push(hit);
  }
  const kept = [...start];
  if (asked.around) {
    const hops = Math.max(0, Math.min(3, asked.hops ?? 1));
    let edge = start;
    for (let hop = 0; hop < hops && edge.length; hop += 1) {
      const next: Known[] = [];
      const reach = (k: Known) => {
        if (!kept.includes(k)) {
          kept.push(k);
          next.push(k);
        }
      };
      for (const at of edge) {
        // What it saw ...
        for (const n of at.visited ? namedBy(at.visited) : []) {
          const seen = ofNeighbor(n);
          const hit = all.find((k) => same(k, seen));
          if (hit) reach(hit);
        }
        // ... and what saw it.
        for (const other of all) {
          if (other === at || !other.visited) continue;
          if (namedBy(other.visited).some((n) => same(ofNeighbor(n), at))) reach(other);
        }
      }
      edge = next;
    }
  }
  return { picked: kept.map((k) => k.row), missing };
}
