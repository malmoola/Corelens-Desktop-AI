/**
 * What listing a range among a crawl's subnets does.
 *
 * A crawl follows a private address by itself and a public one only where
 * a listed subnet names it, so a public range in the list is not a
 * boundary: it is permission to log in to whatever is there, a provider's
 * routers included. The ranges below are the ones both engines hold to
 * when they decide whether a neighbour is followed.
 */
import { t } from '../i18n';
import { parseCidr } from './ipam';

type Block = { network: number; prefix: number };

const block = (cidr: string): Block => parseCidr(cidr) as Block;

/** Followed wherever they are named: RFC 1918 and the shared range of RFC 6598. */
const PRIVATE: readonly Block[] = ['10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '100.64.0.0/10'].map(block);

/** Never followed, listed or not: the unspecified address, loopback,
 *  link-local, multicast and the broadcast address. */
const NEVER: readonly Block[] = ['0.0.0.0/32', '127.0.0.0/8', '169.254.0.0/16', '224.0.0.0/4', '255.255.255.255/32'].map(block);

const within = (inner: Block, outer: Block): boolean => {
  if (inner.prefix < outer.prefix) return false;
  const size = 2 ** (32 - outer.prefix);
  return Math.floor(inner.network / size) * size === outer.network;
};

/**
 * `private`: every address of the range is one a crawl follows unasked.
 * `public`: the range holds addresses a crawl logs in to only because the
 * range is listed. `unfollowed`: nothing in it is ever followed. Null for
 * text that is not an IPv4 range.
 */
export type SubnetReach = 'private' | 'public' | 'unfollowed';

export function subnetReach(cidr: string): SubnetReach | null {
  const parsed = parseCidr(cidr);
  if (!parsed) return null;
  if (PRIVATE.some((p) => within(parsed, p))) return 'private';
  if (NEVER.some((n) => within(parsed, n))) return 'unfollowed';
  return 'public';
}

/** Whether listing the range lets a crawl log in to public addresses. */
export const isPublicRange = (cidr: string): boolean => subnetReach(cidr) === 'public';

/** What a range among the limits says under its row when it holds public
 *  addresses: a crawl logs in to those only where a listed range names
 *  them, so the row is permission rather than a boundary. Under the
 *  collector the permission is for a neighbour there, and not for an
 *  address that only answered a scan of the range; the classic crawler
 *  logs in to what answers its scan. */
export const publicRangeNote = (subnet: string, engine: 'collector' | 'classic'): string | null =>
  (isPublicRange(subnet) ? t(engine === 'collector' ? 'discover.publicRangeNoteCollector' : 'discover.publicRangeNote') : null);
