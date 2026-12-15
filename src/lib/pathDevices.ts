/**
 * A crawl's result as the path engine reads it: each device's addresses,
 * routing tables, overlay, translations, the MAC behind each address it
 * learned and who is cabled to each of its interfaces.
 */
import type { CrawledDevice, CrawlResult } from './ipc';
import { cabledNeighbours } from './neighbourKinds';
import type { PathDevice } from './pathTrace';

/**
 * A crawled device's overlay, as the path engine wants it.
 *
 * `undefined` when the device is not a tunnel endpoint or the run did not ask
 * — which is different from a VTEP with no segments, and the engine treats it
 * as such.
 */
function vtepFrom(overlay: CrawledDevice['overlay']): PathDevice['vtep'] {
  if (!overlay?.vtep || overlay.segments.length === 0) return undefined;
  // A type-5 route names a prefix behind a VTEP; a type-2 names one host. The
  // prefix is what lets the engine decide an address is in this segment.
  const prefixFor = (vni: number) =>
    overlay.learned.find((r) => r.routeType === 5 && r.vni === vni && r.address)?.address ?? null;
  return {
    address: overlay.vtep,
    segments: overlay.segments.map((s) => ({ vni: s.vni, vlan: s.vlan, prefix: prefixFor(s.vni) })),
  };
}

/** A crawl's devices, as the engine wants them. */
export function asPathDevices(result: CrawlResult | null): PathDevice[] {
  return (result?.devices ?? []).map((d) => ({
    hostname: d.hostname,
    addresses: [
      ...(d.addresses ?? []).map((a) => ({ ip: a.ip, interface: a.interface })),
      // The address it was actually reached on may not be in the list.
      ...(d.address ? [{ ip: d.address, interface: null }] : []),
    ],
    // `undefined` means never collected, and the engine says so in its own
    // words. A crawl always stores the list, empty where nothing was read: a
    // device reached over SNMP, a platform with no route command, a command
    // refused, a run with Routing table unticked. A device that forwards
    // holds at least the route to its own subnet, so a list with nothing in
    // it is one that was not read; passed on as a table, it was traced as a
    // device with no route, "not even a default", that drops the packet.
    routes: d.routes?.length
      ? d.routes.map((r) => ({
          family: r.family,
          prefix: r.prefix,
          protocol: r.protocol,
          nextHops: r.nextHops ?? [],
          interface: r.interface,
          distance: r.distance,
          metric: r.metric,
          // Where the next hop is resolved, and whether the route
          // crosses the overlay. Both are the device's own words.
          nextHopVrf: r.nextHopVrf,
          segmentId: r.segmentId,
        }))
      : undefined,
    // Per-VRF tables, so a VRF is answered from its own routes.
    vrfRoutes: d.vrfRoutes
      ? Object.fromEntries(
          Object.entries(d.vrfRoutes).map(([name, rows]) => [
            name,
            rows.map((r) => ({
              family: r.family, prefix: r.prefix, protocol: r.protocol,
              nextHops: r.nextHops ?? [], interface: r.interface,
              distance: r.distance, metric: r.metric,
              nextHopVrf: r.nextHopVrf, segmentId: r.segmentId,
            })),
          ]),
        )
      : undefined,
    // The things that change where traffic goes without routing it —
    // a translation, a virtual address, an L2 extension across a fabric.
    //
    // A crawl fills `overlay` in the shape the fabric printed; the
    // engine wants a VTEP address and the segments behind it. The prefix on
    // each segment comes from the EVPN type-5 routes learned for that VNI —
    // which is what says *which addresses* are behind a remote VTEP rather
    // than only that the VNI is shared.
    vtep: d.vtep ?? vtepFrom(d.overlay),
    nat: d.nat,
    vips: d.vips,
    // So a hop can say a policy was not evaluated.
    policyRoutes: d.policyRoutes,
    // OTV, and the MAC behind each address this device learned, so
    // a destination on an extended VLAN can be sent to the edge owning it.
    otv: d.otv ?? undefined,
    macs: Object.fromEntries((d.attached ?? []).filter((a) => a.address).map((a) => [a.address as string, a.mac.toLowerCase().replace(/[^0-9a-f]/g, '')])),
    // Who is on the other end of each interface, as far as anything heard.
    // The next hop of a default route is not one of them: it is an address
    // the routing table already gives, and listed here it would stand for
    // whoever is cabled to that interface.
    neighbours: cabledNeighbours(d).map((n) => ({
      localInterface: n.localInterface,
      name: n.shortName || n.deviceId,
    })),
  }));
}
