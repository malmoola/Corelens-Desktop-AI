import { describe, expect, it } from 'vitest';
import type { CrawledDevice, Neighbor } from './ipc';
import { narrowRows, runRows } from './narrowSource';
import { keptIdentities } from './reviewFilter';

// Invented names, documentation-range addresses.

const neighbor = (shortName: string, ip: string, local: string, remote: string): Neighbor =>
  ({
    deviceId: `${shortName}.example.test`,
    shortName,
    addresses: ip ? [{ ip, interface: null, isManagement: true }] : [],
    localInterface: local,
    remoteInterface: remote,
    platform: null,
    serial: null,
    capabilities: [],
    version: null,
    class: 'switch',
    discoveredBy: 'cdp',
    chassisId: null,
  }) as unknown as Neighbor;

const crawled = (hostname: string, address: string, neighbors: Neighbor[]): CrawledDevice =>
  ({ hostname, address, addresses: [{ ip: address, interface: 'Vlan1', isManagement: true }], probeTarget: address, class: 'switch', platform: null, serial: null, version: null, neighbors, hops: 0, reachedBy: 'ssh', attached: [] });

/**
 * A chain with a branch:
 *
 *   CORE - DIST-1 - ACC-1 - AP-1 (seen, not visited)
 *        \ DIST-2 - ACC-2
 */
const ap = neighbor('AP-1', '192.0.2.51', 'Gi1/0/9', 'Gi0');
const run = {
  devices: [
    crawled('CORE', '192.0.2.1', [neighbor('DIST-1', '192.0.2.11', 'Te1/1', 'Te1/1'), neighbor('DIST-2', '192.0.2.12', 'Te1/2', 'Te1/1')]),
    crawled('DIST-1', '192.0.2.11', [neighbor('CORE', '192.0.2.1', 'Te1/1', 'Te1/1'), neighbor('ACC-1', '192.0.2.21', 'Gi1/0/1', 'Gi1/0/48')]),
    crawled('DIST-2', '192.0.2.12', [neighbor('CORE', '192.0.2.1', 'Te1/1', 'Te1/2'), neighbor('ACC-2', '192.0.2.22', 'Gi1/0/1', 'Gi1/0/48')]),
    crawled('ACC-1', '192.0.2.21', [neighbor('DIST-1', '192.0.2.11', 'Gi1/0/48', 'Gi1/0/1'), ap]),
    // ACC-2 answered and said nothing of its neighbours: DIST-2 saw it.
    crawled('ACC-2', '192.0.2.22', []),
  ],
  notVisited: [ap],
};
const names = (rows: { name: string }[]) => rows.map((r) => r.name).sort();

describe('a run narrowed to what was asked for', () => {
  it('lists every device of the run once, those only seen last', () => {
    expect(runRows(run).map((r) => r.name)).toEqual(['CORE', 'DIST-1', 'DIST-2', 'ACC-1', 'ACC-2', 'AP-1']);
  });

  it('keeps only the devices named, by name, full name or address', () => {
    const out = narrowRows(run, { only: [['dist-1'], ['192.0.2.22'], ['ap-1.example.test']] });
    expect(names(out.picked)).toEqual(['ACC-2', 'AP-1', 'DIST-1']);
    expect(out.missing).toEqual([]);
  });

  it('finds a device by what the project calls it when the run knows another name', () => {
    // Drawn as "Access 1", known to the project at the run's address.
    const out = narrowRows(run, { only: [['Access 1', '192.0.2.21']] });
    expect(names(out.picked)).toEqual(['ACC-1']);
  });

  it('says which names the run does not hold, and keeps the rest', () => {
    const out = narrowRows(run, { only: [['DIST-1'], ['EDGE-9', '203.0.113.9']] });
    expect(names(out.picked)).toEqual(['DIST-1']);
    expect(out.missing).toEqual(['EDGE-9']);
  });

  it('keeps a device alone at no hops', () => {
    expect(names(narrowRows(run, { around: [['DIST-1']], hops: 0 }).picked)).toEqual(['DIST-1']);
  });

  it('keeps a device and what it saw at one hop, which is the default', () => {
    expect(names(narrowRows(run, { around: [['DIST-1']] }).picked)).toEqual(['ACC-1', 'CORE', 'DIST-1']);
    expect(names(narrowRows(run, { around: [['DIST-1']], hops: 1 }).picked)).toEqual(['ACC-1', 'CORE', 'DIST-1']);
  });

  it('follows on from each neighbour at two hops, the unvisited included', () => {
    expect(names(narrowRows(run, { around: [['DIST-1']], hops: 2 }).picked)).toEqual(['ACC-1', 'AP-1', 'CORE', 'DIST-1', 'DIST-2']);
  });

  it('reaches a device that said nothing through the one that saw it', () => {
    expect(names(narrowRows(run, { around: [['ACC-2']], hops: 1 }).picked)).toEqual(['ACC-2', 'DIST-2']);
    // And one never logged in to, the same way.
    expect(names(narrowRows(run, { around: [['AP-1']], hops: 1 }).picked)).toEqual(['ACC-1', 'AP-1']);
  });

  it('gives the review\'s filter the identities of what it kept', () => {
    const out = narrowRows(run, { around: [['ACC-1']], hops: 1 });
    const keep = keptIdentities(out.picked, runRows(run));
    expect([...keep].sort()).toEqual(['a:192.0.2.11', 'a:192.0.2.21', 'a:192.0.2.51', 'n:acc-1', 'n:ap-1', 'n:dist-1']);
  });
});
