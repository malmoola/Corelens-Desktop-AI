import { describe, expect, it } from 'vitest';

import { inferredSwitches, selectAttached } from './attached';
import { foldEarlierDraws, foldedMessage } from './earlierDraws';
import type { CrawledDevice, Neighbor } from './ipc';
import { applyChanges, reconcile } from './reconcile';
import { buildTopology } from './topology';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

type Page = { nodes: TopoNode[]; edges: TopoEdge[] };

const device = (id: string, label: string, over: Partial<DeviceNodeData> = {}, at = { x: 0, y: 0 }): TopoNode =>
  ({ id, type: 'device', position: at, width: 176, height: 96, data: { label, deviceType: 'access-switch', tags: ['discovered'], addresses: [], locked: false, maintenance: false, showDetails: true, ...over } }) as TopoNode;
const link = (id: string, source: string, target: string, data: Partial<LinkData> = {}, handles: [string, string] = ['b', 't']): TopoEdge =>
  ({ id, source, target, sourceHandle: handles[0], targetHandle: handles[1], type: 'live', data: { sourcePortLabel: '', targetPortLabel: '', label: '', enabled: true, maintenance: false, healthRule: { type: 'both-endpoints' }, ...data } }) as TopoEdge;

/**
 * One draw as the import used to make it, onto whatever the page holds: a
 * fresh unmanaged switch for the crowd on SW1 Gi0/5 where the earlier
 * one stands, a cable up from it, a cable from it to each host behind the
 * port (the hosts themselves are found again and not drawn twice), and the
 * cable between the two switches written once more.
 */
