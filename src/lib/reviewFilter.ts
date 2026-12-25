/**
 * What of a crawl reaches the review.
 *
 * The ticks in the results table decide which crawled devices are placed. A
 * node is wanted when any identity it carries — its MAC, any of its
 * addresses, or its name — is one a ticked row carries too, and a chassis
 * split out of a pair is wanted when its pair is; a link is kept only when
 * both its ends will be on the page. A change that is only told (to the
 * report above the review) never reaches it.
 */
import type { Change } from './reconcile';
import { identitiesOfNode, identity } from './topology';
import type { TopoEdge, TopoNode } from '../state/store';

/**
 * The identities the ticked rows carry: each row's address, and its name.
 *
 * Identity is the thing both sides already agree on: `identity()` is what
 * the topology keys devices by, and `identitiesOfNode` is its inverse. A
 * row key (a hostname) matched against a node's drawn label agrees only
 * while a device has a name: one the crawl reached and could not name was
 * dropped after the topology had placed it.
 *
 * A name that two rows of the table share at different addresses is two
 * devices' name, and says nothing about which of them is ticked: only
 * their addresses are carried. With the name carried too, ticking one
 * drew both. `table` is every row, ticked or not, since the one left
 * unticked is what makes the name ambiguous.
 */
export function keptIdentities(
  ticked: readonly { name: string; address: string }[],
  table: readonly { name: string; address: string }[] = ticked,
): Set<string> {
  const addressesOf = new Map<string, Set<string>>();
  for (const r of table) {
    const name = identity(r.name, r.address);
    if (!name.startsWith('n:')) continue;
    addressesOf.set(name, (addressesOf.get(name) ?? new Set()).add(r.address.trim()));
  }
  const keep = new Set<string>();
  for (const r of ticked) {
    const name = identity(r.name, r.address);
    const address = r.address.trim();
    if (!(name.startsWith('n:') && (addressesOf.get(name)?.size ?? 0) > 1)) keep.add(name);
    if (address) keep.add(`a:${address}`);
  }
  keep.delete('a:');
  return keep;
}

export function wantedNode(n: TopoNode, keep: ReadonlySet<string>): boolean {
  // A silent device — or the unmanaged switch inferred in front of
  // several — is not a row in the table and so never matched a tick; the
  // filter dropped all of them while the button said "+ 49". They reach the
  // topology only when their own section was open and they were chosen
  // there, which is the decision.
  const tags = ((n.data as { tags?: string[] } | undefined)?.tags ?? []);
  if (tags.includes('attached')) return true;
  // A chassis split out of a pair goes where its pair goes. The pair is
  // one row in the table, under one name at one address; its second
  // chassis has no address and a name of its own, so nothing a ticked row
  // carried ever matched it, and it was dropped with the link between the
  // two and every link on its ports.
  const pair = (n.data as { stackSplit?: boolean; stackPair?: string } | undefined);
  if (pair?.stackSplit && pair.stackPair && keep.has(pair.stackPair)) return true;
  return keep.size === 0 || identitiesOfNode(n).some((k) => keep.has(k));
}

/**
 * What joins the devices ticked and is no row of the table: an unmanaged
 * switch that several of them are plugged into, known only by that. It
 * could not be ticked, and without it the devices behind it stood loose,
 * with nothing said of why. Wanted where two or more of what it joins are, or
 * are on the page already.
 */
function joining(topo: { nodes: readonly TopoNode[]; edges?: readonly TopoEdge[] }, drawn: ReadonlySet<string>, keep: ReadonlySet<string>, listed: ReadonlySet<string>): Set<string> {
  const wanted = new Set(topo.nodes.filter((n) => wantedNode(n, keep)).map((n) => n.id));
  const joins = new Map<string, Set<string>>();
  for (const e of topo.edges ?? []) {
    for (const [at, far] of [[e.source, e.target], [e.target, e.source]] as const) {
      if (wanted.has(far) || drawn.has(far)) joins.set(at, (joins.get(at) ?? new Set()).add(far));
    }
  }
  return new Set(topo.nodes
    .filter((n) => !wanted.has(n.id) && (joins.get(n.id)?.size ?? 0) >= 2 && !identitiesOfNode(n).some((k) => listed.has(k)))
    .map((n) => n.id));
}

/** Every identity the table's rows carry, ticked or not. */
export function listedIdentities(table: readonly { name: string; address: string }[]): Set<string> {
  return new Set(table.flatMap((r) => [identity(r.name, r.address), ...(r.address.trim() ? [`a:${r.address.trim()}`] : [])]));
}

export function reviewable(
  changes: readonly Change[],
  page: { nodes: readonly { id: string }[] },
  topo: { nodes: readonly TopoNode[]; edges?: readonly TopoEdge[] },
  keep: ReadonlySet<string>,
  listed: ReadonlySet<string> = new Set(),
): Change[] {
  const between = listed.size > 0 ? joining(topo, new Set(page.nodes.map((n) => n.id)), keep, listed) : new Set<string>();
  const wanted = (n: TopoNode) => wantedNode(n, keep) || between.has(n.id);
  const lands = (id: string) =>
    page.nodes.some((n) => n.id === id) || topo.nodes.some((n) => n.id === id && wanted(n));
  return changes
    // What is only told, above the review, is nothing to accept or reject.
    .filter((c) => !c.reportOnly)
    .filter((c) => !(c.kind === 'added' && c.subject === 'device' && c.addNodes?.some((n) => !wanted(n))))
    // A link to a device left unticked in the table has nowhere to land.
    //
    // **both** ends, which this used to check only for the source.
    .filter((c) => {
      if (c.kind !== 'added' || c.subject !== 'link') return true;
      return !c.addEdges?.some((e) => !lands(e.source) || !lands(e.target));
    })
    // Nor has a change to a device that will not be on the page: the
    // location a left-out device reported.
    .filter((c) => c.kind !== 'changed' || !c.patch || lands(c.patch.id));
}
