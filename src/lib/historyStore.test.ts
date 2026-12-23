import { describe, expect, it, vi } from 'vitest';

import type { HistoryEntry, ProjectPage, TopoNode } from '../state/store';
import { keptHistory, packHistory, unpackHistory, type PooledHistory } from './historyStore';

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
    const kept = JSON.parse(packed.text) as { pool: Record<string, unknown>; pages: Record<string, unknown> };
    // a once, b three ways, one probe list, one shape list; and three pages.
    expect(Object.keys(kept.pool).length).toBe(1 + 3 + 1 + 1);
    expect(Object.keys(kept.pages).length).toBe(3);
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

  it('carries the racks, the stacks and the device templates, so a change to one is undone after reopening', () => {
    const racks = [{ id: 'r1', name: 'Row A 01', units: 42 }];
    const stacks = [{ id: 's1', name: 'Stack one', members: [] }];
    const deviceTemplates = [{ id: 't1', name: 'Access switch' }];
    const entry = { pages: [p1], activePageId: 'p1', probes, racks, stacks, deviceTemplates } as unknown as HistoryEntry;
    const back = unpackHistory(JSON.parse(JSON.stringify(packHistory(1, [entry], []))));
    expect(back.past[0]!.racks).toEqual(racks);
    expect(back.past[0]!.stacks).toEqual(stacks);
    expect(back.past[0]!.deviceTemplates).toEqual(deviceTemplates);
    // A step taken when the project had no rack says so: undoing to it takes
    // away a rack added since, as it does before the project is closed.
    const none = unpackHistory(JSON.parse(JSON.stringify(packHistory(1, [{ pages: [p1], activePageId: 'p1', probes }], []))));
    expect('racks' in none.past[0]!).toBe(true);
    expect(none.past[0]!.racks).toBeUndefined();
  });

  it('reads a history kept in the earlier form', () => {
    const earlier: PooledHistory = {
      version: 1,
      stamp: 7,
      pool: [
        { shell: { id: 'p1', name: 'p1', canvas: { minimap: true } }, nodes: [1, 2], edges: [] },
        a,
        b,
        [],
        { shell: { id: 'p1', name: 'p1', canvas: { minimap: true } }, nodes: [1, 5], edges: [] },
        b2,
      ],
      past: [
        { activePageId: 'p1', pages: [0], probes: 3, customShapes: null, ipam: null },
        { activePageId: 'p1', pages: [4], probes: 3, customShapes: null },
      ],
      future: [],
    };
    const back = unpackHistory(JSON.parse(JSON.stringify(earlier)));
    expect(back.past).toEqual(past);
    expect(back.past[0]!.pages[0]!.nodes[0]).toBe(back.past[1]!.pages[0]!.nodes[0]);
    // It says nothing of the racks, and undoing to it leaves them alone.
    expect('racks' in back.past[0]!).toBe(false);
  });

  it('writes out at a later save only what changed since the one before', () => {
    // A page of three hundred devices, and twenty steps that each moved one.
    const devices = Array.from({ length: 300 }, (_, i) => node(`d${i}`, i * 10));
    const steps: HistoryEntry[] = [];
    let now = page('big', devices);
    for (let i = 0; i < 20; i++) {
      steps.push({ pages: [now], activePageId: 'big', probes });
      const nodes = [...now.nodes];
      nodes[i] = { ...nodes[i]!, position: { x: -1 - i, y: 5 } } as TopoNode;
      now = { ...now, nodes };
    }
    const written = vi.spyOn(JSON, 'stringify');
    try {
      const first = packHistory(1, steps, []);
      // Every device and every version of a moved one, once.
      const atFirst = written.mock.calls.length;
      expect(atFirst).toBeGreaterThanOrEqual(300 + 19);
      expect(atFirst).toBeLessThan(300 + 19 + 20 * 8);

      // One more step, and the save after it.
      const more = [...steps, { pages: [now], activePageId: 'big', probes }];
      written.mockClear();
      const second = packHistory(2, more, []);
      expect(written.mock.calls.length).toBeLessThan(12);

      written.mockRestore();
      expect(unpackHistory(first).past).toEqual(steps);
      const back = unpackHistory(second).past;
      expect(back).toEqual(more);
      // Three hundred devices and twenty that moved, each kept once.
      const kept = JSON.parse(second.text) as { pool: Record<string, unknown> };
      expect(Object.keys(kept.pool).length).toBe(300 + 20 + 1);
      expect(back[0]!.pages[0]!.nodes[299]).toBe(back[20]!.pages[0]!.nodes[299]);
    } finally {
      written.mockRestore();
    }
  });

  it('keeps what a later history no longer holds out of it', () => {
    // The oldest step falls off the end: what only it held is not written.
    const only = node('gone', 1);
    const kept1 = node('stays', 2);
    const old = page('q', [only, kept1]);
    const newer = { ...old, nodes: [kept1] };
    packHistory(1, [{ pages: [old], activePageId: 'q', probes }, { pages: [newer], activePageId: 'q', probes }], []);
    const later = packHistory(2, [{ pages: [newer], activePageId: 'q', probes }], []);
    expect(later.text).not.toContain('gone');
    expect(unpackHistory(later).past[0]!.pages[0]!.nodes).toEqual([kept1]);
  });

  it('keeps a picture every device carries once, and gives it back to each', () => {
    const art = `data:image/svg+xml;base64,${'QUJD'.repeat(2000)}`;
    const drawn = Array.from({ length: 40 }, (_, i) => ({ ...node(`s${i}`, i), data: { label: `s${i}`, imageDataUrl: art } }) as unknown as TopoNode);
    const backdrop = page('art', drawn);
    const moved = { ...backdrop, nodes: [{ ...drawn[0]!, position: { x: 9, y: 9 } } as TopoNode, ...drawn.slice(1)] };
    const steps: HistoryEntry[] = [
      { pages: [backdrop], activePageId: 'art', probes },
      { pages: [moved], activePageId: 'art', probes },
    ];
    const packed = packHistory(3, steps, []);
    expect(Object.values(packed.strings)).toEqual([art]);
    expect(packed.text).not.toContain('QUJDQUJD');
    expect(packed.text.length).toBeLessThan(art.length);
    const back = unpackHistory(JSON.parse(JSON.stringify(packed)));
    expect(back.past).toEqual(steps);
    // A later history that no longer holds the picture does not keep it.
    const plain = packHistory(4, [{ pages: [page('art', [a])], activePageId: 'art', probes }], []);
    expect(plain.strings).toEqual({});
  });

  it('keeps an empty history as an empty history', () => {
    expect(unpackHistory(packHistory(1, [], []))).toEqual({ past: [], future: [] });
  });
});
