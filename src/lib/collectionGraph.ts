/**
 * What a collection's graph holds besides cables.
 *
 * Most of its links are cables: a neighbour protocol heard the far end, a
 * forwarding table placed it, somebody entered it. Two things in it are
 * not, and anything that lists or counts links has to know. A link of kind
 * `default_route` joins a device to the next hop of its default route, the
 * way out, which nothing heard and nobody collected. A managed relation
 * says a controller administers a device and names no port at either end.
 * Both are shown for what they are, apart from the cables.
 */
import { t } from '../i18n';
import type { EndpointSource, TopologyEndpoint, TopologyEvidence, TopologyGraph, TopologyLink, TopologyManaged, TopologyNode } from './ipc';

/** Whether a link is a cable, as far as anything said. */
export function isCable(l: Pick<TopologyLink, 'kind'>): boolean {
  return l.kind !== 'default_route';
}

/** The graph's cables: every link but the ways out. */
export function cables(g: Pick<TopologyGraph, 'links'>): TopologyLink[] {
  return g.links.filter(isCable);
}

const ENDPOINT_SOURCES: readonly EndpointSource[] = ['mac_table', 'arp', 'wireless', 'device_list'];

/** How a host was placed, as one of the words this version knows. A graph
 *  from before the builder said reads as a forwarding table, which is all
 *  it placed hosts by then. A word from a later builder is `other`: never
 *  taken for a kind it is not. */
export function endpointSource(e: Pick<TopologyEndpoint, 'source'>): EndpointSource | 'other' {
  if (e.source === undefined || e.source === null) return 'mac_table';
  return ENDPOINT_SOURCES.find((s) => s === e.source) ?? 'other';
}

const names = (g: Pick<TopologyGraph, 'nodes'>) => {
  const by = new Map(g.nodes.map((n) => [n.id, n.name]));
  return (id: string) => by.get(id) ?? id;
};

export type WayOut = { device: string; port: string | null; address: string; evidence: TopologyEvidence[] };

/** Each way out: the device, the port its default route leaves by where
 *  its own tables say, and the next hop's address. */
export function waysOut(g: Pick<TopologyGraph, 'nodes' | 'links'>): WayOut[] {
  const name = names(g);
  return g.links
    .filter((l) => !isCable(l))
    .map((l) => ({ device: name(l.a.node), port: l.a.port, address: name(l.b.node), evidence: l.evidence }));
}

/** How a controller administers a device, in words. */
export function managedHow(kind: TopologyManaged['kind']): string {
  return kind === 'fortilink' ? t('collect.managed.fortilink') : t('collect.managed.controller');
}

export type ManagedRelation = { controller: string; device: string; kind: TopologyManaged['kind']; how: string; via: string | null; evidence: TopologyEvidence[] };

/** What each controller administers with no port named, by name. */
export function managedRelations(g: Pick<TopologyGraph, 'nodes' | 'managed'>): ManagedRelation[] {
  const name = names(g);
  return (g.managed ?? []).map((m) => ({ controller: name(m.controller), device: name(m.node), kind: m.kind, how: managedHow(m.kind), via: m.via, evidence: m.evidence }));
}

/** A node's kind as a person reads it. The builder's own word, except for
 *  the way out, whose word says nothing of what it is. */
export function nodeKindLabel(kind: TopologyNode['kind']): string {
  return kind === 'way_out' ? t('collect.nodeKind.way_out') : kind;
}

export type GraphSummary = { devices: number; links: number; both: number; inferred: number; l3: number; overlays: number; endpoints: number; waysOut: number; managed: number };

/** The graph's counts. A way out is no device of the network and its link
 *  no cable; a managed relation is neither. */
export function graphSummary(g: TopologyGraph): GraphSummary {
  const links = cables(g);
  return {
    devices: g.nodes.filter((n) => n.kind !== 'way_out').length,
    links: links.length,
    both: links.filter((l) => l.both_directions).length,
    inferred: links.filter((l) => l.kind === 'inferred_mac' || l.kind === 'fdb').length,
    l3: g.l3.length,
    overlays: g.overlays.length,
    endpoints: g.endpoints.length,
    waysOut: g.links.length - links.length,
    managed: (g.managed ?? []).length,
  };
}

/** The counts as one line, the ways out and managed devices named only
 *  where there are any. */
export function graphSummaryLine(g: TopologyGraph): string {
  const s = graphSummary(g);
  return [
    t('collect.topologySummary', {
      nodes: t('plural.device', { count: s.devices }),
      links: t('plural.link', { count: s.links }),
      both: s.both,
      inferred: s.inferred,
      l3: s.l3,
      overlays: s.overlays,
      endpoints: s.endpoints,
    }),
    ...(s.waysOut > 0 ? [t('collect.topologyWaysOut', { count: s.waysOut })] : []),
    ...(s.managed > 0 ? [t('collect.topologyManaged', { count: s.managed })] : []),
  ].join(', ');
}
