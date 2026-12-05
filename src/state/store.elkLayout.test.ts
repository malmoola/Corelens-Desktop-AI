/**
 * The layered (ELK) layout through the store: one undo step, locked devices
 * left alone, a run that can be stopped, and a page changed while ELK was
 * working left as it now is.
 */
import ELK from 'elkjs';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import { setElkEngine, type ElkEngine } from '../lib/elkRunner';
import { ELK_LIMIT } from '../lib/elkLayout';
import { useStore } from './store';

const dev = (id: string, x: number, y: number, deviceType: string, over: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [], ...over } }) as never;
const link = (id: string, source: string, target: string, over: Record<string, unknown> = {}) =>
  ({ id, source, target, type: 'live', data: { sourcePortLabel: '', targetPortLabel: '', ...over } }) as never;

function page(nodes: unknown[], edges: unknown[] = []) {
  useStore.setState((st) => ({
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)) },
    past: [],
    future: [],
  }));
}
const nodes = () => useStore.getState().doc.pages[0]!.nodes;
const where = () => Object.fromEntries(nodes().map((n) => [n.id, { ...n.position }]));

/** A scattered campus: a firewall, a core pair, two access switches. */
const scattered = (over: Record<string, Record<string, unknown>> = {}) =>
  page(
    [
      dev('fw', 600, 500, 'firewall', over.fw),
      dev('c1', 20, 20, 'core-switch', over.c1),
      dev('c2', 900, 40, 'core-switch', over.c2),
      dev('a1', 300, 10, 'access-switch', over.a1),
      dev('a2', 40, 600, 'access-switch', over.a2),
    ],
    [link('l1', 'fw', 'c1'), link('l2', 'fw', 'c2'), link('l3', 'c1', 'a1'), link('l4', 'c2', 'a2'), link('l5', 'c1', 'a2'), link('l6', 'c2', 'a1'),
      // A note's leader is not a cable.
      link('lead', 'a1', 'fw', { kind: 'leader' })],
  );

let restore: (() => Promise<ElkEngine>) | null = null;
beforeEach(() => {
  restore = setElkEngine(async () => new ELK() as unknown as ElkEngine);
});
afterEach(() => {
  if (restore) setElkEngine(restore);
  page([]);
});

/** An engine that answers only when told to, or never. */
function heldEngine() {
  let release: (() => void) | null = null;
  let terminated = false;
  const real = new ELK();
  const engine: ElkEngine = {
    layout: (graph) => new Promise((resolve, reject) => {
      release = () => { real.layout(graph as never).then((r) => resolve(r as never), reject); };
    }),
    terminateWorker: () => { terminated = true; },
  };
  return { engine, release: () => release?.(), terminated: () => terminated, started: () => release !== null };
}
const tick = () => new Promise((r) => setTimeout(r, 0));

