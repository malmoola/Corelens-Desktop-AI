import { describe, expect, it } from 'vitest';

import type { Change } from './reconcile';
import { listedIdentities, reviewable } from './reviewFilter';
import type { TopoEdge, TopoNode } from '../state/store';

const node = (id: string, label: string, address: string, tags: string[] = []): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, addresses: [{ id: `${id}-a`, label: 'x', address, isPrimary: true }], tags } }) as unknown as TopoNode;
const addDevice = (n: TopoNode): Change => ({ id: `c-${n.id}`, kind: 'added', subject: 'device', accept: true, addNodes: [n] }) as unknown as Change;
const addLink = (id: string, source: string, target: string): Change =>
  ({ id, kind: 'added', subject: 'link', accept: true, addEdges: [{ id, source, target }] }) as unknown as Change;

describe('what of a crawl reaches the review', () => {
  // Invented names and documentation addresses.
  const sw = node('sw', 'CORE-SW1', '192.0.2.10');
  const printer = node('prn', 'PRN-1', '192.0.2.40', ['seen-only', 'attached']);
  const unmanaged = node('hub', 'Unmanaged switch', '', ['inferred', 'attached']);
  const unticked = node('rtr', 'EDGE-RTR1', '192.0.2.1');
  const topo = { nodes: [sw, printer, unmanaged, unticked] };
  const changes = [addDevice(sw), addDevice(printer), addDevice(unmanaged), addDevice(unticked), addLink('l1', 'sw', 'prn'), addLink('l2', 'sw', 'rtr')];
  // Only CORE-SW1's row is ticked.
  const keep = new Set(['a:192.0.2.10']);

  it('keeps the silent devices the Add button counted, and their links', () => {
    const ids = reviewable(changes, { nodes: [] }, topo, keep).map((c) => c.id);
    expect(ids).toContain('c-prn');
    expect(ids).toContain('c-hub');
    expect(ids).toContain('l1');
  });

  it('still leaves out an unticked crawled device and the link to it', () => {
    const ids = reviewable(changes, { nodes: [] }, topo, keep).map((c) => c.id);
    expect(ids).not.toContain('c-rtr');
    expect(ids).not.toContain('l2');
    expect(ids).toContain('c-sw');
  });

  // Two access switches plugged into one unmanaged switch stood loose: it is
  // no row of the table, so it was never ticked, and the review dropped it
  // and every link to it.
  it('keeps the unmanaged switch that joins ticked devices, which no row could tick', () => {
    const acc = (n: number) => node(`acc${n}`, `ACC-${n}`, `192.0.2.2${n}`);
    const hub = node('seg', 'Unmanaged switch on CORE-SW1 Gi1/0/10', '', ['seen-only']);
    const nodes = [sw, acc(1), acc(2), hub, unticked];
    const link = (id: string, source: string, target: string) => ({ id, source, target }) as unknown as TopoEdge;
    const edges = [link('h1', 'sw', 'seg'), link('h2', 'acc1', 'seg'), link('h3', 'acc2', 'seg'), link('r1', 'sw', 'rtr'), link('r2', 'acc1', 'rtr')];
    const all = [...nodes.map(addDevice), ...edges.map((e) => addLink(e.id, e.source, e.target))];
    const table = listedIdentities([{ name: 'CORE-SW1', address: '192.0.2.10' }, { name: 'ACC-1', address: '192.0.2.21' }, { name: 'ACC-2', address: '192.0.2.22' }, { name: 'EDGE-RTR1', address: '192.0.2.1' }]);
    const ids = (ticked: string[]) => reviewable(all, { nodes: [] }, { nodes, edges }, new Set(ticked), table).map((c) => c.id);
    const three = ids(['a:192.0.2.10', 'a:192.0.2.21', 'a:192.0.2.22']);
    expect(three).toEqual(expect.arrayContaining(['c-seg', 'h1', 'h2', 'h3']));
    // A row left unticked stays out, though it joins two that are ticked.
    expect(three).not.toContain('c-rtr');
    // With one of its devices alone it joins nothing.
    expect(ids(['a:192.0.2.21'])).not.toContain('c-seg');
    // Devices on the page already count: all of them drawn, with nothing
    // ticked but what is there, and one of them new.
    const beside = (drawn: TopoNode[], fresh: TopoNode[], ticked: string[]) => reviewable(
      [...fresh.map(addDevice), ...edges.map((e) => addLink(e.id, e.source, e.target))],
      { nodes: drawn }, { nodes: fresh, edges }, new Set(ticked), table,
    ).map((c) => c.id);
    expect(beside([sw, acc(1), acc(2)], [hub], ['a:192.0.2.10'])).toEqual(expect.arrayContaining(['c-seg', 'h1', 'h2', 'h3']));
    expect(beside([sw], [acc(1), hub], ['a:192.0.2.21'])).toEqual(expect.arrayContaining(['c-seg', 'h1', 'h2']));
  });

  it('leaves out what is only told to the report above the review', () => {
    const told = { id: 'not-found:old', kind: 'removed', subject: 'device', accept: false, reportOnly: true, at: { nodeId: 'old' } } as unknown as Change;
    const offered = { id: 'remove:old', kind: 'removed', subject: 'device', accept: false, removeNodeIds: ['old'] } as unknown as Change;
    const ids = reviewable([...changes, told, offered], { nodes: [node('old', 'OLD-SW', '192.0.2.99')] }, topo, keep).map((c) => c.id);
    expect(ids).not.toContain('not-found:old');
    expect(ids).toContain('remove:old');
  });

  it('leaves out a location offered for a device that will not be placed', () => {
    const location = (id: string): Change =>
      ({ id: `location:${id}`, kind: 'changed', subject: 'device', accept: false, patch: { id, data: { rack: 'Lab rack 1' } } }) as unknown as Change;
    const drawn = node('old', 'OLD-SW', '192.0.2.99');
    const ids = reviewable([...changes, location('sw'), location('rtr'), location('old')], { nodes: [drawn] }, topo, keep).map((c) => c.id);
    expect(ids).toContain('location:sw');
    expect(ids).toContain('location:old');
    expect(ids).not.toContain('location:rtr');
  });
});
