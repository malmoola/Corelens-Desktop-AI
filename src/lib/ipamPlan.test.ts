import { describe, expect, it } from 'vitest';

import { buildIpam, containerTree, type IpamState } from './ipam';
import {
  allocationProblems,
  freeBlocks,
  planMerge,
  planSplit,
  splitProblem,
} from './ipamPlan';
import type { TopoNode } from '../state/store';

/** Documentation addresses only — nothing from anyone's network. */
const device = (id: string, label: string, address: string, extra = {}): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x: 0, y: 0 },
    data: {
      label,
      deviceType: 'access-switch',
      tags: [],
      addresses: [{ id: `${id}-a`, label: 'Management', address, isPrimary: true }],
      ...extra,
    },
  }) as unknown as TopoNode;

const blockOf = (state: IpamState, cidr: string, nodes: TopoNode[] = []) =>
  buildIpam(nodes, state).blocks.find((b) => b.cidr === cidr)!;

describe('splitting a subnet', () => {
  const state: IpamState = {
    subnets: [{ id: 's1', cidr: '192.0.2.0/24', name: 'Office' }],
    ranges: [{ id: 'r1', from: '192.0.2.10', to: '192.0.2.20', kind: 'dhcp', name: 'Staff' }],
    entries: [{ id: 'e1', address: '192.0.2.200', label: 'Printer', kind: 'in-use' }],
  };

  it('refuses a prefix that is not smaller, or is absurd', () => {
    const b = blockOf(state, '192.0.2.0/24');
    expect(splitProblem(b, 24)).toMatch(/not smaller/);
    expect(splitProblem(b, 23)).toMatch(/not smaller/);
    expect(splitProblem(b, 33)).toMatch(/longest prefix/);
    expect(splitProblem(b, 24.5)).toMatch(/prefix length/);
    // 2^9 children is a list nobody reads.
    expect(splitProblem({ prefix: 8 }, 17)).toMatch(/smaller steps/);
    expect(splitProblem(b, 26)).toBeNull();
  });

  it('says which child each address and range lands in', () => {
    const plan = planSplit(blockOf(state, '192.0.2.0/24', [device('a', 'Core', '192.0.2.5')]), 26);
    expect(plan.problem).toBeNull();
    expect(plan.children.map((c) => c.cidr)).toEqual([
      '192.0.2.0/26', '192.0.2.64/26', '192.0.2.128/26', '192.0.2.192/26',
    ]);
    expect(plan.children[0]!.firstUsable).toBe('192.0.2.1');
    expect(plan.children[0]!.lastUsable).toBe('192.0.2.62');
    expect(plan.children[0]!.addresses.map((a) => a.address)).toEqual(['192.0.2.5']);
    expect(plan.children[0]!.ranges.map((r) => r.id)).toEqual(['r1']);
    expect(plan.children[3]!.addresses.map((a) => a.address)).toEqual(['192.0.2.200']);
  });

  it('will not quietly cut a range in half', () => {
    const straddles: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      ranges: [{ id: 'r1', from: '192.0.2.50', to: '192.0.2.80', kind: 'dhcp', name: 'Staff' }],
    };
    const plan = planSplit(blockOf(straddles, '192.0.2.0/24'), 26);
    expect(plan.straddling).toHaveLength(1);
    expect(plan.straddling[0]!.across).toEqual(['192.0.2.0/26', '192.0.2.64/26']);
    // And it is not counted inside either child.
    expect(plan.children.flatMap((c) => c.ranges)).toHaveLength(0);
  });

  it('handles a /31, where both addresses are usable', () => {
    const tiny: IpamState = { subnets: [{ id: 's1', cidr: '192.0.2.0/30' }] };
    const plan = planSplit(blockOf(tiny, '192.0.2.0/30'), 31);
    expect(plan.children.map((c) => [c.firstUsable, c.lastUsable])).toEqual([
      ['192.0.2.0', '192.0.2.1'],
      ['192.0.2.2', '192.0.2.3'],
    ]);
  });
});

