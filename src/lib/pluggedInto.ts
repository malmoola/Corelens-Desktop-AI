/**
 * What a device is plugged into, as the inspector's Status tab lists it.
 *
 * Its cables: the device at the far end of each, with the far port where
 * one is named. A line that is not a cable is left out, because "plugged
 * into" is a statement about a socket: a routed hop, a tunnel, a note's
 * leader, and the two lines a crawl draws from something other than a
 * neighbour's word: who manages a device over the network, and the next
 * hop of a default route.
 */
import type { LinkData } from '../types/domain';

interface PageLike {
  nodes: readonly { id: string; data?: unknown }[];
  edges: readonly { source: string; target: string; data?: unknown }[];
}

export function pluggedInto(nodeId: string, pages: readonly PageLike[]): string[] {
  const plugged: string[] = [];
  for (const page of pages) {
    const label = new Map(page.nodes.map((n) => [n.id, String((n.data as { label?: string } | undefined)?.label ?? '')]));
    for (const e of page.edges) {
      const ld = (e.data ?? {}) as Partial<LinkData>;
      if (ld.kind === 'leader' || ld.layer3 || ld.overlay || ld.relation) continue;
      if (e.source === nodeId) plugged.push(`${label.get(e.target) ?? '?'}${ld.targetPortLabel ? ` ${ld.targetPortLabel}` : ''}`);
      else if (e.target === nodeId) plugged.push(`${label.get(e.source) ?? '?'}${ld.sourcePortLabel ? ` ${ld.sourcePortLabel}` : ''}`);
    }
  }
  return plugged;
}
