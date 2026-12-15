/**
 * Where the line that says one device manages another is drawn.
 *
 * A controller lists every device it manages, whether or not anything also
 * knows a cable to it. The relation is always said on the managed device
 * itself. The dashed line is for a managed device the page would otherwise
 * show joined to nothing: once a cable reaches it from anything on the
 * page, that cable shows how it joins the network and the line would only
 * be a second join beside it.
 *
 * What hangs off the managed device is not such a cable. A silent host or
 * an unmanaged switch placed under the port it was learned on is drawn from
 * the device down to it, and says nothing of where the device itself is
 * plugged in.
 */
import type { TopoEdge } from '../state/store';
import type { LinkData } from '../types/domain';

/** Whether a link on the page stands for a cable: not a layer-3 hop, an
 *  overlay, a relation or a note's leader. */
export function isCableLink(data: Partial<LinkData> | undefined): boolean {
  return !data?.layer3 && !data?.overlay && !data?.relation && data?.kind !== 'leader';
}

/**
 * The devices a cable reaches, by node id.
 *
 * `hangsOff` says whether a node is something placed under the port it was
 * learned on. A cable drawn from a device to such a node counts for the
 * node and not for the device.
 */
export function devicesWithACable(
  edges: Iterable<Pick<TopoEdge, 'source' | 'target' | 'data'>>,
  hangsOff: (nodeId: string) => boolean,
): Set<string> {
  const out = new Set<string>();
  for (const e of edges) {
    if (!isCableLink(e.data as Partial<LinkData> | undefined) || e.source === e.target) continue;
    out.add(e.target);
    if (!hangsOff(e.target)) out.add(e.source);
  }
  return out;
}
