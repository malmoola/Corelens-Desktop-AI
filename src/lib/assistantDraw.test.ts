/**
 * A discovery run drawn on a page at the assistant's asking.
 *
 * Every name and address here is invented.
 */
import { describe, expect, it } from 'vitest';

import { planDraw } from './assistantDraw';
import type { CrawledDevice } from './ipc';
import { newPage } from './pages';
import type { ProjectDocument, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

let made = 0;
const uid = () => `d${++made}`;

const drawn = (id: string, label: string, address: string, x: number, more: Record<string, unknown> = {}): TopoNode =>
  ({
    id, type: 'device', position: { x, y: 100 }, width: 76, height: 76,
    data: { label, deviceType: 'core-switch', tags: [], addresses: [{ id: `a-${id}`, label: 'Management', address, isPrimary: true }], ...more },
  }) as unknown as TopoNode;

const read = (hostname: string, address: string, neighbour?: { name: string; address: string }): CrawledDevice => ({
  hostname, address, addresses: [], probeTarget: address, class: 'switch', platform: null, serial: null, version: null,
  neighbors: neighbour
    ? [{
        deviceId: neighbour.name, shortName: neighbour.name, addresses: [{ ip: neighbour.address, interface: null, isManagement: true }],
        localInterface: 'Ethernet1/1', remoteInterface: 'Ethernet1/1', platform: null, serial: null, capabilities: ['Switch'], version: null,
        class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null,
      }]
    : [],
  hops: 0, reachedBy: 'ssh', attached: [], portChannels: [],
});

const data = (n: TopoNode) => n.data as DeviceNodeData;

describe('a run drawn on a new page', () => {
  it('lays out a device the project holds locked on another page, free to move, and leaves that one locked', () => {
    const core = newPage('Core', 'p1');
    core.nodes = [drawn('n1', 'CORE-1', '192.0.2.1', 100, { locked: true, sshCredentialId: 'cred-1' }), drawn('n2', 'CORE-2', '192.0.2.2', 500, { locked: true })];
    const doc: ProjectDocument = { pages: [core], activePageId: 'p1', probes: [] };
    const source = { devices: [read('CORE-1', '192.0.2.1', { name: 'CORE-2', address: '192.0.2.2' }), read('CORE-2', '192.0.2.2', { name: 'CORE-1', address: '192.0.2.1' }), read('ACC-1', '192.0.2.11', { name: 'CORE-1', address: '192.0.2.1' })], notVisited: [] };
    const plan = planDraw(doc, source, { run: 'r1', runKind: 'crawl', newPage: 'Run' }, {}, 'p', uid);
    if (!plan.ok) throw new Error(plan.problems.join(' | '));
    const page = plan.doc.pages.find((p) => p.name === 'Run')!;
    expect(page.nodes.map((n) => data(n).label).sort()).toEqual(['ACC-1', 'CORE-1', 'CORE-2']);
    // The project's own device, with its login, in a drawing of its own.
    const one = page.nodes.find((n) => data(n).label === 'CORE-1')!;
    expect(data(one).sshCredentialId).toBe('cred-1');
    for (const n of page.nodes) {
      expect(data(n).locked, data(n).label).toBeFalsy();
      expect(data(n).placedBy, data(n).label).toBe('layout');
    }
    // Laid out whole: the two cores level with one another, and the access
    // switch plugged into one of them under it.
    const two = page.nodes.find((n) => data(n).label === 'CORE-2')!;
    const acc = page.nodes.find((n) => data(n).label === 'ACC-1')!;
    expect(one.position.y).toBe(two.position.y);
    expect(acc.position.y).toBeGreaterThan(one.position.y);
    expect(acc.position.x).toBe(one.position.x);
    // And each at the size a page of symbols draws it.
    for (const n of page.nodes) expect([n.width, n.height], data(n).label).toEqual([76, 76]);
    expect(plan.doc.pages[0]!.nodes).toEqual(core.nodes);
  });
});

/** Two boxes behind one address, each on its own port. Where the next login
 *  to a device goes is the engineer's to say: a drawing asked for by the
 *  assistant never sets it on a device the run does not name as that one. */
describe('the port a run logged in on', () => {
  const at = (hostname: string, sshPort: number, serial: string | null = null) => ({ ...read(hostname, '192.0.2.1'), sshPort, serial });
  const plan = (mine: TopoNode, met: CrawledDevice, newPageName?: string) => {
    const core = newPage('Core', 'p1');
    core.nodes = [mine];
    const doc: ProjectDocument = { pages: [core], activePageId: 'p1', probes: [] };
    const out = planDraw(doc, { devices: [met], notVisited: [] }, { run: 'r1', runKind: 'collection', ...(newPageName ? { newPage: newPageName } : {}) }, {}, 'p', uid);
    if (!out.ok) throw new Error(out.problems.join(' | '));
    return out;
  };
  const byName = (out: ReturnType<typeof plan>, label: string) => out.doc.pages.flatMap((p) => p.nodes).filter((n) => data(n).label === label).map((n) => data(n).sshPort);

  it('is not written on a device of another name, which is drawn as its own', () => {
    for (const page of [undefined, 'Run']) {
      const out = plan(drawn('n1', 'EDGE-A', '192.0.2.1', 100, { hostname: 'EDGE-A' }), at('EDGE-B', 2202), page);
      expect(byName(out, 'EDGE-A')).toEqual([undefined]);
      expect(byName(out, 'EDGE-B')).toEqual([2202]);
    }
  });

  it('nor on one drawn with a label alone, which is left as it is and said', () => {
    const mine = drawn('n1', 'EDGE-A', '192.0.2.1', 100);
    const out = plan(mine, at('EDGE-B', 2202));
    expect(out.doc.pages[0]!.nodes.map(data)).toEqual([data(mine)]);
    expect(out.summary).toContain('EDGE-A');
    expect(out.summary).toContain('2202');
    // Nor on a drawing of it made on a page of its own.
    expect(byName(plan(mine, at('EDGE-B', 2202), 'Run'), 'EDGE-A').filter(Boolean)).toEqual([]);
  });

  it('is written where the run names the device, by its name or its serial', () => {
    expect(byName(plan(drawn('n1', 'EDGE-A', '192.0.2.1', 100), at('edge-a.example.test', 2202)), 'EDGE-A')).toEqual([2202]);
    const serial = 'FOC0000TEST';
    expect(byName(plan(drawn('n1', 'Core', '192.0.2.1', 100, { serial }), at('EDGE-A', 2202, serial)), 'Core')).toEqual([2202]);
  });
});

describe('a run drawn on a page that holds a port-channel and its cables', () => {
  const channel = (name: string, address: string, far: { name: string; address: string }, over: Partial<CrawledDevice>): CrawledDevice => {
    const one = read(name, address, far);
    return { ...one, neighbors: ['Ethernet1/1', 'Ethernet1/2'].map((p) => ({ ...one.neighbors[0]!, localInterface: p, remoteInterface: p })), portChannels: [{ name: 'Po1', protocol: 'LACP', members: ['Ethernet1/1', 'Ethernet1/2'] }], ...over };
  };
  const [a, b] = [{ name: 'CORE-1', address: '192.0.2.1' }, { name: 'CORE-2', address: '192.0.2.2' }];
  const whole = { devices: [channel(a.name, a.address, b, {}), channel(b.name, b.address, a, {})], notVisited: [], readAt: 1_767_225_600_000 };

  it('says that it folded the cables into the port-channel, and does so', () => {
    const empty: ProjectDocument = { pages: [newPage('Core', 'p1')], activePageId: 'p1', probes: [] };
    const first = planDraw(empty, whole, { run: 'r1', runKind: 'collection' }, {}, 'p', uid);
    if (!first.ok) throw new Error(first.problems.join(' | '));
    const page = first.doc.pages[0]!;
    expect(page.edges).toHaveLength(1);
    const same = planDraw(first.doc, whole, { run: 'r1', runKind: 'collection' }, {}, 'p', uid);
    expect(same.ok && same.changed).toBe(false);
    // An earlier run of the same devices leaves what the later one read.
    const past = planDraw(first.doc, { ...whole, readAt: whole.readAt - 60_000 }, { run: 'r0', runKind: 'collection' }, {}, 'p', uid);
    expect(past.ok && [past.changed, past.summary]).toEqual([false, expect.stringContaining('nothing was changed. 2 devices were read again by a later run and stay as that run read them.')]);
    // Its two cables drawn beside it, by an earlier version.
    const cable = (port: string) => ({ ...page.edges[0]!, id: `c-${port}`, data: { ...page.edges[0]!.data, bundle: undefined, sourcePortLabel: port, targetPortLabel: port, notes: `Discovered: ${port} ↔ ${port}` } });
    const left = { ...first.doc, pages: [{ ...page, edges: [...page.edges, cable('Eth1/1'), cable('Eth1/2')] as typeof page.edges }] };
    const again = planDraw(left, whole, { run: 'r1', runKind: 'collection' }, {}, 'p', uid);
    if (!again.ok) throw new Error(again.problems.join(' | '));
    expect([again.changed, again.counts.corrected, again.counts.folded]).toEqual([true, 1, 2]);
    expect(again.summary).toContain('corrected 1 link already there, folding 2 drawn cables into the port-channel they belong to');
    expect(again.doc.pages[0]!.edges.map((e) => e.id)).toEqual(page.edges.map((e) => e.id));
  });
});
