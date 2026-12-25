/**
 * What to put in the discovery form, from what the project already knows
 *
 * A scan of an
 * estate that is already drawn should not start on an empty form: the project
 * holds the subnets (the register) and the addresses of the devices on
 * the diagram, and between them they are a better first guess than anything
 * typed from memory.
 *
 * **Proposed, never applied.** This returns suggestions; the form offers them
 * behind a button. A scan reaches out to real equipment and stays something
 * the operator starts deliberately — nothing here begins one.
 */
import { t } from '../i18n';
import { buildIpam, type IpamState } from './ipam';
import { allNodes } from './pages';
import { subnetReach } from './subnetReach';
import { parseCidr } from './dryRun';
import type { ProjectDocument, TopoNode } from '../state/store';
import type { DeviceNodeData, DeviceType } from '../types/domain';

/**
 * Device classes worth starting a crawl from, best first.
 *
 * A crawl walks neighbours, so where it starts decides what it finds: from a
 * core switch it reaches the estate, from a printer it reaches nothing. The
 * order is the order an engineer would pick by hand.
 */
const SEED_ORDER: readonly DeviceType[] = [
  'core-switch',
  'l3-switch',
  'distribution-switch',
  'router',
  'firewall',
  'access-switch',
  'l2-switch',
  'wireless-controller',
];

const rank = (type: DeviceType | undefined): number => {
  const at = SEED_ORDER.indexOf(type as DeviceType);
  return at < 0 ? SEED_ORDER.length : at;
};

export interface DiscoverySuggestion {
  /** Addresses to start from, best first. */
  seeds: string[];
  /** Subnets the crawl should stay inside: the project's private ranges. */
  subnets: string[];
  /** The project's public ranges, which are not proposed: in the limits a
   *  public range is not a boundary but leave to log in to whatever is
   *  there. Named so the form can say what it left out. */
  publicSubnets: string[];
  /** Devices with an address that is not IPv4, or none at all — said out loud
   *  so a short list of seeds does not look like a mistake. */
  skipped: number;
}

/** The most an estate needs to be reached: past this it is a list nobody
 *  reads, and a crawl from ten switches has already found the rest. */
const MOST_SEEDS = 10;

export function discoverySuggestions(doc: ProjectDocument, most = MOST_SEEDS): DiscoverySuggestion {
  const model = buildIpam(allNodes(doc), doc.ipam as IpamState | undefined);

  // Subnets: what the register holds, which is the declared ones plus every
  // block a connected route or an address implies. In address order, as the
  // register shows them. An edge firewall's WAN ports are connected routes
  // too, and a crawl follows a public address only where a listed subnet
  // names it: proposing those would offer the estate's login to the
  // provider's routers. A range nothing is ever followed in (link-local,
  // loopback, multicast) limits nothing and is left out as well.
  const subnets: string[] = [];
  const publicSubnets: string[] = [];
  for (const b of model.blocks) {
    const reach = subnetReach(b.cidr);
    if (reach === 'private') subnets.push(b.cidr);
    else if (reach === 'public') publicSubnets.push(b.cidr);
  }
  // A block inside another one offered (a loopback /32, a point-to-point /31
  // inside the site's range) limits nothing the wider one does not, and only
  // makes the list longer.
  const offered = withoutCovered(subnets);
  const publicOffered = withoutCovered(publicSubnets);

  const candidates: { address: string; rank: number; crawled: boolean; label: string }[] = [];
  let skipped = 0;
  for (const n of allNodes(doc) as TopoNode[]) {
    if (n.type !== 'device') continue;
    const d = (n.data ?? {}) as Partial<DeviceNodeData>;
    const at = rank(d.deviceType);
    if (at === SEED_ORDER.length) continue;
    const address = d.addresses?.find((a) => a.isPrimary && a.address.trim())?.address
      ?? d.addresses?.find((a) => a.address.trim())?.address;
    if (!address) {
      skipped += 1;
      continue;
    }
    candidates.push({
      address: address.trim(),
      rank: at,
      // A device a crawl has already reached is known to answer, which makes
      // it a better seed than one nobody has tried.
      crawled: Boolean(d.discoveredVia),
      label: String(d.label ?? n.id),
    });
  }

  candidates.sort(
    (a, b) => a.rank - b.rank || Number(b.crawled) - Number(a.crawled) || a.label.localeCompare(b.label),
  );

  const seeds: string[] = [];
  for (const c of candidates) {
    if (seeds.includes(c.address)) continue;
    seeds.push(c.address);
    if (seeds.length >= most) break;
  }

  return { seeds, subnets: offered, publicSubnets: publicOffered, skipped };
}

type Block = { network: number; prefix: number };

const blockOf = (text: string): Block | null => parseCidr(text.trim());
const endOf = (b: Block): number => b.network + 2 ** (32 - b.prefix);

