/**
 * A crawled device's tables, as they are kept on its node.
 *
 * The crawl sends everything it read; the diagram keeps what an engineer looks
 * things up in — each port with its status, speed and VLAN mode, the VLANs,
 * the routes, and for spanning tree only the root and the ports not
 * forwarding — so a large switch does not carry every STP port row in the
 * project file.
 */
import type { CrawledDevice } from './ipc';
import { shortInterface } from './topology';
import type { DeviceInventory, InventoryPort, InventoryTable } from '../types/domain';

/** `[1,8,10,14,15,16]` as `1,8,10,14-16`. */
export function compressVlans(vlans: readonly number[]): string {
  const sorted = [...new Set(vlans)].sort((a, b) => a - b);
  const parts: string[] = [];
  for (let i = 0; i < sorted.length; ) {
    let j = i;
    while (j + 1 < sorted.length && sorted[j + 1] === sorted[j]! + 1) j++;
    parts.push(j > i + 1 ? `${sorted[i]}-${sorted[j]}` : j === i + 1 ? `${sorted[i]},${sorted[j]}` : `${sorted[i]}`);
    i = j + 1;
  }
  return parts.join(',');
}

const BLOCKED_STATES = new Set(['BLK', 'DIS', 'BKN']);
const BLOCKED_ROLES = new Set(['Altn', 'Back']);

export function inventoryOf(d: CrawledDevice, collectedAt: number): DeviceInventory | undefined {
  const routes = d.routes ?? [];
  const stp = d.spanningTree ?? [];
  const vlans = d.vlans ?? [];
  const ports = d.ports ?? [];
  const modes = new Map((d.portVlans ?? []).map((p) => [p.port, p]));
  // What the device was asked for and says it has none of. A reading cut
  // short says nothing of what it lacks.
  const none: InventoryTable[] = d.incomplete ? [] : [
    ...(d.emptyTables ?? []).filter((k) => (k === 'vlans' ? vlans : routes).length === 0),
    ...(d.spanningTreeOff && !stp.length ? ['spanningTree' as const] : []),
  ];
  // Counters come by full name (`GigabitEthernet0/1`), ports by short.
  const counters = new Map((d.counters ?? []).map((c) => [shortInterface(c.port).toLowerCase(), c]));
  // A device the run read carries the time it was read even where none of
  // its tables came back; one only a neighbour reported has no reading.
  if (!routes.length && !stp.length && !vlans.length && !ports.length && d.uptimeSeconds == null && d.reachedBy === 'reported') return undefined;
  return {
    collectedAt,
    ...(none.length ? { none } : {}),
    ...(d.uptimeSeconds != null ? { uptimeSeconds: d.uptimeSeconds } : {}),
    ports: ports.map((p): InventoryPort => {
      const m = modes.get(p.port);
      return {
        port: p.port,
        ...(p.description ? { description: p.description } : {}),
        status: p.status,
        ...(p.speed ? { speed: p.speed } : {}),
        ...(p.duplex ? { duplex: p.duplex } : {}),
        ...(m ? { mode: m.mode } : {}),
        ...(m?.vlan != null ? { vlan: m.vlan } : {}),
        // A trunk that carries nothing says so with an empty list; one whose
        // list was not read has none.
        ...(m && (m.trunkVlans.length || (m.mode === 'trunk' && m.carriesNone)) ? { trunkVlans: compressVlans(m.trunkVlans) } : {}),
        ...((): Partial<InventoryPort> => {
          const c = counters.get(shortInterface(p.port).toLowerCase());
          return c ? { errors: { input: c.inputErrors, crc: c.crc, output: c.outputErrors, collisions: c.collisions, resets: c.resets, drops: c.outputDrops } } : {};
        })(),
      };
    }),
    vlans: vlans.map((v) => ({ id: v.id, name: v.name })),
    routes: routes.map((r) => ({
      family: r.family,
      prefix: r.prefix,
      protocol: r.protocol,
      nextHops: r.nextHops,
      ...(r.interface ? { interface: r.interface } : {}),
    })),
    spanningTree: stp.map((i) => ({
      instance: i.instance,
      ...(i.vlan != null ? { vlan: i.vlan } : {}),
      ...(i.rootBridge ? { rootBridge: i.rootBridge } : {}),
      isRoot: i.isRoot,
      ...(i.rootPort ? { rootPort: i.rootPort } : {}),
      blocked: i.ports.filter((p) => BLOCKED_STATES.has(p.state) || BLOCKED_ROLES.has(p.role)).map((p) => p.port),
    })),
    ...(d.virtualAddresses?.length ? { virtualAddresses: d.virtualAddresses } : {}),
  };
}

/** Whether a reading holds none of the tables a device keeps, nor its uptime. */
export function holdsNoTables(inv: DeviceInventory | undefined): boolean {
  return !inv || (!inv.ports.length && !inv.vlans.length && !inv.routes.length && !inv.spanningTree.length && inv.uptimeSeconds == null);
}

/** When a run last read a device: its tables' time, a later reading
 *  that left them as they were, or the time of a table that is newer
 *  than the rest. */
export function lastReadOf(inv: DeviceInventory | undefined): number | null {
  if (!inv) return null;
  return Math.max(inv.collectedAt || 0, inv.readAt || 0, ...Object.values(inv.tableAt ?? {})) || null;
}

/** `5019180` as `58d 2h`. */
export function formatUptime(seconds: number): string {
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}
