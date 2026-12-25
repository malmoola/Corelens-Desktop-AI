/**
 * Whether a link a run found is one the page already shows.
 *
 * Two readings of one cable do not always write it alike. A run that was
 * stopped before it read which ports are bundled reports a port-channel's
 * member ports, one by one; one that read a single end of a port-channel
 * knows the bundle's name there and only the ports of the other end; and
 * one engine names the port a default route leaves by where the other
 * leaves it out. Compared by the text of their ports alone, each of those
 * is another link, drawn beside the one it is.
 *
 * What a run did not read says nothing, so a port it does not name is
 * unknown and not different. What it did read stands: a device whose
 * bundles were read, and which does not list a port in one, has that port
 * out of the bundle an earlier run drew. And two port-channels of one device
 * are two links, though both end on a port-channel of one name: one drawn
 * device can stand for a pair whose units each number their own.
 *
 * Pure, and about the two ends of one pair of devices only.
 */
import type { LinkData } from '../types/domain';
import { portKey, shortInterface } from './shortInterface';

/** One end of a link a run found. */
export interface FoundEnd {
  /** The node it lands on. */
  node: string;
  /** The port, or the port-channel where the port is in one. Empty where
   *  nothing named it: also at the end of a port-channel only the other
   *  end's device named, whose own name for it is not known. */
  port: string;
  /** The member ports at this end, where the link is a port-channel. */
  members: readonly string[];
  /** Whether this run read which of the device's ports are bundled. */
  bundlesRead: boolean;
}

export interface FoundLink {
  a: FoundEnd;
  b: FoundEnd;
  /** The far end is the next hop of a default route. */
  wayOut?: boolean;
}

export interface DrawnLink {
  id: string;
  source: string;
  target: string;
  data?: Partial<LinkData>;
}

/**
 * How a drawn link stands to a found one:
 * - `same`: one link, whose ports may be written differently;
 * - `whole`: the drawn one is the port-channel the found cable is a member of;
 * - `member`: the drawn one is a member cable of the port-channel found.
 */
export type Standing = 'same' | 'whole' | 'member';

const BUNDLE_PORT = /^(port-?channel|po|bundle-ether|be|ae|bond|lag|lg|trk|eth-trunk|bridge-aggregation|bagg)[\s.-]?\d/i;
const BUNDLE_NOTE = /\d+ bundled ports?: ([^\n—]+)/;

/** A port as any table writes it, to compare by. */
const plain = portKey;

/** The member ports a drawn port-channel keeps for one end. One drawn
 *  before each end's were kept has them in its note, which does not say
 *  whose they are: they are then either end's. */
export function membersDrawn(data: Partial<LinkData> | undefined, end: 'source' | 'target'): string[] {
  const kept = data?.bundle?.[end];
  if (data?.bundle) return kept ?? [];
  const noted = BUNDLE_NOTE.exec(data?.notes ?? '')?.[1];
  return noted ? noted.split(',').map((p) => p.trim()).filter(Boolean) : [];
}

/** Whether a drawn link is a port-channel, as the run that drew it had it. */
export const isBundle = (data: Partial<LinkData> | undefined): boolean => Boolean(data?.bundle) || BUNDLE_NOTE.test(data?.notes ?? '');

type EndStanding = 'same' | 'member' | 'whole' | 'unknown' | 'differ';

function endStanding(drawn: string, drawnMembers: readonly string[], drawnBundled: boolean, found: FoundEnd, foundBundled: boolean): EndStanding {
  const [d, f] = [plain(drawn), plain(found.port)];
  if (d && d === f) return 'same';
  if (d && found.members.some((m) => plain(m) === d)) return 'member';
  if (f && drawnMembers.some((m) => plain(m) === f)) return found.bundlesRead ? 'differ' : 'whole';
  if (!d || !f) return 'unknown';
  // One names a port-channel and the other a port, and nothing read says
  // whether the port is in it.
  const drawnIsBundle = BUNDLE_PORT.test(d) || drawnBundled;
  const foundIsBundle = BUNDLE_PORT.test(f) || foundBundled;
  return drawnIsBundle !== foundIsBundle && !(drawnIsBundle && found.bundlesRead) ? 'unknown' : 'differ';
}

const shares = (a: readonly string[], b: readonly string[]): boolean => a.some((x) => b.some((y) => plain(x) === plain(y)));

/** Whether several drawn port-channels that could each be the one found are
 *  links of their own: at one device they carry different names. Which of
 *  them was found is then not known. */
export function severalLinks(drawn: readonly DrawnLink[], node: string): boolean {
  const names = drawn.map((d) => [d.source === node ? d.data?.sourcePortLabel : d.data?.targetPortLabel, d.source === node ? d.data?.targetPortLabel : d.data?.sourcePortLabel].map(plain));
  return [0, 1].some((i) => new Set(names.map((n) => n[i]).filter(Boolean)).size > 1);
}

