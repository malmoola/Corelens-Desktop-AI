/**
 * What a crawl or a ping sweep saw, written into the register.
 *
 * `buildIpam` reads addresses off the devices **drawn on the diagram**, so a
 * device nobody drew contributes nothing to the register. That is most of what
 * a crawl finds: one FortiSwitch contributed thirty-five MACs and one
 * FortiGate forty-six DHCP leases, and none of it was drawn. The register
 * therefore answered "which subnets are in use" from what somebody had
 * remembered to draw rather than from the network.
 *
 * This reads the whole crawl — every device's own addresses, and everything
 * those devices learned on their ports, which is where the ARP tables, MAC
 * tables and DHCP leases have already been merged. A collection run's
 * topology is kept as a crawl and reads the same way. A kept ping sweep adds
 * every address that answered it, with the MAC where it was on this segment.
 *
 * **Observed is not intended, and the register keeps knowing the difference**.
 * An ingested address says a device answered there; it does not say
 * anyone allocated it. Nothing here writes to a DHCP or DNS server, and
 * nothing is ever auto-released: an address that stops answering is something
 * to report, never something to recycle.
 *
 * Like the CSV import, this **plans** rather than applies. An address the
 * register already holds is counted and left alone — re-importing a crawl must
 * not overwrite what somebody typed.
 */
import { t } from '../i18n';
import type { CrawlResult } from './ipc';
import type { IpamEntry } from './ipam';
import { spanOf, toAddress, toValue, type AssignmentType } from './ipam';
import { virtualRouterOf } from './attached';
import { virtualAssignment, virtualName } from './virtualAddress';

/** What heard an address: a crawl (a collection run's topology is kept as
 *  one) or a ping sweep. */
export type ObservedBy = 'crawl' | 'sweep';

export interface IngestCandidate {
  address: string;
  /** The best name anything had for it, or a description of where it was seen. */
  label: string;
  hostname?: string;
  mac?: string;
  /** The device that saw it, and the port — so a person can judge the row. */
  seenOn: string;
  vlan?: string;
  /** True when this is a crawled device's own address rather than something
   *  it learned about. Those are the ones worth trusting most. */
  isDeviceItself: boolean;
  /** What heard it. Absent means a crawl. */
  by?: ObservedBy;
  /** What it is used as, where the run says: a gateway, a virtual IP. */
  assignment?: AssignmentType;
  /** Set where it is a pool too large to be a record for each address: how
   *  many addresses it is. */
  pool?: number;
}

/** The largest pool that is offered address by address. */
const MOST_RECORDS = 256;

/** One address that answered a sweep, as a kept sweep gives it back. */
export interface SweptHost {
  ip: string;
  mac?: string | null;
  hostname?: string | null;
  vendor?: string | null;
}

export interface IngestPlan {
  /** Addresses the register does not hold, in the order they were seen. */
  candidates: IngestCandidate[];
  /** How many observed addresses the register already holds. */
  alreadyHeld: number;
  /** Observed values that are not addresses this register can hold. */
  skipped: { value: string; why: string }[];
}

/**
 * Every sighting in a crawl, in the order a plan should prefer them: each
 * device's own addresses first, the surest thing a crawl knows, then the
 * addresses devices answer for and none owns (a gateway group's, a
 * translation's), then everything those devices learned (ARP, MAC tables and DHCP leases,
 * already merged onto the port or SSID each was seen on). One address may
 * appear more than once, which is how two MACs on one address show.
 */
