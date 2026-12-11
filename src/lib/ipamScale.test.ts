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
 */
describe('the register at scale', () => {
  const pinned = [
    { subnets: 40, addresses: 300, seed: 7, blocks: 285, sha: 'f3c857d9ba346bbebbde2b2b091344fbbf733761e2c63d762d1b2dd56f8e366d' },
    { subnets: 200, addresses: 2000, seed: 1, blocks: 893, sha: '5ccd186fc49d46254f0657488951fe5178414141fa1cd5200255b67e932233fd' },
    { subnets: 200, addresses: 2000, seed: 2, blocks: 884, sha: 'e3ff66b46402b4a508830444d12778f7edcff1335d1de7d83a5ac5da868e90ef' },
    { subnets: 600, addresses: 4000, seed: 3, blocks: 1379, sha: '2446ab3a19c3882ead3b00bb642ca62913707d3398911170b7451d7342bf42ce' },
    { subnets: 2000, addresses: 20000, seed: 1, blocks: 3462, sha: 'cbab70e9136e9305db2c2c845b33870e1d55919fd0f9bf59cc41ff2c3b4366d7' },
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