/** How `drawn` stands to `found`, or null where it is another link. */
export function standingOf(drawn: DrawnLink, found: FoundLink): Standing | null {
  const straight = drawn.source === found.a.node && drawn.target === found.b.node;
  const turned = drawn.source === found.b.node && drawn.target === found.a.node;
  if (!straight && !turned) return null;
  const data = drawn.data;
  // The way out is one link a device: whichever port it leaves by, or none named.
  if (found.wayOut || data?.relation === 'wayOut') return found.wayOut && data?.relation === 'wayOut' ? 'same' : null;
  if (data?.layer3 || data?.overlay || data?.relation || data?.kind === 'leader') return null;
  const [atSource, atTarget] = straight ? [found.a, found.b] : [found.b, found.a];
  const foundBundled = found.a.members.length > 0 || found.b.members.length > 0;
  const drawnBundled = isBundle(data);
  const ends = [
    endStanding(data?.sourcePortLabel ?? '', membersDrawn(data, 'source'), drawnBundled, atSource, foundBundled),
    endStanding(data?.targetPortLabel ?? '', membersDrawn(data, 'target'), drawnBundled, atTarget, foundBundled),
  ];
  // An end one of the two left unnamed is known by its member ports: the
  // same end where each has one port the other has, since a port is in one
  // port-channel, and another where they have none in common. Two runs that
  // each read one end of a port-channel share no name for it, only these.
  // The ports a note has may be either end's, and say only that it is.
  if (foundBundled) {
    [atSource, atTarget].forEach((e, i) => {
      const had = membersDrawn(data, i === 0 ? 'source' : 'target');
      if (ends[i] !== 'unknown' || !had.length || !e.members.length) return;
      if (shares(had, e.members)) ends[i] = 'same';
      else if (data?.bundle) ends[i] = 'differ';
    });
  }
  const is = (s: EndStanding) => ends.includes(s);
  if (ends.every((e) => e === 'same')) return 'same';
  if (foundBundled && is('same')) {
    const at = ends.indexOf('differ');
    if (at < 0) return 'same';
    // Named at one end, and otherwise at the other: the link only where its
    // ports there are some of the same, or where the name drawn there was
    // the near end's, which is how a far end nobody had read was once drawn.
    const [there, here] = at === 0 ? [atSource, atTarget] : [atTarget, atSource];
    const side = at === 0 ? 'source' : 'target';
    if (data?.bundle) return shares(membersDrawn(data, side), there.members) ? 'same' : null;
    const noted = membersDrawn(data, side);
    const nearName = plain(data?.sourcePortLabel) === plain(data?.targetPortLabel);
    return nearName && (noted.length === 0 || shares(noted, here.members) || shares(noted, there.members)) ? 'same' : null;
  }
  if (is('differ')) return null;
  if (foundBundled) return is('member') ? 'member' : null;
  if (is('whole')) return 'whole';
  if (!is('same')) return null;
  return drawnBundled ? 'whole' : 'same';
}

/** The member ports of a found port-channel as its drawn link keeps them.
 *  An end whose own table was not read is known only by the ports the other
 *  end hears: what an earlier run read of it stays with it. */
export function membersLearned(drawn: DrawnLink, found: FoundLink): { source: string[]; target: string[] } {
  const [atSource, atTarget] = drawn.source === found.a.node ? [found.a, found.b] : [found.b, found.a];
  const kept = (side: 'source' | 'target', at: FoundEnd): string[] => {
    const had = drawn.data?.bundle?.[side] ?? [];
    return !at.port && had.length && drawn.data?.[side === 'source' ? 'sourcePortLabel' : 'targetPortLabel'] ? had : [...at.members];
  };
  return { source: kept('source', atSource), target: kept('target', atTarget) };
}

/** The ports the found link names, onto the drawn link's two ends: what is
 *  new, or null where it says nothing the drawn one does not. */
export function portsLearned(drawn: DrawnLink, found: FoundLink): { sourcePortLabel: string; targetPortLabel: string } | null {
  const [atSource, atTarget] = drawn.source === found.a.node ? [found.a, found.b] : [found.b, found.a];
  const was = { sourcePortLabel: drawn.data?.sourcePortLabel ?? '', targetPortLabel: drawn.data?.targetPortLabel ?? '' };
  const now = {
    sourcePortLabel: plain(atSource.port) && plain(atSource.port) !== plain(was.sourcePortLabel) ? shortInterface(atSource.port) : was.sourcePortLabel,
    targetPortLabel: plain(atTarget.port) && plain(atTarget.port) !== plain(was.targetPortLabel) ? shortInterface(atTarget.port) : was.targetPortLabel,
  };
  return now.sourcePortLabel === was.sourcePortLabel && now.targetPortLabel === was.targetPortLabel ? null : now;
}
