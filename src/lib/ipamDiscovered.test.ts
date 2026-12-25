import { describe, expect, it } from 'vitest';

import type { CrawledDevice } from './ipc';
import { buildIpam, type IpamModel } from './ipam';
import { allocationProblems } from './ipamPlan';
import { readText } from './sourceText.fixture';
import { buildTopology } from './topology';

/**
 * What the register makes of a discovered network, from what a collection of
 * three simulated ones hands the page: the file is written by the
 * simulator's own tests, each device with its connected routes whole.
 */
const networks = JSON.parse(readText(new URL('./fixtures/discovered-addresses.json', import.meta.url))) as Record<string, CrawledDevice[]>;
const discovered = (name: string): IpamModel => {
  const drawn = buildTopology({ devices: networks[name]!, notVisited: [] }, 'p');
  return buildIpam(drawn.nodes, undefined);
};
const block = (m: IpamModel, cidr: string) => {
  const b = m.blocks.find((x) => x.cidr === cidr);
  if (!b) throw new Error(`no ${cidr} among ${m.blocks.map((x) => x.cidr).join(', ')}`);
  return b;
};
const on = (m: IpamModel, cidr: string, address: string) => block(m, cidr).addresses.filter((a) => a.address === address).map((a) => a.virtual?.name ?? a.label);

describe('the register after a discovery', () => {
  it('lists the subnets of a campus and no switch\'s own address as one', () => {
    for (const name of Object.keys(networks)) {
      expect(discovered(name).blocks.filter((b) => b.prefix === 32).map((b) => b.cidr), name).toEqual([]);
    }
    const m = discovered('campus');
    // Each switch is on the subnet it has an address in.
    expect(on(m, '10.10.0.0/24', '10.10.0.2')).toEqual(['DIST-1']);
    expect(on(m, '10.10.0.0/24', '10.10.0.3')).toEqual(['DIST-2']);
    // A link between two devices is two addresses in use, and full.
    for (const link of m.blocks.filter((b) => b.prefix === 31)) expect([link.cidr, link.used, link.free, link.nextFree]).toEqual([link.cidr, 2, 0, null]);
    expect(m.blocks.filter((b) => b.prefix === 31)).toHaveLength(5);
    // The cores' and the distribution switches' loopbacks, together. The
    // 127 ones are what the simulator answers on.
    expect(m.blocks.filter((b) => b.origin === 'from addresses' && !b.cidr.startsWith('127.')).map((b) => [b.cidr, b.used])).toEqual([['10.0.0.0/24', 4]]);
    expect(m.conflicts).toEqual([]);
  });

  it('offers no gateway of a user subnet, nor lets one be allocated', () => {
    const m = discovered('campus');
    for (const [cidr, group, vlan] of [['10.10.0.0/24', '10'], ['10.20.0.0/24', '20'], ['10.30.0.0/24', '30']].map(([c, g]) => [c!, g!, `Vlan${g}`] as const)) {
      const b = block(m, cidr);
      const gateway = cidr.replace('.0/24', '.1');
      expect(on(m, cidr, gateway)).toEqual([`HSRP group ${group} virtual address`]);
      expect(b.used).toBe(3);
      expect(b.nextFree).toBe(cidr.replace('.0/24', '.4'));
      expect(allocationProblems(m.blocks, b, gateway)).toEqual([`${gateway} is already in use — HSRP group ${group} virtual address (DIST-1, DIST-2).`]);
      expect(b.addresses.find((a) => a.address === gateway)!.deviceInterface).toBe(vlan);
    }
  });

  it('knows a fabric\'s anycast gateway for one, and no conflict between its leaves', () => {
    const m = discovered('fabric');
    const gateway = m.blocks.flatMap((b) => b.addresses).filter((a) => a.address === '10.100.0.1');
    expect(gateway.length).toBeGreaterThan(0);
    expect(gateway.every((a) => a.virtual?.kind === 'anycast-gateway')).toBe(true);
    expect(m.conflicts).toEqual([]);
  });

  it('counts the addresses a firewall translates', () => {
    const m = discovered('edge-paloalto');
    const b = m.blocks.find((x) => x.addresses.some((a) => a.address === '203.0.113.12'))!;
    expect(b.addresses.filter((a) => a.virtual).map((a) => a.label)).toEqual(['NAT address web-in-dnat', 'NAT address mail-in-dnat']);
    expect(allocationProblems(m.blocks, b, '203.0.113.12')[0]).toMatch(/already in use — NAT address web-in-dnat/);
  });
});