describe('merging two subnets', () => {
  const two: IpamState = {
    subnets: [
      { id: 's1', cidr: '192.0.2.0/25' },
      { id: 's2', cidr: '192.0.2.128/25' },
      { id: 's3', cidr: '198.51.100.0/25' },
      { id: 's4', cidr: '192.0.2.0/24' },
    ],
  };

  it('merges two halves of one block', () => {
    const plan = planMerge(blockOf(two, '192.0.2.0/25'), blockOf(two, '192.0.2.128/25'));
    expect(plan.problem).toBeNull();
    expect(plan.cidr).toBe('192.0.2.0/24');
    expect(plan.parts).toEqual(['192.0.2.0/25', '192.0.2.128/25']);
  });

  it('refuses two that are not halves of the same block', () => {
    const odd: IpamState = {
      subnets: [{ id: 'a', cidr: '192.0.2.128/25' }, { id: 'b', cidr: '192.0.3.0/25' }],
    };
    const plan = planMerge(blockOf(odd, '192.0.2.128/25'), blockOf(odd, '192.0.3.0/25'));
    // Adjacent, and merging them would take in space that is not theirs.
    expect(plan.problem).toMatch(/halves of one/);
  });

  it('refuses different sizes, different routing tables and the same subnet twice', () => {
    expect(planMerge(blockOf(two, '192.0.2.0/25'), blockOf(two, '192.0.2.0/24')).problem)
      .toMatch(/same size/);
    expect(planMerge(blockOf(two, '192.0.2.0/25'), blockOf(two, '198.51.100.0/25')).problem)
      .toMatch(/not next to each other/);
    expect(planMerge(blockOf(two, '192.0.2.0/25'), blockOf(two, '192.0.2.0/25')).problem)
      .toMatch(/same subnet/);

    const split: IpamState = {
      vrfs: [{ id: 'lab', name: 'Lab' }],
      subnets: [
        { id: 'a', cidr: '192.0.2.0/25' },
        { id: 'b', cidr: '192.0.2.128/25', vrfId: 'lab' },
      ],
    };
    const model = buildIpam([], split);
    const a = model.blocks.find((b) => b.cidr === '192.0.2.0/25')!;
    const b = model.blocks.find((x) => x.cidr === '192.0.2.128/25')!;
    expect(planMerge(a, b).problem).toMatch(/different routing tables/);
  });

  it('carries everything inside both halves over', () => {
    const full: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/25' }, { id: 's2', cidr: '192.0.2.128/25' }],
      entries: [
        { id: 'e1', address: '192.0.2.5', label: 'A', kind: 'in-use' },
        { id: 'e2', address: '192.0.2.200', label: 'B', kind: 'reserved' },
      ],
    };
    const plan = planMerge(blockOf(full, '192.0.2.0/25'), blockOf(full, '192.0.2.128/25'));
    expect(plan.addresses).toBe(2);
  });
});

describe('space inside a container', () => {
  const state: IpamState = {
    containers: [
      { id: 'c1', name: 'All', cidr: '10.0.0.0/8' },
      { id: 'c2', name: 'Region North', cidr: '10.20.0.0/16' },
    ],
    subnets: [{ id: 's1', cidr: '10.20.0.0/24', name: 'Office' }],
  };

  const regionNorth = () => containerTree(state, buildIpam([], state).blocks)[0]!.children[0]!;

  it('nests containers by what contains what, not by what claims what', () => {
    const roots = containerTree(state, buildIpam([], state).blocks);
    expect(roots).toHaveLength(1);
    expect(roots[0]!.cidr).toBe('10.0.0.0/8');
    expect(roots[0]!.children.map((c) => c.cidr)).toEqual(['10.20.0.0/16']);
    // The subnet sits under the most specific container that holds it.
    expect(regionNorth().subnets.map((b) => b.cidr)).toEqual(['10.20.0.0/24']);
    expect(roots[0]!.subnets).toEqual([]);
  });

  it('separates space given out from addresses used', () => {
    const t = regionNorth();
    expect(t.capacity).toBe(65536);
    // One /24 has been allocated out of it, and nothing is on it.
    expect(t.allocated).toBe(256);
    expect(t.freeSpace).toBe(65280);
    expect(t.used).toBe(0);
    expect(t.usable).toBe(254);
  });

  it('counts the area given out, not the sum of overlapping parts', () => {
    // His own shape: a /8 container holding a /8 subnet *and* a /24 container
    // that sits inside that subnet. Summing them reported more given out than
    // the container has addresses.
    const overlap: IpamState = {
      containers: [
        { id: 'c1', name: 'All', cidr: '10.0.0.0/8' },
        { id: 'c2', name: 'Locals', cidr: '10.10.10.0/24' },
      ],
      subnets: [{ id: 's1', cidr: '10.0.0.0/8', name: 'Everything' }],
    };
    const root = containerTree(overlap, buildIpam([], overlap).blocks)[0]!;
    expect(root.capacity).toBe(2 ** 24);
    // The /24 is inside the /8, so the area covered is the /8 — not /8 + /24.
    expect(root.allocated).toBe(2 ** 24);
    expect(root.allocated).toBeLessThanOrEqual(root.capacity);
    expect(root.freeSpace).toBe(0);
    // And it says the children overlap rather than hiding it in a total.
    expect(root.overlapping).toBe(true);
  });

  it('does not cry overlap when the children merely touch', () => {
    const tidy: IpamState = {
      containers: [{ id: 'c1', name: 'Site', cidr: '192.0.2.0/24' }],
      subnets: [
        { id: 's1', cidr: '192.0.2.0/25' },
        { id: 's2', cidr: '192.0.2.128/25' },
      ],
    };
    const root = containerTree(tidy, buildIpam([], tidy).blocks)[0]!;
    expect(root.allocated).toBe(256);
    expect(root.freeSpace).toBe(0);
    expect(root.overlapping).toBe(false);
  });

  it('finds the lowest free block of the size asked for', () => {
    expect(freeBlocks(regionNorth(), 24, 1)[0]?.cidr).toBe('10.20.1.0/24');
    expect(freeBlocks(regionNorth(), 26, 1)[0]?.cidr).toBe('10.20.1.0/26');
    // Not smaller than the container, and not longer than /32.
    expect(freeBlocks(regionNorth(), 16)).toEqual([]);
    expect(freeBlocks(regionNorth(), 33)).toEqual([]);
  });

  it('offers a few to choose from, not just the first', () => {
    expect(freeBlocks(regionNorth(), 24, 3).map((b) => b.cidr))
      .toEqual(['10.20.1.0/24', '10.20.2.0/24', '10.20.3.0/24']);
  });

  it('gives nothing when the container is full', () => {
    const full: IpamState = {
      containers: [{ id: 'c1', name: 'Small', cidr: '192.0.2.0/24' }],
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
    };
    const c = containerTree(full, buildIpam([], full).blocks)[0]!;
    expect(freeBlocks(c, 26)).toEqual([]);
  });
});