describe('the layered (ELK) layout', () => {
  it('moves the devices top-down by tier as one undo step', async () => {
    scattered();
    const before = where();
    const r = await useStore.getState().elkLayout();
    expect(r.outcome).toBe('done');
    expect(r.moved).toBe(5);
    expect(r.tiers).toBe(3);
    const after = where();
    expect(after.fw!.y).toBeLessThan(after.c1!.y);
    expect(after.c1!.y).toBe(after.c2!.y);
    expect(after.c1!.y).toBeLessThan(after.a1!.y);
    expect(useStore.getState().past).toHaveLength(1);
    useStore.getState().undo();
    expect(where()).toEqual(before);
  });

  it('leaves a locked device where it is', async () => {
    scattered({ c2: { locked: true } });
    const r = await useStore.getState().elkLayout();
    expect(r.outcome).toBe('done');
    expect(r.locked).toBe(1);
    expect(where().c2).toEqual({ x: 900, y: 40 });
    expect(where().c1!.y).toBe(40);
  });

  it('signs what it placed, so a later hand move pins it', async () => {
    scattered();
    await useStore.getState().elkLayout();
    expect(nodes().every((n) => (n.data as { placedBy?: string }).placedBy === 'layout')).toBe(true);
  });

  it('lays out only the selection when two or more devices are selected', async () => {
    scattered({ a1: {}, a2: {} });
    useStore.setState((st) => ({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: p.nodes.map((x) => ({ ...x, selected: x.id === 'a1' || x.id === 'a2' || x.id === 'c1' })) } : p)) },
    }));
    const before = where();
    const r = await useStore.getState().elkLayout();
    expect(r.scope).toBe('selection');
    expect(where().fw).toEqual(before.fw);
    expect(where().c2).toEqual(before.c2);
    // Placed from where the selection began.
    expect(Math.min(where().c1!.x, where().a1!.x, where().a2!.x)).toBe(20);
  });

  it('can be stopped: nothing moves, nothing is added to undo, and the worker is ended', async () => {
    scattered();
    const held = heldEngine();
    setElkEngine(async () => held.engine);
    const before = where();
    const running = useStore.getState().elkLayout();
    await tick();
    expect(useStore.getState().elkBusy).toBe(true);
    useStore.getState().stopElkLayout();
    const r = await running;
    expect(r.outcome).toBe('stopped');
    expect(useStore.getState().elkBusy).toBe(false);
    expect(held.terminated()).toBe(true);
    expect(where()).toEqual(before);
    expect(useStore.getState().past).toHaveLength(0);
  });

  it('does not start a second run while one is going', async () => {
    scattered();
    const held = heldEngine();
    setElkEngine(async () => held.engine);
    const first = useStore.getState().elkLayout();
    await tick();
    expect((await useStore.getState().elkLayout()).outcome).toBe('busy');
    useStore.getState().stopElkLayout();
    await first;
  });

  it('applies nothing when a device was moved while ELK was working', async () => {
    scattered();
    const held = heldEngine();
    setElkEngine(async () => held.engine);
    const running = useStore.getState().elkLayout();
    await tick();
    useStore.getState().onNodesChange([{ type: 'position', id: 'fw', position: { x: 1, y: 2 } }] as never);
    const moved = where();
    held.release();
    const r = await running;
    expect(r.outcome).toBe('changed');
    expect(where()).toEqual(moved);
  });

  it('still applies when only the selection changed while ELK was working', async () => {
    scattered();
    const held = heldEngine();
    setElkEngine(async () => held.engine);
    const running = useStore.getState().elkLayout();
    await tick();
    useStore.getState().onNodesChange([{ type: 'select', id: 'fw', selected: true }] as never);
    held.release();
    expect((await running).outcome).toBe('done');
  });

  it('is stopped when the project is closed, and moves nothing in the next one', async () => {
    scattered();
    const held = heldEngine();
    setElkEngine(async () => held.engine);
    const running = useStore.getState().elkLayout();
    await tick();
    await useStore.getState().closeProject();
    expect((await running).outcome).toBe('stopped');
    expect(held.terminated()).toBe(true);
    expect(useStore.getState().elkBusy).toBe(false);
  });

  it(`refuses a page of more than ${ELK_LIMIT.toLocaleString()} devices without starting`, async () => {
    page(Array.from({ length: ELK_LIMIT + 1 }, (_, i) => dev(`d${i}`, i, 0, 'access-switch')));
    let started = false;
    setElkEngine(async () => { started = true; return new ELK() as unknown as ElkEngine; });
    const r = await useStore.getState().elkLayout();
    expect(r.outcome).toBe('tooMany');
    expect(r.limit).toBe(ELK_LIMIT);
    expect(started).toBe(false);
  });
});

const zone = (id: string, x: number, y: number, width: number, height: number, over: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y }, width, height, data: { label: id, deviceType: 'zone', tags: [], addresses: [], ...over } }) as never;

/** The sections each device stands in, by where its middle is: what moves
 *  with a section when it is dragged. */