/**
 * Which of `blocks` no other one of them holds, by index; of two equal
 * ones the first. A row that is no block (`null`: empty, half typed) is
 * held by nothing and stays.
 *
 * Each row is read once and the rows are walked once in address order,
 * wider first: two blocks either nest or do not touch, so a block is held
 * by another exactly when it lies inside the last one kept. A project of
 * some thousands of subnets is sorted, not compared pair by pair.
 */
function outermost(blocks: readonly (Block | null)[]): Set<number> {
  const kept = new Set<number>();
  const ordered: { at: number; block: Block }[] = [];
  blocks.forEach((block, at) => {
    if (block) ordered.push({ at, block });
    else kept.add(at);
  });
  ordered.sort((a, b) => a.block.network - b.block.network || a.block.prefix - b.block.prefix || a.at - b.at);
  let last: Block | null = null;
  for (const { at, block } of ordered) {
    if (last && block.network < endOf(last)) continue;
    kept.add(at);
    last = block;
  }
  return kept;
}

/** The list without a block another one in it already holds; the first of
 *  two equal ones stays. */
function withoutCovered(list: readonly string[]): string[] {
  const kept = outermost(list.map(blockOf));
  return list.filter((_, at) => kept.has(at));
}

/**
 * The form's subnets with `found` added: every row already there stays as
 * it is (typed by hand, or half typed), and a found one is added only where
 * no row there, and no other found one, already covers it.
 */
export function withSubnetsAdded(rows: readonly string[], found: readonly string[]): string[] {
  // The rows' blocks that no other row holds: they do not touch one
  // another, so in address order the one that could hold a found block is
  // the last that begins at or before it.
  const rowBlocks = rows.map(blockOf);
  const wide = [...outermost(rowBlocks)]
    .map((at) => rowBlocks[at])
    .filter((b): b is Block => b != null)
    .sort((a, b) => a.network - b.network);
  const held = (c: Block): boolean => {
    let low = 0;
    let high = wide.length - 1;
    let at = -1;
    while (low <= high) {
      const mid = (low + high) >> 1;
      if (wide[mid]!.network <= c.network) { at = mid; low = mid + 1; } else high = mid - 1;
    }
    const row = at < 0 ? undefined : wide[at];
    return row !== undefined && row.prefix <= c.prefix && c.network < endOf(row);
  };
  const foundBlocks = found.map(blockOf);
  const offered = outermost(foundBlocks);
  const adding = found.filter((_, at) => {
    const block = foundBlocks[at];
    return offered.has(at) && !(block && held(block));
  });
  return [...rows, ...adding];
}

/** What a fill put into the form, and the form after it. */
export interface Filled {
  seed: string;
  subnets: string[];
  /** What was not there before: the seeds and the subnets the fill added. */
  added: { seeds: number; subnets: number };
}

/**
 * The form's seeds and subnets with what the project offers put in: a seed
 * already typed is not typed again, and a subnet a row already covers is
 * not added. Counted, so that what the form says afterwards is what went
 * in and not what the project holds.
 */
export function filledFrom(seed: string, subnets: readonly string[], found: DiscoverySuggestion): Filled {
  const typed = seed.split(/[\s,;]+/).filter(Boolean);
  const fresh = [...new Set(found.seeds)].filter((s) => !typed.includes(s));
  const next = withSubnetsAdded(subnets, found.subnets);
  return {
    // Seeds typed stay as they were typed where nothing is added to them.
    seed: found.seeds.length ? [...new Set([...typed, ...found.seeds])].join(', ') : seed,
    subnets: next,
    added: { seeds: fresh.length, subnets: next.length - subnets.length },
  };
}

/** The most left-out ranges a status line names before it counts the rest. */
const MOST_NAMED = 3;

/**
 * What the form says after filling itself from `found`: what went in, and
 * the public ranges that did not, by name, with the way to add one. A
 * public range already among `listed` (the form's subnets before the fill)
 * was put there by hand and is not reported as left out. `added` is what
 * the fill put in that was not there: pressed a second time it adds
 * nothing, and says so instead of counting the project again.
 */
export function fillSummary(
  found: DiscoverySuggestion,
  listed: readonly string[] = [],
  added: Filled['added'] = { seeds: found.seeds.length, subnets: found.subnets.length },
): string {
  const leftOut = found.publicSubnets.filter((c) => !listed.includes(c));
  const more = leftOut.length - MOST_NAMED;
  const ranges = leftOut.slice(0, MOST_NAMED).join(', ') + (more > 0 ? t('discover.fillPublicMore', { count: more }) : '');
  const publicNote = leftOut.length ? ` ${t('discover.fillPublicLeftOut', { count: leftOut.length, ranges })}` : '';
  if (!found.seeds.length && !found.subnets.length) {
    return (leftOut.length ? t('discover.fillNothingPrivate') : t('discover.fillNothing')) + publicNote;
  }
  if (!added.seeds && !added.subnets) return t('discover.fillNothingNew') + publicNote;
  return t('discover.fillDone', {
    seeds: t('plural.seed', { count: added.seeds }),
    subnets: t('plural.subnet', { count: added.subnets }),
  }) + publicNote;
}
