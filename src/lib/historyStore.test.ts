import { describe, expect, it } from 'vitest';

import type { HistoryEntry, ProjectPage, TopoNode } from '../state/store';
import { keptHistory, packHistory, unpackHistory } from './historyStore';

const node = (id: string, x: number): TopoNode =>
  ({ id, type: 'device', position: { x, y: 0 }, data: { label: id } }) as unknown as TopoNode;
const page = (id: string, nodes: TopoNode[]): ProjectPage =>
  ({ id, name: id, nodes, edges: [], canvas: { minimap: true } }) as unknown as ProjectPage;

describe('undo history kept between sessions', () => {
  // Three steps of one page where each step moves one device: most objects are
  // the same object in every step, as they are in the store.
  const a = node('a', 0);
  const b = node('b', 100);
  const b2 = { ...b, position: { x: 150, y: 0 } } as TopoNode;
  const b3 = { ...b, position: { x: 200, y: 0 } } as TopoNode;
  const probes: HistoryEntry['probes'] = [];
  const p1 = page('p1', [a, b]);
  const p2 = { ...p1, nodes: [a, b2] };
  const p3 = { ...p1, nodes: [a, b3] };
  const past: HistoryEntry[] = [
    { pages: [p1], activePageId: 'p1', probes },
    { pages: [p2], activePageId: 'p1', probes },
  ];
  const future: HistoryEntry[] = [{ pages: [p3], activePageId: 'p1', probes, customShapes: [] }];

  it('writes each shared object once', () => {
    const packed = packHistory(42, past, future);
    // a once, b three ways, three pages, one probe list, one shape list.
    expect(packed.pool.length).toBe(1 + 3 + 3 + 1 + 1);
    expect(packed.stamp).toBe(42);
  });

  it('carries the address register, so removing a subnet is undoable', () => {
    const ipam = { subnets: [{ id: 's1', cidr: '192.0.2.0/24', name: 'Site' }] };
    const withIpam: HistoryEntry[] = [{ pages: [p1], activePageId: 'p1', probes, ipam }];
    const back = unpackHistory(JSON.parse(JSON.stringify(packHistory(1, withIpam, []))));
    expect(back.past[0]!.ipam).toEqual(ipam);
    // An entry from before the register existed comes back without one,
    // rather than with an empty one that would wipe a later edit.
    const older = unpackHistory(JSON.parse(JSON.stringify(packHistory(1, past, []))));
    expect(older.past[0]!.ipam).toBeUndefined();
  });

  it('comes back equal, and still sharing what was shared', () => {
    const packed = JSON.parse(JSON.stringify(packHistory(42, past, future)));
    const back = unpackHistory(packed);
    expect(back.past).toEqual(past);
    expect(back.future.map((e) => e.pages[0]!.nodes[1]!.position)).toEqual([{ x: 200, y: 0 }]);
    const [first, second] = back.past;
    expect(first!.pages[0]!.nodes[0]).toBe(second!.pages[0]!.nodes[0]);
    expect(first!.probes).toBe(back.future[0]!.probes);
    expect(back.past[0]!.customShapes).toBeUndefined();
    expect(back.future[0]!.customShapes).toEqual([]);
  });

  it('carries everything a step holds besides the pages', () => {
    // Racks, stacks, templates, intent rules, assertions and the lifecycle
    // table are in every step the store takes. Left out here, an Undo after
    // reopening put the pages back and left these as they are now: devices
    // naming a rack under its old name beside the rack under its new one.
    const whole: HistoryEntry = {
      pages: [p1],
      activePageId: 'p1',
      probes,
      racks: [{ id: 'r1', name: 'R1', units: 42 }] as never,
      stacks: [{ id: 's1', name: 'Stack 1', members: ['a', 'b'] }] as never,
      deviceTemplates: [{ id: 't1', name: 'Edge switch' }] as never,
      intentRules: [{ id: 'i1', name: 'Core runs the approved release' }] as never,
      assertions: { version: 1, assertions: [{ id: 'a1', kind: 'no_half_duplex' }] } as never,
      lifecycle: [{ model: 'INVENTED-48', endOfSale: '2030-01-01', endOfSupport: '2035-01-01', note: '' }],
    };
    const back = unpackHistory(JSON.parse(JSON.stringify(packHistory(1, [whole, whole], []))));
    for (const key of ['racks', 'stacks', 'deviceTemplates', 'intentRules', 'assertions', 'lifecycle'] as const) {
      expect(back.past[0]![key], key).toEqual(whole[key]);
      // Shared between steps that did not change it, as in the store.
      expect(back.past[0]![key], key).toBe(back.past[1]![key]);
    }
  });

  it('brings a step without them back with each as an own, empty key', () => {
    // Undo spreads a step over the document: the key has to be there for a
    // first rack, or a first lifecycle table, to be taken away again.
    const back = unpackHistory(JSON.parse(JSON.stringify(packHistory(1, past, []))));
    for (const key of ['racks', 'stacks', 'deviceTemplates', 'intentRules', 'assertions', 'lifecycle'] as const) {
      expect(Object.prototype.hasOwnProperty.call(back.past[0]!, key), key).toBe(true);
      expect(back.past[0]![key], key).toBeUndefined();
    }
  });

  it('is not offered when it was kept in the earlier form, which held only part of a step', () => {
    const packed = packHistory(42, past, future);
    expect(packed.version).toBe(2);
    expect(keptHistory(packed, 42)).not.toBeNull();
    expect(keptHistory({ ...packed, version: 1 } as never, 42)).toBeNull();
    // And, as before, never for another save than the one it was taken from.
    expect(keptHistory(packed, 43)).toBeNull();
    expect(keptHistory(undefined, 42)).toBeNull();
  });

  it('keeps an empty history as an empty history', () => {
    expect(unpackHistory(packHistory(1, [], []))).toEqual({ past: [], future: [] });
  });
});