describe('what stops an address being allocated', () => {
  const state: IpamState = {
    subnets: [{ id: 's1', cidr: '192.0.2.0/24' }, { id: 's2', cidr: '198.51.100.0/24' }],
    ranges: [{ id: 'r1', from: '192.0.2.100', to: '192.0.2.120', kind: 'dhcp', name: 'Staff' }],
    entries: [
      { id: 'e1', address: '192.0.2.9', label: 'Badge reader', kind: 'in-use', mac: '00:00:5e:00:53:23' },
      { id: 'e2', address: '198.51.100.9', label: 'Old badge reader', kind: 'in-use', mac: '00:00:5E:00:53:99' },
    ],
  };
  const model = () => buildIpam([], state);
  const block = () => model().blocks.find((b) => b.cidr === '192.0.2.0/24')!;

  it('passes a plain free address', () => {
    expect(allocationProblems(model().blocks, block(), '192.0.2.50')).toEqual([]);
  });

  // The address is looked for where it is filed, which is the most
  // specific subnet that holds it, not only in the subnet chosen.
  it('refuses an address a device is on in a subnet inside the one chosen', () => {
    const nested: IpamState = {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }, { id: 's3', cidr: '192.0.2.0/30', name: 'Point to point' }],
      entries: [{ id: 'e9', address: '192.0.2.1', label: 'Router', kind: 'in-use' }],
    };
    const blocks = buildIpam([], nested).blocks;
    const site = blocks.find((b) => b.cidr === '192.0.2.0/24')!;
    const said = allocationProblems(blocks, site, '192.0.2.1');
    expect(said.join(' ')).toMatch(/already in use/);
    expect(said.join(' ')).toMatch(/Router/);
    // A free address of the inner subnet belongs to the inner subnet.
    expect(allocationProblems(blocks, site, '192.0.2.2').join(' ')).toMatch(/192\.0\.2\.0\/30/);
    expect(allocationProblems(blocks, site, '192.0.2.50')).toEqual([]);
  });

  it('refuses a gateway\'s virtual address a run read, and says what it is', () => {
    const holder = (id: string, label: string, address: string) => device(id, label, address, { inventory: { collectedAt: 0, ports: [], vlans: [], spanningTree: [], routes: [], virtualAddresses: [{ address: '192.0.2.1', kind: 'hsrp', group: '10', interface: 'Vlan10', own: true }] } });
    const blocks = buildIpam([holder('a', 'DIST-1', '192.0.2.2'), holder('b', 'DIST-2', '192.0.2.3')], state).blocks;
    const b = blocks.find((x) => x.cidr === '192.0.2.0/24')!;
    expect(b.nextFree).toBe('192.0.2.4');
    expect(allocationProblems(blocks, b, '192.0.2.1')).toEqual(['192.0.2.1 is already in use — HSRP group 10 virtual address (DIST-1, DIST-2).']);
  });

  it('refuses an address inside a pool a firewall translates to, whatever its size', () => {
    const fw = device('f', 'FW-1', '203.0.112.1', { inventory: { collectedAt: 0, ports: [], vlans: [], spanningTree: [], routes: [], virtualAddresses: [{ address: '203.0.112.10', to: '203.0.113.250', kind: 'nat', name: 'POOL-1', own: true }] } });
    const blocks = buildIpam([fw], { subnets: [{ id: 'o', cidr: '203.0.112.0/22' }] }).blocks;
    const b = blocks.find((x) => x.cidr === '203.0.112.0/22')!;
    for (const address of ['203.0.112.10', '203.0.113.77', '203.0.113.250']) {
      expect(allocationProblems(blocks, b, address)).toEqual([`${address} is already in use — NAT address POOL-1 (FW-1).`]);
    }
    expect(allocationProblems(blocks, b, '203.0.113.251')).toEqual([]);
  });

  it('refuses the network and broadcast addresses', () => {
    expect(allocationProblems(model().blocks, block(), '192.0.2.0')[0]).toMatch(/network address/);
    expect(allocationProblems(model().blocks, block(), '192.0.2.255')[0]).toMatch(/broadcast/);
  });

  it('refuses an address outside the subnet, and nonsense', () => {
    expect(allocationProblems(model().blocks, block(), '198.51.100.5')[0]).toMatch(/not inside/);
    expect(allocationProblems(model().blocks, block(), 'no')[0]).toMatch(/not an IPv4/);
  });

  it('says when it is taken, and by what', () => {
    expect(allocationProblems(model().blocks, block(), '192.0.2.9')[0]).toMatch(/already in use — Badge reader/);
  });

  it('says when it is inside a pool a server hands out', () => {
    expect(allocationProblems(model().blocks, block(), '192.0.2.110')[0]).toMatch(/DHCP pool Staff/);
  });

  it('finds the same MAC somewhere else entirely, whatever its case', () => {
    const said = allocationProblems(model().blocks, block(), '192.0.2.50', '00:00:5e:00:53:99');
    expect(said[0]).toMatch(/already on 198\.51\.100\.9 in 198\.51\.100\.0\/24/);
  });
});

