import { describe, expect, it } from 'vitest';

import { inventoryOf } from './inventory';
import { inventoryChanges } from './inventoryChanges';
import type { CrawledDevice } from './ipc';
import { applyChanges, reconcile } from './reconcile';
import { readText } from './sourceText.fixture';
import { buildTopology } from './topology';
import type { DeviceInventory } from '../types/domain';
import { within } from './withinTime.fixture';

/**
 * A second run of a network in which something changed says what, on the
 * device it changed on, and says of every other device that its tables were
 * read again with nothing in them different.
 *
 * Both files are what a collection hands the page, written by the
 * simulator's own tests: the campus, and the campus after VLAN 30 was taken
 * off the trunk from DIST-1 to ACC-3.
 */
const file = (name: string): unknown => JSON.parse(readText(new URL(`./fixtures/${name}`, import.meta.url)));
const before = (file('collected-networks.json') as Record<string, CrawledDevice[]>).campus!;
const after = file('campus-trunk-lost-a-vlan.json') as CrawledDevice[];
const inside = (a: string) => a.startsWith('127.31.1.');

let clock = 1_767_225_600_000;
const review = (page: Parameters<typeof reconcile>[0]['page'], devices: CrawledDevice[]) => {
  const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt: (clock += 60_000) });
  return reconcile({ page, topo, devices, inScope: inside, tellNotFound: true });
};
const drawn = applyChanges({ nodes: [], edges: [] }, review({ nodes: [], edges: [] }, before));

describe('a second run after a trunk lost a VLAN', () => {
  it('says which trunk lost it and whose root port moved, and nothing of the others', () => {
    const changes = review(drawn, after);
    const findings = changes.filter((c) => !c.aside);
    expect(findings.map((c) => [c.title, c.details])).toEqual([
      ['ACC-3', ['Spanning tree VLAN0030: root port Po1 → Te1/1/3']],
      ['DIST-1', ['Trunks Twe1/0/5, Twe1/0/6, Po13: VLAN 30 no longer carried']],
    ]);
    expect(findings.every((c) => c.accept)).toBe(true);
    // Every other device that was read is listed, and is no finding.
    const others = changes.filter((c) => c.aside === 'reread');
    expect(others.map((c) => c.title).sort()).toEqual(['ACC-1', 'ACC-2', 'CORE-1', 'CORE-2', 'DIST-2']);
    expect(others.every((c) => c.details.length === 1 && c.details[0]!.endsWith(' read again'))).toBe(true);
  });

  it('says nothing of a network that did not change, nor again once what changed was applied', () => {
    expect(review(drawn, before).filter((c) => !c.aside)).toEqual([]);
    const applied = applyChanges(drawn, review(drawn, after).filter((c) => c.accept));
    expect(review(applied, after).filter((c) => !c.aside)).toEqual([]);
    // Mended, the third run says so in the same terms.
    expect(review(applied, before).filter((c) => !c.aside).map((c) => c.details)).toEqual([
      ['Spanning tree VLAN0030: root port Te1/1/3 → Po1, Te1/1/3 blocked now'],
      ['Trunks Twe1/0/5, Twe1/0/6, Po13: VLAN 30 now carried'],
    ]);
  });
});

