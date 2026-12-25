/**
 * What each device of a path is drawn as on a page made from the path: as
 * it is drawn on the diagram already, else as the run says it is. A path
 * goes through switches and firewalls as well as routers, and a page that
 * drew every step as a router said so of each.
 */
import { nodeIdsByName } from './diagnosisOverlay';
import type { CrawledDevice } from './ipc';
import { glyphFor } from './topology';
import type { TopoNode } from '../state/store';
import type { DeviceNodeData, DeviceType } from '../types/domain';

/** What a device is, by its name; nothing for one nobody drew or read. */
export type TypeOf = (hostname: string) => DeviceType | undefined;

export function drawnTypes(nodes: readonly TopoNode[], devices: readonly Pick<CrawledDevice, 'hostname' | 'class'>[]): TypeOf {
  const idsOf = nodeIdsByName(nodes);
  const byId = new Map(nodes.map((n) => [n.id, (n.data as DeviceNodeData).deviceType]));
  const read = new Map(devices.map((d) => [d.hostname.trim().toLowerCase(), d.class]));
  return (hostname) => {
    const drawn = idsOf(hostname)[0];
    if (drawn) return byId.get(drawn);
    const said = read.get(hostname.trim().toLowerCase());
    return said && said !== 'unknown' ? glyphFor(said, undefined) : undefined;
  };
}
