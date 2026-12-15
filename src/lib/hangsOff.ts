/**
 * Hierarchy edges for devices that name the device they hang off.
 *
 * A crawl writes `switchPort` as the device and, where one is known, the
 * port: `LAB-CORE-SW1 Gi1/0/11`, `SW1 Port 4`, or `AP Lobby` alone for a
 * host behind a device on no port anything named. Either part can have a
 * space in it, so the device is not "everything before the last space": it
 * is the longest leading part that is the label or the hostname of a device
 * on the page. A name matching nothing yields nothing rather than a guess.
 */
import type { TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

export function hangsOffLinks(
  devices: readonly TopoNode[],
): { source: string; target: string; direction: 'reverse' }[] {
  // By label *and* by hostname: the label is whatever is drawn — often an
  // address, because that is what a sweep had to go on — while `switchPort`
  // names the device by the hostname the crawl learned.
  const byName = new Map<string, string>();
  for (const n of devices) {
    const d = n.data as DeviceNodeData;
    for (const name of [d.label, d.hostname]) {
      const key = name?.trim().toLowerCase();
      if (key && !byName.has(key)) byName.set(key, n.id);
    }
  }
  const out: { source: string; target: string; direction: 'reverse' }[] = [];
  for (const n of devices) {
    const where = (n.data as DeviceNodeData).switchPort?.trim().toLowerCase();
    if (!where) continue;
    // The whole of it first, then one word fewer each time.
    let switchId: string | undefined;
    for (let cut = where.length; cut > 0 && !switchId; cut = where.lastIndexOf(' ', cut - 1)) {
      const found = byName.get(where.slice(0, cut).trimEnd());
      if (found && found !== n.id) switchId = found;
    }
    if (!switchId) continue;
    // `reverse` means the source end is the way out, and the switch is.
    out.push({ source: switchId, target: n.id, direction: 'reverse' });
  }
  return out;
}