describe('a table a whole reading found empty', () => {
  const changed = (name: string, how: Partial<CrawledDevice>) => before.map((d) => (d.hostname === name ? { ...d, ...how } : d));
  const held = (page: Parameters<typeof reconcile>[0]['page'], name: string) =>
    (page.nodes.find((n) => (n.data as { label?: string }).label === name)!.data as { inventory?: DeviceInventory }).inventory!;

  it('is emptied, and the review says so', () => {
    const changes = review(drawn, changed('DIST-1', { routes: [], emptyTables: ['routes'], spanningTree: [], spanningTreeOff: true }));
    const mine = changes.filter((c) => c.title === 'DIST-1' && c.subject === 'device');
    const routes = held(drawn, 'DIST-1').routes.length;
    const trees = held(drawn, 'DIST-1').spanningTree.length;
    expect(routes).toBeGreaterThan(0);
    expect(mine.map((c) => [c.aside, c.accept, c.details])).toEqual([[undefined, true, [`Routes: none now, ${routes} before`, `Spanning tree: none now, ${trees} before`]]]);
    const after = held(applyChanges(drawn, changes.filter((c) => c.accept)), 'DIST-1');
    expect([after.routes, after.spanningTree, after.tableAt, after.none]).toEqual([[], [], undefined, ['routes', 'spanningTree']]);
    expect(after.ports.length).toBeGreaterThan(0);
  });

  it('comes back in one line, and is said once', () => {
    const emptied = applyChanges(drawn, review(drawn, changed('DIST-1', { routes: [], emptyTables: ['routes'] })).filter((c) => c.accept));
    expect(review(emptied, changed('DIST-1', { routes: [], emptyTables: ['routes'] })).filter((c) => !c.aside)).toEqual([]);
    const back = review(emptied, before).filter((c) => !c.aside);
    expect(back.map((c) => c.details)).toEqual([[`Routes: ${held(drawn, 'DIST-1').routes.length} now, none before`]]);
  });

  it('that was not read, or was cut short, stays with the date it was read', () => {
    for (const how of [{ routes: [] }, { routes: [], emptyTables: ['routes' as const], incomplete: { reason: 'stopped' as const, notRead: ['routes'] } }]) {
      const applied = held(applyChanges(drawn, review(drawn, changed('DIST-1', how)).filter((c) => c.accept)), 'DIST-1');
      expect(applied.routes).toEqual(held(drawn, 'DIST-1').routes);
      expect(applied.none ?? []).not.toContain('routes');
    }
  });
});