function oldDraw(page: Page, n: number, macs = 3): Page {
  const first = page.nodes.length === 0;
  const nodes = [...page.nodes];
  const edges = [...page.edges];
  if (first) {
    nodes.push(device('sw1', 'SW1', {}, { x: 400, y: 0 }), device('sw2', 'SW2', {}, { x: 800, y: 0 }));
    for (let h = 1; h <= 3; h++) nodes.push(device(`h${h}`, `host-${h}`, { deviceType: 'generic', tags: ['seen-only', 'attached'], switchPort: 'Unmanaged switch on Gi0/5' }, { x: 200 * h, y: 400 }));
  }
  const copy = `inferred-${n}`;
  nodes.push(device(copy, 'Unmanaged switch on Gi0/5', {
    tags: ['inferred', 'attached'],
    switchPort: 'SW1 Gi0/5',
    discoveredVia: 'Inferred from the MAC table',
    notes: `${macs} addresses are learned on SW1 Gi0/5 and nothing on that port answered LLDP or CDP. Something is bridging them — a switch, a hub or a virtual bridge. What it is was not discovered; that it is there was.`,
  }, { x: 240, y: 200 }));
  edges.push(link(`up-${n}`, 'sw1', copy, { sourcePortLabel: 'Gi0/5', healthRule: { type: 'follow-source' } }));
  for (let h = 1; h <= 3; h++) edges.push(link(`down-${n}-${h}`, copy, `h${h}`, { healthRule: { type: 'follow-source' } }));
  edges.push(link(`cable-${n}`, 'sw1', 'sw2', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/2', notes: 'Discovered: GigabitEthernet0/1 ↔ GigabitEthernet0/2' }));
  return { nodes, edges };
}
const threeDraws = (): Page => oldDraw(oldDraw(oldDraw({ nodes: [], edges: [] }, 1), 2, 4), 3);
const ids = (xs: readonly { id: string }[]) => xs.map((x) => x.id);

describe('a page an earlier import drew three times', () => {
  it('holds a stack of the same unmanaged switch and every link three times', () => {
    const page = threeDraws();
    expect(page.nodes.filter((n) => (n.data as DeviceNodeData).label === 'Unmanaged switch on Gi0/5')).toHaveLength(3);
    expect(page.edges).toHaveLength(15);
  });

  it('is folded to one unmanaged switch, one cable up, one to each host and one between the switches', () => {
    const page = threeDraws();
    const f = foldEarlierDraws(page);
    expect(ids(f.nodes)).toEqual(['sw1', 'sw2', 'h1', 'h2', 'h3', 'inferred-1']);
    expect(ids(f.edges)).toEqual(['up-1', 'down-1-1', 'down-1-2', 'down-1-3', 'cable-1']);
    expect([f.devices, f.links]).toEqual([2, 10]);
    // The kept links are the page's own objects, as they were.
    expect(f.edges[0]).toBe(page.edges[0]);
    expect(foldedMessage(f)).toBe('Tidied what earlier draws left on the page: 2 repeated copies of unmanaged switches folded into the ones kept and 10 links written more than once removed.');
    // Folded again, nothing more goes.
    const again = foldEarlierDraws(f);
    expect([again.devices, again.links, again.nodes.length, again.edges.length]).toEqual([0, 0, 6, 5]);
    expect(foldedMessage(again)).toBeNull();
  });

  it('keeps the copy a person changed, and moves the others\' links to it', () => {
    const page = threeDraws();
    const noted = { ...page, nodes: page.nodes.map((n) => (n.id === 'inferred-2' ? ({ ...n, data: { ...n.data, notes: 'The small switch under the reception desk.' } } as TopoNode) : n)) };
    const f = foldEarlierDraws(noted);
    expect(ids(f.nodes)).toEqual(['sw1', 'sw2', 'h1', 'h2', 'h3', 'inferred-2']);
    // The oldest links are the ones kept, now ending at the copy that stays.
    expect(f.edges.map((e) => `${e.id}:${e.source}>${e.target}`)).toEqual(['up-1:sw1>inferred-2', 'down-1-1:inferred-2>h1', 'down-1-2:inferred-2>h2', 'down-1-3:inferred-2>h3', 'cable-1:sw1>sw2']);
    expect([f.devices, f.links]).toEqual([2, 10]);

    // Two copies a person changed both stay, each with its own links; only the untouched one is folded.
    const two = { ...noted, nodes: noted.nodes.map((n) => (n.id === 'inferred-3' ? ({ ...n, data: { ...n.data, rack: 'Rack 4' } } as TopoNode) : n)) };
    const g = foldEarlierDraws(two);
    expect(ids(g.nodes)).toEqual(['sw1', 'sw2', 'h1', 'h2', 'h3', 'inferred-2', 'inferred-3']);
    expect(g.devices).toBe(1);
    expect(g.edges.filter((e) => e.source === 'inferred-3' || e.target === 'inferred-3')).toHaveLength(4);
  });

  it('keeps a copy whose written note a person added to', () => {
    const page = threeDraws();
    const added = { ...page, nodes: page.nodes.map((n) => (n.id === 'inferred-2' ? ({ ...n, data: { ...n.data, notes: `${(n.data as { notes: string }).notes} The hub under desk 4.` } } as TopoNode) : n)) };
    const f = foldEarlierDraws(added);
    expect(ids(f.nodes)).toContain('inferred-2');
  });

  it('never removes a device or a link with a check on it', () => {
    const page = threeDraws();
    const f = foldEarlierDraws(page, new Set(['inferred-3', 'cable-2']));
    // The copy with a check is the one kept; the link with a check stays and its older twin goes.
    expect(ids(f.nodes)).toEqual(['sw1', 'sw2', 'h1', 'h2', 'h3', 'inferred-3']);
    expect(ids(f.edges).filter((id) => id.startsWith('cable'))).toEqual(['cable-2']);
  });

  it('leaves alone what a person drew or changed, and what is not a copy', () => {
    const page = threeDraws();
    const more: Page = {
      nodes: [
        ...page.nodes,
        // Another crowd, on another port: one switch, drawn once.
        device('other', 'Unmanaged switch on Gi0/7', { tags: ['inferred', 'attached'], switchPort: 'SW1 Gi0/7', discoveredVia: 'Inferred from the MAC table' }),
        // A copy somebody renamed is that person's device now.
        device('renamed', 'Reception switch', { tags: ['inferred', 'attached'], switchPort: 'SW1 Gi0/5', discoveredVia: 'Inferred from the MAC table' }),
      ],
      edges: [
        ...page.edges,
        // Drawn by hand between the two switches, on the same ports, twice.
        link('hand-1', 'sw1', 'sw2', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/2' }),
        link('hand-2', 'sw1', 'sw2', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/2' }),
        // A copy of the discovered cable somebody coloured, and one with a corner placed by hand.
        link('coloured', 'sw1', 'sw2', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/2', notes: 'Discovered: GigabitEthernet0/1 ↔ GigabitEthernet0/2', color: '#aa0000', colorMode: 'fixed' }),
        link('bent', 'sw1', 'sw2', { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/2', notes: 'Discovered: GigabitEthernet0/1 ↔ GigabitEthernet0/2', waypoints: [{ x: 600, y: 80 }] }),
        // The same cable on other ports is another cable.
        link('second-cable', 'sw1', 'sw2', { sourcePortLabel: 'Gi0/3', targetPortLabel: 'Gi0/4', notes: 'Discovered: GigabitEthernet0/3 ↔ GigabitEthernet0/4' }),
        // Two plain links somebody drew to a host: hand-drawn links are judged by hand.
        link('hand-host-1', 'sw2', 'h1', { healthRule: { type: 'manual' } }),
        link('hand-host-2', 'sw2', 'h1', { healthRule: { type: 'manual' } }),
        link('to-other', 'sw1', 'other', { sourcePortLabel: 'Gi0/7', healthRule: { type: 'follow-source' } }),
        link('to-renamed', 'sw1', 'renamed', { sourcePortLabel: 'Gi0/5', healthRule: { type: 'follow-source' } }),
      ],
    };
    const f = foldEarlierDraws(more);
    for (const id of ['other', 'renamed']) expect(ids(f.nodes)).toContain(id);
    for (const id of ['hand-1', 'hand-2', 'hand-host-1', 'hand-host-2', 'coloured', 'bent', 'second-cable', 'to-other', 'to-renamed']) expect(ids(f.edges)).toContain(id);
    expect([f.devices, f.links]).toEqual([2, 10]);
  });

  it('takes a link written the other way round, or leaving by other sides, for the same link', () => {
    const cable = { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi0/2', notes: 'Discovered: GigabitEthernet0/1 ↔ GigabitEthernet0/2', direction: 'forward' as const };
    const page: Page = {
      nodes: [device('sw1', 'SW1'), device('sw2', 'SW2')],
      edges: [
        link('a', 'sw1', 'sw2', cable),
        // Drawn from the other end: the labels and the arrow turned with it.
        link('b', 'sw2', 'sw1', { ...cable, sourcePortLabel: 'Gi0/2', targetPortLabel: 'Gi0/1', direction: 'reverse' }),
        // The devices had been moved before this draw, so it leaves by other sides.
        link('c', 'sw1', 'sw2', cable, ['r', 'l']),
        // The same ends with the arrow the other way says something else.
        link('d', 'sw1', 'sw2', { ...cable, direction: 'reverse' }),
      ],
    };
    const f = foldEarlierDraws(page);
    expect(ids(f.edges)).toEqual(['a', 'd']);
    // Sides a person pinned are that person's, and such a copy stays.
    const pinned = foldEarlierDraws({ ...page, edges: [page.edges[0]!, link('p1', 'sw1', 'sw2', { ...cable, pinnedSides: true }, ['r', 'l']), link('p2', 'sw1', 'sw2', { ...cable, pinnedSides: true }, ['t', 'b'])] });
    expect(ids(pinned.edges)).toEqual(['a', 'p1', 'p2']);
  });
});

describe('a result drawn onto a page that holds what the import itself wrote, three times over', () => {
  const neighbour = (name: string, local: string, remote: string, ip: string): Neighbor => ({
    deviceId: name, shortName: name, addresses: [{ ip, interface: null, isManagement: true }], localInterface: local, remoteInterface: remote, platform: null,
    serial: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'lldp', chassisId: null, vendor: null,
  });
  const crawled = (hostname: string, address: string, over: Partial<CrawledDevice> = {}): CrawledDevice => ({
    hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address, class: 'switch', platform: null, serial: null, version: null,
    neighbors: [], hops: 0, reachedBy: 'ssh', attached: [], ...over,
  });
  const result = () => ({
    devices: [
      crawled('SW1', '192.0.2.7', {
        neighbors: [neighbour('SW2', 'Gi0/1', 'Gi0/2', '192.0.2.8')],
        attached: [1, 2, 3].map((i) => ({ mac: `02:5e:00:00:90:0${i}`, port: 'Gi0/5', portKind: 'switch_port' as const, address: `192.0.2.10${i}`, vendor: null, hostname: `till-${i}`, class: null, portPopulation: 3 })),
      }),
      crawled('SW2', '192.0.2.8', { hops: 1, neighbors: [neighbour('SW1', 'Gi0/2', 'Gi0/1', '192.0.2.7')] }),
    ],
    notVisited: [],
  });
  const draw = (page: Page) => {
    const src = result();
    const chosen = selectAttached(src.devices, {});
    const topo = buildTopology(src, 'p', { attached: chosen, inferred: inferredSwitches(chosen), existingNodes: page.nodes, existingEdges: page.edges });
    const changes = reconcile({ page, topo, devices: src.devices, inScope: null });
    return applyChanges(page, changes.filter((c) => c.accept));
  };
  const picture = (page: { nodes: readonly TopoNode[]; edges: readonly TopoEdge[] }) => {
    const label = (id: string) => (page.nodes.find((n) => n.id === id)!.data as DeviceNodeData).label;
    return {
      devices: page.nodes.map((n) => (n.data as DeviceNodeData).label).sort(),
      links: page.edges.map((e) => `${label(e.source)} ${(e.data as LinkData).sourcePortLabel} > ${label(e.target)} ${(e.data as LinkData).targetPortLabel}`.replace(/ +/g, ' ').trim()).sort(),
    };
  };

  it('comes out as the page drawn once', () => {
    const once = draw({ nodes: [], edges: [] });
    expect(picture(once)).toEqual({
      devices: ['SW1', 'SW2', 'Unmanaged switch on Gi0/5', 'till-1', 'till-2', 'till-3'],
      links: ['SW1 Gi0/5 > Unmanaged switch on Gi0/5', 'SW2 Gi0/2 > SW1 Gi0/1', 'Unmanaged switch on Gi0/5 > till-1', 'Unmanaged switch on Gi0/5 > till-2', 'Unmanaged switch on Gi0/5 > till-3'],
    });
    // Two more draws as they used to be made: the unmanaged switch again
    // where it stands, with every link it has, and the cable between the
    // switches written again.
    const inferred = once.nodes.find((n) => ((n.data as DeviceNodeData).tags ?? []).includes('inferred'))!;
    const cable = once.edges.find((e) => ((e.data as LinkData).notes ?? '').startsWith('Discovered:'))!;
    const thrice: Page = { nodes: [...once.nodes], edges: [...once.edges] };
    for (const n of [2, 3]) {
      thrice.nodes.push({ ...inferred, id: `${inferred.id}-${n}`, data: { ...inferred.data } } as TopoNode);
      for (const e of once.edges) {
        if (e.source === inferred.id) thrice.edges.push({ ...e, id: `${e.id}-${n}`, source: `${inferred.id}-${n}` } as TopoEdge);
        if (e.target === inferred.id) thrice.edges.push({ ...e, id: `${e.id}-${n}`, target: `${inferred.id}-${n}` } as TopoEdge);
      }
      thrice.edges.push({ ...cable, id: `${cable.id}-${n}` } as TopoEdge);
    }
    expect([thrice.nodes.length, thrice.edges.length]).toEqual([8, 15]);

    // The same result drawn again adds nothing, and the fold leaves the page drawn once.
    const again = draw(thrice);
    expect([again.nodes.length, again.edges.length]).toEqual([8, 15]);
    const f = foldEarlierDraws(again);
    expect([f.devices, f.links]).toEqual([2, 10]);
    expect(picture(f)).toEqual(picture(once));
    expect(f.nodes.map((n) => n.id)).toEqual(once.nodes.map((n) => n.id));
    expect(f.edges.map((e) => e.id)).toEqual(once.edges.map((e) => e.id));
  });
});
