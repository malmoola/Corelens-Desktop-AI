import { describe, expect, it } from 'vitest';

import { buildIpam, ipamModelOf } from './ipam';
import type { ProjectDocument, TopoNode } from '../state/store';
import { digest } from './ipamDigest.fixture';
import { scaleRegister } from './ipamScale.fixture';

/**
 * The register's model at the sizes a crawled estate reaches, pinned to the
 * exact output the plain one-block-at-a-time build gave for the same
 * invented registers. Any change to how the model is built that changes a
 * single field, count or order changes a digest.
 *
 * Pinned again when a typed address linked to a drawn device began to carry
 * that device's id (`deviceId`), so the row can lead to it on the diagram.
 * With that one field taken off the address rows, every model here gives
 * the digest it gave before; nothing else in the model moved.
 */
describe('the register at scale', () => {
  const pinned = [
    { subnets: 40, addresses: 300, seed: 7, blocks: 285, sha: 'b0b484b20b4b52ea25e7be7ca2bd0cb8d31b3e1eeec0193f11dec0d99ea2b0ce' },
    { subnets: 200, addresses: 2000, seed: 1, blocks: 893, sha: '47e1f96e48ff06bd2869c80675074b907d041c77cdbba77142a16ddd1aa37288' },
    { subnets: 200, addresses: 2000, seed: 2, blocks: 884, sha: '0e8bd3f76ca488fab58e6e0fd6826e25b83faef645b5ed125b15b8466adb1764' },
    { subnets: 600, addresses: 4000, seed: 3, blocks: 1379, sha: 'ff4bd88f08f1a40cbf603e69eee59d4a189171ee4f2081987ffbca7000e8a595' },
    { subnets: 2000, addresses: 20000, seed: 1, blocks: 3462, sha: '7a58ca36fb9b3a2d6b822d161a41b88744cc929f4ee42be32387c8eb0e07010d' },
  ];

  it.each(pinned)('builds exactly the pinned model for $subnets subnets and $addresses addresses (seed $seed)',
    ({ subnets, addresses, seed, blocks, sha }) => {
      const { nodes, ipam } = scaleRegister({ subnets, addresses }, seed);
      const model = buildIpam(nodes, ipam);
      expect(model.blocks).toHaveLength(blocks);
      expect(digest(model)).toBe(sha);
    });

  it('the generated register has the shapes it is meant to exercise', () => {
    const { nodes, ipam } = scaleRegister({ subnets: 2000, addresses: 20000 }, 1);
    const model = buildIpam(nodes, ipam);
    const origins = new Set(model.blocks.map((b) => b.origin));
    expect([...origins].sort()).toEqual(['connected route', 'declared', 'from addresses']);
    expect(new Set(model.blocks.map((b) => b.vrfId)).size).toBe(4);
    expect(model.blocks.some((b) => b.alsoDerived === 'connected route')).toBe(true);
    expect(model.blocks.some((b) => b.ranges.length > 0)).toBe(true);
    // Subnets inside subnets, which is what the free count must subtract.
    const nested = model.blocks.some((outer) => model.blocks.some((inner) =>
      inner !== outer && inner.vrfId === outer.vrfId && inner.prefix > outer.prefix
      && inner.network >= outer.network && inner.network < outer.network + 2 ** (32 - outer.prefix)));
    expect(nested).toBe(true);
    const all = model.blocks.flatMap((b) => b.addresses);
    expect(all.some((a) => a.site?.from === 'subnet')).toBe(true);
    expect(all.some((a) => a.tenant?.from === 'subnet')).toBe(true);
    expect(all.some((a) => a.deviceMissing)).toBe(true);
    expect(all.some((a) => a.inRange)).toBe(true);
    expect(all.some((a) => a.label === 'old-1' || a.label.startsWith('old'))).toBe(true);
    expect(model.conflicts.length).toBeGreaterThan(0);
    expect(model.poolConflicts.length).toBeGreaterThan(0);
    expect(model.skipped.length).toBeGreaterThan(0);
  });

  // A speed held in processor time, not wall time, with room for a slow
  // machine: two thousand subnets and twenty thousand addresses is one
  // crawled campus, and the register rebuilds its model on every edit.
  it('builds two thousand subnets and twenty thousand addresses in well under a second of processor time', () => {
    const { nodes, ipam } = scaleRegister({ subnets: 2000, addresses: 20000 }, 1);
    buildIpam(nodes, ipam);
    const before = process.cpuUsage();
    buildIpam(nodes, ipam);
    const used = process.cpuUsage(before);
    const ms = (used.user + used.system) / 1000;
    expect(ms).toBeLessThan(1500);
  });
});

describe('one model for the register screen', () => {
  const page = (nodes: TopoNode[]) => [{ id: 'p1', name: 'Page 1', nodes, edges: [] }] as unknown as ProjectDocument['pages'];

  it('is built once for the same pages and register, and again when either changes', () => {
    const { nodes, ipam } = scaleRegister({ subnets: 40, addresses: 300 }, 7);
    const pages = page(nodes);
    const first = ipamModelOf({ pages, ipam });
    // Another screen asking for the same document is given the same model.
    expect(ipamModelOf({ pages, ipam })).toBe(first);
    // A change elsewhere in the document replaces neither.
    const elsewhere = { pages, ipam, probes: [] } as Parameters<typeof ipamModelOf>[0];
    expect(ipamModelOf(elsewhere)).toBe(first);
    // A changed register is a new model, with the change in it.
    const edited = { ...ipam, subnets: [...(ipam.subnets ?? []), { id: 'new', cidr: '192.0.2.0/24' }] };
    const second = ipamModelOf({ pages, ipam: edited });
    expect(second).not.toBe(first);
    expect(second.blocks.some((b) => b.cidr === '192.0.2.0/24' && b.subnetId === 'new')).toBe(true);
    // And so are changed pages.
    const third = ipamModelOf({ pages: page(nodes.slice(1)), ipam: edited });
    expect(third).not.toBe(second);
    expect(digest(third)).toBe(digest(buildIpam(nodes.slice(1), edited)));
  });
});
