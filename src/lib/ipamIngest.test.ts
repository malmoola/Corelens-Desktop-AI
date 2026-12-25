import { describe, expect, it } from 'vitest';

import type { AttachedDevice, CrawlResult, CrawledDevice } from './ipc';
import type { IpamEntry } from './ipam';
import { asEntry, crawlSightings, planIngestOf, sweepSightings, type SweptHost } from './ipamIngest';

const attached = (a: Partial<AttachedDevice>): AttachedDevice => ({
  mac: '00:00:5e:00:53:99', port: 'Gi0/9', address: null, vendor: null,
  hostname: null, class: null, vlan: null, portPopulation: 1, ...a,
});

const device = (d: Partial<CrawledDevice>): CrawledDevice =>
  ({
    hostname: 'LAB-ACCESS-SW1', address: '192.0.2.11',
    addresses: [{ ip: '192.0.2.11', interface: 'Vlan1', isManagement: false }],
    probeTarget: '192.0.2.11', class: 'switch', platform: null, serial: null,
    version: null, neighbors: [], hops: 0, reachedBy: 'ssh', attached: [], ...d,
  }) as CrawledDevice;

const result = (devices: CrawledDevice[]): CrawlResult =>
  ({ devices, notVisited: [], failures: [], cancelled: false }) as CrawlResult;

/** A crawl's sightings planned against the register, as the Runs tab plans them. */
const planFromCrawl = (r: CrawlResult, existing: readonly IpamEntry[] = []) => planIngestOf(crawlSightings(r), existing);

const entry = (address: string): IpamEntry =>
  ({ id: address, address, label: 'typed by hand', kind: 'in-use' }) as IpamEntry;

describe('ingesting what a crawl saw', () => {
  it('takes a device its own addresses', () => {
    const plan = planFromCrawl(result([device({})]));
    expect(plan.candidates).toHaveLength(1);
    expect(plan.candidates[0]).toMatchObject({
      address: '192.0.2.11', hostname: 'LAB-ACCESS-SW1', seenOn: 'LAB-ACCESS-SW1 Vlan1', isDeviceItself: true,
    });
  });

  it('takes what a device learned, which is the part no diagram holds', () => {
    const plan = planFromCrawl(result([
      device({ attached: [attached({ address: '192.0.2.60', hostname: 'PRINTER-2F', port: 'Gi0/7', vlan: '14' })] }),
    ]));
    const printer = plan.candidates.find((c) => c.address === '192.0.2.60');
    expect(printer).toMatchObject({ hostname: 'PRINTER-2F', seenOn: 'LAB-ACCESS-SW1 Gi0/7', vlan: '14', isDeviceItself: false });
  });

  it('names a nameless thing by its maker, then by where it was seen', () => {
    const plan = planFromCrawl(result([
      device({ attached: [
        attached({ address: '192.0.2.61', vendor: 'Hewlett Packard' }),
        attached({ address: '192.0.2.62', port: 'Gi0/8' }),
      ] }),
    ]));
    expect(plan.candidates.find((c) => c.address === '192.0.2.61')!.label).toBe('Hewlett Packard');
    expect(plan.candidates.find((c) => c.address === '192.0.2.62')!.label).toBe('seen on LAB-ACCESS-SW1 Gi0/8');
  });

  it('takes a virtual address as what it is, whichever table gave it', () => {
    const plan = planFromCrawl(result([
      device({
        virtualAddresses: [
          { address: '192.0.2.1', kind: 'hsrp', group: '10', interface: 'Vlan1', own: true },
          { address: '192.0.2.70', to: '192.0.2.71', kind: 'nat', name: 'POOL-1', own: true },
        ],
        attached: [attached({ address: '192.0.2.1', mac: '0000.0c07.ac0a', vendor: 'Cisco' }), attached({ address: '192.0.2.99', mac: '00:00:5e:00:01:07' })],
      }),
    ]));
    const said = new Map(plan.candidates.map((c) => [c.address, c]));
    expect(said.get('192.0.2.1')).toMatchObject({ label: 'HSRP group 10 virtual address', seenOn: 'LAB-ACCESS-SW1 Vlan1', isDeviceItself: false });
    expect(asEntry(said.get('192.0.2.1')!)).toMatchObject({ kind: 'in-use', assignment: 'gateway' });
    expect(asEntry(said.get('192.0.2.71')!)).toMatchObject({ label: 'NAT address POOL-1', assignment: 'virtual-ip' });
    // A run kept from before runs said them has the MAC to tell it by.
    expect(said.get('192.0.2.99')!.label).toBe('VRRP group 7 virtual address');
  });

  it('names a large pool, and does not offer a record for each of its addresses', () => {
    const plan = planFromCrawl(result([device({ addresses: [], virtualAddresses: [{ address: '203.0.112.10', to: '203.0.113.250', kind: 'nat', name: 'POOL-1', own: true }] })]));
    expect(plan.candidates).toEqual([]);
    expect(plan.skipped).toEqual([{ value: '203.0.112.10-203.0.113.250', why: 'NAT address POOL-1, a pool of 497 addresses: add it as a range' }]);
  });

  it('leaves alone what the register already holds, and counts it', () => {
    const plan = planFromCrawl(result([device({})]), [entry('192.0.2.11')]);
    expect(plan.candidates).toEqual([]);
    expect(plan.alreadyHeld).toBe(1);
  });

  it('does not overwrite something typed by hand', () => {
    const existing = [entry('192.0.2.11')];
    const plan = planFromCrawl(result([device({})]), existing);
    expect(plan.candidates.some((c) => c.address === '192.0.2.11')).toBe(false);
    expect(existing[0]!.label).toBe('typed by hand');
  });

  it('counts one address once however many devices saw it', () => {
    const plan = planFromCrawl(result([
      device({ hostname: 'SW1', addresses: [], attached: [attached({ address: '192.0.2.90' })] }),
      device({ hostname: 'SW2', addresses: [], attached: [attached({ address: '192.0.2.90' })] }),
    ]));
    expect(plan.candidates).toHaveLength(1);
    expect(plan.candidates[0]!.seenOn).toContain('SW1');
  });

  it('prefers the device own claim over something that merely learned of it', () => {
    const plan = planFromCrawl(result([
      device({ hostname: 'CORE', addresses: [{ ip: '192.0.2.5', interface: 'Lo0', isManagement: false }] }),
      device({ hostname: 'SW2', addresses: [], attached: [attached({ address: '192.0.2.5', hostname: 'guessed' })] }),
    ]));
    expect(plan.candidates).toHaveLength(1);
    expect(plan.candidates[0]).toMatchObject({ isDeviceItself: true, hostname: 'CORE' });
  });

  it('says once that IPv6 is not something this register holds', () => {
    const plan = planFromCrawl(result([
      device({ addresses: [{ ip: '2001:db8::1', interface: 'Lo0', isManagement: false }, { ip: '2001:db8::1', interface: 'Lo1', isManagement: false }] }),
    ]));
    expect(plan.candidates).toEqual([]);
    expect(plan.skipped).toEqual([{ value: '2001:db8::1', why: 'IPv6 — the register holds IPv4' }]);
  });

  it('an empty crawl or no sightings plans nothing rather than throwing', () => {
    expect(planIngestOf([])).toEqual({ candidates: [], alreadyHeld: 0, skipped: [] });
    expect(planFromCrawl(result([]))).toEqual({ candidates: [], alreadyHeld: 0, skipped: [] });
  });

  it('records an ingested address as observed, never as intended', () => {
    const plan = planFromCrawl(result([
      device({ attached: [attached({ address: '192.0.2.60', hostname: 'PRINTER-2F', port: 'Gi0/7', vlan: '14' })] }),
    ]));
    const e = asEntry(plan.candidates.find((c) => c.address === '192.0.2.60')!);
    expect(e.kind).toBe('in-use');
    expect(e.note).toBe('Seen by a crawl on LAB-ACCESS-SW1 Gi0/7, VLAN 14');
  });
});