describe('the same address in two routing tables', () => {
  const state: IpamState = {
    vrfs: [{ id: 'lab', name: 'Lab' }],
    subnets: [
      { id: 's1', cidr: '192.0.2.0/24', name: 'Office' },
      { id: 's2', cidr: '192.0.2.0/24', name: 'Test bench', vrfId: 'lab' },
    ],
    entries: [
      { id: 'e1', address: '192.0.2.5', label: 'Printer', kind: 'in-use' },
      { id: 'e2', address: '192.0.2.5', label: 'Lab switch', kind: 'in-use', vrfId: 'lab' },
    ],
  };

  it('keeps them apart, and calls neither a conflict', () => {
    const model = buildIpam([], state);
    expect(model.blocks).toHaveLength(2);
    const office = model.blocks.find((b) => b.vrfId === 'global')!;
    const lab = model.blocks.find((b) => b.vrfId === 'lab')!;
    expect(office.addresses.map((a) => a.label)).toEqual(['Printer']);
    expect(lab.addresses.map((a) => a.label)).toEqual(['Lab switch']);
    expect(model.conflicts).toEqual([]);
  });

  it('lists the default routing table first, whatever else there is', () => {
    expect(buildIpam([], state).vrfs.map((v) => v.id)).toEqual(['global', 'lab']);
  });

  it('flags two devices on one address, which is the fault that matters', () => {
    const model = buildIpam(
      [device('a', 'Core', '192.0.2.7'), device('b', 'Access', '192.0.2.7')],
      { subnets: [{ id: 's1', cidr: '192.0.2.0/24' }] },
    );
    expect(model.conflicts).toHaveLength(1);
    expect(model.conflicts[0]!.address).toBe('192.0.2.7');
    expect(model.conflicts[0]!.holders.map((h) => h.label).sort()).toEqual(['Access', 'Core']);
  });

  it('does not flag a record that documents a device it agrees with', () => {
    const model = buildIpam([device('a', 'Core', '192.0.2.7')], {
      subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
      entries: [{ id: 'e1', address: '192.0.2.7', label: 'Core switch', kind: 'in-use' }],
    });
    expect(model.conflicts).toEqual([]);
  });
});