export function crawlSightings(result: CrawlResult): IngestCandidate[] {
  const out: IngestCandidate[] = [];
  for (const d of result.devices ?? []) {
    for (const a of d.addresses ?? []) {
      out.push({
        address: a.ip,
        label: d.hostname,
        hostname: d.hostname,
        seenOn: a.interface ? `${d.hostname} ${a.interface}` : d.hostname,
        isDeviceItself: true,
      });
    }
  }
  for (const own of [true, false]) {
    for (const d of result.devices ?? []) {
      for (const v of d.virtualAddresses ?? []) {
        if (v.own !== own) continue;
        const span = spanOf(v);
        // A large pool is one thing and not a record for each address: the
        // plan names it with the rest it does not take.
        if (span && span.to - span.from >= MOST_RECORDS) {
          out.push({ address: `${v.address}-${v.to}`, label: virtualName(v), seenOn: d.hostname, isDeviceItself: false, pool: span.to - span.from + 1 });
          continue;
        }
        for (let value = span?.from ?? 0; span && value <= span.to; value += 1) {
          out.push({
            address: toAddress(value),
            label: virtualName(v),
            seenOn: v.interface ? `${d.hostname} ${v.interface}` : d.hostname,
            isDeviceItself: false,
            assignment: virtualAssignment(v.kind),
          });
        }
      }
    }
  }
  for (const d of result.devices ?? []) {
    for (const at of d.attached ?? []) {
      if (!at.address) continue;
      const group = virtualRouterOf(at.mac);
      const virtual = group ? { kind: group.protocol.toLowerCase(), group: String(group.group) } : null;
      out.push({
        address: at.address,
        label: at.hostname ?? (virtual ? virtualName(virtual) : at.vendor) ?? `seen on ${d.hostname} ${at.port}`,
        ...(virtual ? { assignment: virtualAssignment(virtual.kind) } : {}),
        ...(at.hostname ? { hostname: at.hostname } : {}),
        ...(at.mac ? { mac: at.mac } : {}),
        seenOn: `${d.hostname} ${at.port}`,
        ...(at.vlan ? { vlan: at.vlan } : {}),
        isDeviceItself: false,
      });
    }
  }
  return out;
}

/** Every address a ping sweep heard. A sweep names no port: it heard the
 *  address answer from this computer, and that is all it says. */
export function sweepSightings(hosts: readonly SweptHost[]): IngestCandidate[] {
  return hosts.map((h) => ({
    address: h.ip,
    label: h.hostname ?? h.vendor ?? t('ipam.sweepAnswered'),
    ...(h.hostname ? { hostname: h.hostname } : {}),
    ...(h.mac ? { mac: h.mac } : {}),
    seenOn: t('ipam.sweepSeenOn'),
    isDeviceItself: false,
    by: 'sweep' as const,
  }));
}

/** What a set of sightings would add to the register: each address once,
 *  its first sighting winning, and nothing the register already holds. */
export function planIngestOf(
  sightings: readonly IngestCandidate[],
  existing: readonly IpamEntry[] = [],
): IngestPlan {
  const plan: IngestPlan = { candidates: [], alreadyHeld: 0, skipped: [] };
  const held = new Set(existing.map((e) => e.address.trim()));
  const seen = new Set<string>();
  const skippedOnce = new Set<string>();

  for (const c of sightings) {
    const address = c.address.trim();
    if (toValue(address) === null) {
      // IPv6 and anything unparseable: said once, not once per sighting.
      if (!skippedOnce.has(address)) {
        skippedOnce.add(address);
        plan.skipped.push({
          value: address,
          why: c.pool ? t('ipam.ingestPool', { name: c.label, count: c.pool }) : address.includes(':') ? 'IPv6 — the register holds IPv4' : 'not an IPv4 address',
        });
      }
      continue;
    }
    if (held.has(address)) {
      if (!seen.has(address)) {
        seen.add(address);
        plan.alreadyHeld += 1;
      }
      continue;
    }
    // First sighting wins: a device's own address is offered before anything
    // that merely learned about it, because the devices are walked first.
    if (seen.has(address)) continue;
    seen.add(address);
    plan.candidates.push({ ...c, address });
  }
  return plan;
}

/** A candidate as the register stores it. Observed, never claimed as intended. */
export function asEntry(c: IngestCandidate): Omit<IpamEntry, 'id'> {
  return {
    address: c.address,
    label: c.label,
    kind: 'in-use',
    ...(c.hostname ? { hostname: c.hostname } : {}),
    ...(c.mac ? { mac: c.mac } : {}),
    ...(c.assignment ? { assignment: c.assignment } : {}),
    note: c.by === 'sweep'
      ? t('ipam.sweepNote')
      : `Seen by a crawl on ${c.seenOn}${c.vlan ? `, VLAN ${c.vlan}` : ''}`,
  };
}