describe('ingesting what a ping sweep heard', () => {
  const host = (ip: string, more: Partial<SweptHost> = {}): SweptHost => ({ ip, mac: null, hostname: null, vendor: null, ...more });

  it('takes every address that answered, with its MAC and name', () => {
    const plan = planIngestOf(sweepSightings([
      host('192.0.2.40', { mac: '00:00:5e:00:53:40', hostname: 'PRINTER-TEST' }),
      host('192.0.2.41', { vendor: 'Example Vendor' }),
      host('192.0.2.42'),
    ]));
    expect(plan.candidates.map((c) => c.address)).toEqual(['192.0.2.40', '192.0.2.41', '192.0.2.42']);
    expect(plan.candidates[0]).toMatchObject({ hostname: 'PRINTER-TEST', mac: '00:00:5e:00:53:40', by: 'sweep', isDeviceItself: false });
    expect(plan.candidates[1]!.label).toBe('Example Vendor');
    expect(plan.candidates[2]!.label).toBe('Answered a ping sweep');
  });

  it('counts what the register holds and leaves it as it was typed', () => {
    const existing = [entry('192.0.2.40')];
    const plan = planIngestOf(sweepSightings([host('192.0.2.40', { hostname: 'other-name' }), host('192.0.2.43')]), existing);
    expect(plan.alreadyHeld).toBe(1);
    expect(plan.candidates.map((c) => c.address)).toEqual(['192.0.2.43']);
    expect(existing[0]!.label).toBe('typed by hand');
  });

  it('records a swept address as observed, and says it came from a sweep', () => {
    const [c] = planIngestOf(sweepSightings([host('192.0.2.44', { mac: '00:00:5e:00:53:44' })])).candidates;
    const e = asEntry(c!);
    expect(e.kind).toBe('in-use');
    expect(e.mac).toBe('00:00:5e:00:53:44');
    expect(e.note).toBe('Answered a ping sweep');
  });
});