function standing(): Record<string, string[]> {
  const all = nodes();
  const zones = all.filter((n) => (n.data as { deviceType?: string }).deviceType === 'zone');
  const out: Record<string, string[]> = {};
  for (const n of all) {
    if (zones.includes(n)) continue;
    const cx = n.position.x + (n.width ?? 76) / 2;
    const cy = n.position.y + (n.height ?? 76) / 2;
    out[n.id] = zones
      .filter((z) => cx >= z.position.x && cx <= z.position.x + z.width! && cy >= z.position.y && cy <= z.position.y + z.height!)
      .map((z) => z.id)
      .sort();
  }
  return out;
}
const overlap = (a: { position: { x: number; y: number }; width?: number; height?: number }, b: typeof a) =>
  a.position.x < b.position.x + (b.width ?? 76) && b.position.x < a.position.x + (a.width ?? 76) &&
  a.position.y < b.position.y + (b.height ?? 76) && b.position.y < a.position.y + (a.height ?? 76);

describe('the layered (ELK) layout and what stays put', () => {
  it('places nothing inside a locked section, so nothing joins it', async () => {
    page(
      [
        zone('dmz', 0, 0, 1400, 900, { locked: true }),
        dev('fw', 40, 40, 'firewall'),
        dev('c1', 2000, 0, 'core-switch'),
        dev('c2', 2200, 0, 'core-switch'),
        ...Array.from({ length: 6 }, (_, i) => dev(`a${i}`, 2000 + i * 120, 400, 'access-switch')),
      ],
      [
        link('f1', 'fw', 'c1'), link('f2', 'fw', 'c2'),
        ...Array.from({ length: 6 }, (_, i) => [link(`x${i}`, 'c1', `a${i}`), link(`y${i}`, 'c2', `a${i}`)]).flat(),
      ],
    );
    const before = standing();
    const r = await useStore.getState().elkLayout();
    expect(r.outcome).toBe('done');
    expect(r.moved).toBeGreaterThan(0);
    expect(where().fw).toEqual({ x: 40, y: 40 });
    expect(standing()).toEqual(before);
  });

  it('keeps each section whole and apart from the others whatever a kept device is in the way of', async () => {
    const failures: string[] = [];
    for (let px = -600; px <= 1400; px += 200) {
      for (const py of [-200, 0, 150, 300, 450]) {
        page(
          [
            dev('core', 0, 0, 'core-switch', { locked: true }),
            dev('core2', 200, 0, 'core-switch'),
            zone('A', 0, 300, 500, 200),
            dev('a1', 40, 340, 'access-switch'),
            dev('a2', 180, 340, 'access-switch'),
            dev('a3', 320, 340, 'access-switch'),
            zone('B', 600, 300, 400, 200),
            dev('b1', 640, 340, 'access-switch'),
            dev('b2', 800, 340, 'access-switch'),
            dev('p', px, py, 'access-switch', { placedBy: 'hand' }),
          ],
          ['a1', 'a2', 'a3', 'b1', 'b2', 'p'].flatMap((d) => [link(`x${d}`, 'core', d), link(`y${d}`, 'core2', d)]),
        );
        const before = standing();
        const r = await useStore.getState().elkLayout();
        if (r.outcome !== 'done') {
          failures.push(`p at ${px},${py}: ${r.outcome}`);
          continue;
        }
        const after = standing();
        for (const id of Object.keys(before)) {
          if (JSON.stringify(after[id]) !== JSON.stringify(before[id])) failures.push(`p at ${px},${py}: ${id} stood in ${before[id]} and now in ${after[id]}`);
        }
        const [a, b] = ['A', 'B'].map((id) => nodes().find((n) => n.id === id)!);
        if (overlap(a!, b!)) failures.push(`p at ${px},${py}: sections overlap`);
        expect(where().p).toEqual({ x: px, y: py });
      }
    }
    expect(failures).toEqual([]);
  });
});