describe('two readings of one device', () => {
  const reading = (over: Partial<DeviceInventory>): DeviceInventory => ({ collectedAt: 1, ports: [], vlans: [], routes: [], spanningTree: [], ...over });
  const route = (prefix: string, nextHops: string[], over: Partial<DeviceInventory['routes'][number]> = {}) => ({ family: 4 as const, prefix, protocol: 'ospf', nextHops, ...over });

  it('names what changed in the VLANs, the ports and the routes', () => {
    const was = reading({
      vlans: [{ id: 10, name: 'DATA' }, { id: 20, name: 'VOICE' }, { id: 30, name: 'LAB' }],
      ports: [
        { port: 'Gi1/0/1', status: 'connected', speed: 'a-1000', duplex: 'a-full', mode: 'access', vlan: 10 },
        { port: 'Gi1/0/2', status: 'connected', mode: 'access', vlan: 10 },
        { port: 'Gi1/0/3', status: 'connected', mode: 'access', vlan: 10 },
        { port: 'Gi1/0/4', status: 'notconnect', speed: 'auto', mode: 'access', vlan: 10 },
      ],
      routes: [route('10.0.0.0/8', ['192.0.2.1', '192.0.2.5']), route('0.0.0.0/0', ['192.0.2.1']), route('198.51.100.0/24', [], { protocol: 'connected', interface: 'Vlan10' })],
      spanningTree: [{ instance: 'VLAN0010', isRoot: false, rootBridge: '0200.0000.0001', rootPort: 'Port-channel1', blocked: [] }],
    });
    const now = reading({
      vlans: [{ id: 10, name: 'DATA' }, { id: 20, name: 'PHONES' }, { id: 40, name: 'GUEST' }],
      ports: [
        { port: 'GigabitEthernet1/0/1', status: 'connected', speed: '100', duplex: 'half', mode: 'access', vlan: 10 },
        { port: 'Gi1/0/2', status: 'notconnect', mode: 'access', vlan: 10 },
        { port: 'Gi1/0/3', status: 'notconnect', mode: 'access', vlan: 10 },
        { port: 'Gi1/0/4', status: 'connected', speed: 'a-1000', mode: 'access', vlan: 20 },
      ],
      routes: [route('10.0.0.0/8', ['192.0.2.1']), route('198.51.100.0/24', [], { protocol: 'connected', interface: 'Vlan10' }), route('203.0.113.0/24', ['192.0.2.5'])],
      spanningTree: [{ instance: 'VLAN0010', isRoot: true, rootBridge: '0200.0000.0002', blocked: [] }],
    });
    expect(inventoryChanges(was, now)).toEqual([
      'Spanning tree VLAN0010: this device is the root now',
      'VLAN gone: 30 (LAB)',
      'VLAN new: 40 (GUEST)',
      'VLAN 20: name VOICE → PHONES',
      'Port GigabitEthernet1/0/1: a-1000 a-full → 100 half',
      'Ports Gi1/0/2, Gi1/0/3: connected → notconnect',
      'Port Gi1/0/4: notconnect → connected, access VLAN 10 → 20',
      'Route gone: 0.0.0.0/0',
      'Route new: 203.0.113.0/24',
      'Route 10.0.0.0/8: next hop 192.0.2.1, 192.0.2.5 → 192.0.2.1',
    ]);
    // Cut short, the reading takes nothing away; and against one cut short nothing is new.
    expect(inventoryChanges(was, now, { nowInPart: true }).filter((l) => / gone/.test(l))).toEqual([]);
    expect(inventoryChanges(was, now, { earlierInPart: true }).filter((l) => / new/.test(l))).toEqual([]);
  });

  it('finds no difference in what one of them did not read, or read in other words', () => {
    const was = reading({
      ports: [{ port: 'Po1', status: 'connected', mode: 'trunk', vlan: 1, trunkVlans: '10,20' }],
      routes: [route('192.0.2.1/32', [], { protocol: 'connected', interface: 'Loopback0' }), route('10.0.0.0/8', ['192.0.2.9']), route('FF00::/8', [], { family: 6, protocol: 'local', interface: 'Null0' })],
      vlans: [{ id: 10, name: 'DATA' }],
    });
    // The trunk's VLANs not read, a protocol nobody named, one family alone.
    expect(inventoryChanges(was, reading({
      ports: [{ port: 'Port-channel1', status: 'connected', mode: 'trunk' }],
      routes: [route('192.0.2.1/32', [], { protocol: 'local', interface: 'Lo0' }), route('10.0.0.0/8', ['192.0.2.9'], { protocol: 'other' })],
    }))).toEqual([]);
    expect(inventoryChanges(undefined, was)).toEqual([]);
    // A table left as an earlier run read it was not read again.
    expect(inventoryChanges(was, { ...was, vlans: [{ id: 20, name: 'VOICE' }], tableAt: { vlans: 1 } })).toEqual([]);
  });

  it('says of a trunk that carries nothing now what it carried, and tells it from one whose list was not read', () => {
    const of = (trunkVlans: number[], carriesNone?: boolean) =>
      inventoryOf({ ...before[0]!, ports: [{ port: 'Po14', status: 'connected' }] as CrawledDevice['ports'], portVlans: [{ port: 'Po14', mode: 'trunk', vlan: 1, trunkVlans, ...(carriesNone ? { carriesNone } : {}) }], vlans: [], routes: [], spanningTree: [] }, 1)!;
    expect(inventoryChanges(of([30]), of([], true))).toEqual(['Trunk Po14: VLAN 30 no longer carried']);
    expect(inventoryChanges(of([], true), of([30]))).toEqual(['Trunk Po14: VLAN 30 now carried']);
    expect(inventoryChanges(of([30]), of([]))).toEqual([]);
    expect(inventoryChanges(of([], true), of([], true))).toEqual([]);
  });

  it('compares a table of a hundred thousand routes without copying it for each', () => {
    const table = (hop: string) => reading({ routes: Array.from({ length: 100_000 }, (_, i) => route(`10.${i >> 16}.${(i >> 8) & 255}.${i & 255}/32`, [hop])) });
    const [was, now] = [table('192.0.2.1'), table('192.0.2.5')];
    const began = performance.now();
    expect(inventoryChanges(was, now)).toEqual(['Routes 10.0.0.0/32, 10.0.0.1/32, 10.0.0.2/32, 10.0.0.3/32, 10.0.0.4/32, 10.0.0.5/32 and 99994 more: next hop 192.0.2.1 → 192.0.2.5']);
    // Quadratic, this is minutes; the bound leaves room for a slow machine.
    expect(performance.now() - began).toBeLessThan(within(10_000));
  });

  it('counts what a line has no room for', () => {
    const many = (n: number, status: string) => Array.from({ length: n }, (_, i) => ({ port: `Gi1/0/${i + 1}`, status }));
    expect(inventoryChanges(reading({ ports: many(48, 'connected') }), reading({ ports: many(48, 'notconnect') }))).toEqual([
      'Ports Gi1/0/1, Gi1/0/2, Gi1/0/3, Gi1/0/4, Gi1/0/5, Gi1/0/6 and 42 more: connected → notconnect',
    ]);
    const renamed = (to: string) => reading({ vlans: Array.from({ length: 9 }, (_, i) => ({ id: i + 2, name: `V${i}${to}` })) });
    expect(inventoryChanges(renamed('a'), renamed('b')).at(-1)).toBe('and 5 more changes of that table');
  });
});
