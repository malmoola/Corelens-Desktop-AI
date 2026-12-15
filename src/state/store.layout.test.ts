/**
 * A layout places devices. What is drawn about them stays where it was put.
 *
 * A section, a drawn box, a line of text and a note are shapes on the page
 * like any device, with no links and no tier, and the layouts took them for
 * unlinked devices: Arrange by layer filed the section, the box and the
 * title in a row under the diagram, away from everything they were about.
 * They are left alone, and a section is then put back round the devices
 * that stood in it.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { pageForContent } from '../lib/pageRect';
import { useStore } from './store';

const dev = (id: string, x: number, y: number, deviceType = 'access-switch', over: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [] }, ...over }) as never;
const link = (id: string, source: string, target: string) => ({ id, source, target, type: 'live', data: {} }) as never;

function page(nodes: unknown[], edges: unknown[] = []) {
  useStore.setState((st) => ({
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)) },
    past: [],
    future: [],
  }));
}
const at = (id: string) => {
  const n = useStore.getState().doc.pages[0]!.nodes.find((x) => x.id === id)!;
  return { x: Math.round(n.position.x), y: Math.round(n.position.y), w: n.width, h: n.height };
};
const inside = (id: string, zone: string) => {
  const d = at(id), z = at(zone);
  const cx = d.x + (d.w ?? 76) / 2, cy = d.y + (d.h ?? 76) / 2;
  return cx >= z.x && cx <= z.x + (z.w ?? 0) && cy >= z.y && cy <= z.y + (z.h ?? 0);
};

/** A core over two firewalls in a DMZ section, scattered, with a title, a
 *  drawn box, a callout and a note about the page. */
const drawn = () =>
  page(
    [
      { ...(dev('dmz', 380, 380, 'zone') as object), width: 420, height: 220 },
      dev('core', 700, 40, 'core-switch'),
      dev('fw1', 420, 430, 'firewall'),
      dev('fw2', 640, 470, 'firewall'),
      dev('acc', 60, 520, 'access-switch'),
      { ...(dev('title', 40, 10, 'text') as object), width: 300, height: 40 },
      { ...(dev('frame', 20, 480, 'rectangle') as object), width: 180, height: 160 },
      { ...(dev('say', 900, 300, 'callout') as object), width: 190, height: 64 },
      { id: 'memo', type: 'note', position: { x: 950, y: 600 }, width: 200, height: 120, data: { text: 'Change window Friday' } },
    ],
    [link('l1', 'core', 'fw1'), link('l2', 'core', 'fw2'), link('l3', 'core', 'acc')],
  );
const ABOUT = ['title', 'frame', 'say', 'memo'];

afterEach(() => page([]));

describe('a layout', () => {
  for (const [name, run] of [
    ['Arrange by layer', () => useStore.getState().flowLayout()],
    ['the grid layout', () => useStore.getState().autoLayout('orthogonal')],
    ['the radial layout', () => useStore.getState().autoLayout('radial')],
    ['Tidy', () => useStore.getState().tidyLayout()],
  ] as const) {
    // Tidy evens out everything that stands free, a note or a title with
    // the devices, so their order is kept; a frame it leaves like the rest.
    const left = name === 'Tidy' ? ['frame'] : ABOUT;
    it(`${name} leaves ${name === 'Tidy' ? 'a box drawn round other things' : 'text, frames, callouts and notes'} where they were put`, () => {
      drawn();
      const before = Object.fromEntries(left.map((id) => [id, at(id)]));
      run();
      expect(Object.fromEntries(left.map((id) => [id, at(id)]))).toEqual(before);
    });

    it(`${name} keeps the devices that stood in a section standing in it`, () => {
      drawn();
      expect(inside('fw1', 'dmz') && inside('fw2', 'dmz'), 'the fixture: both firewalls in the DMZ').toBe(true);
      run();
      expect(inside('fw1', 'dmz'), 'the first firewall is out of its section').toBe(true);
      expect(inside('fw2', 'dmz'), 'the second firewall is out of its section').toBe(true);
      expect(inside('core', 'dmz'), 'the section took in a device that was never in it').toBe(false);
    });
  }

  it('places drawn boxes that are the diagram, linked or standing alone', () => {
    // A diagram made of plain boxes and the links between them, in a heap.
    const box = (id: string, x: number, y: number) => ({ ...(dev(id, x, y, 'rectangle') as object), width: 168, height: 92 });
    page([box('a', 0, 0), box('b', 40, 30), box('c', 80, 60), box('alone', 400, 400)], [link('l1', 'a', 'b'), link('l2', 'b', 'c')]);
    const before = ['a', 'b', 'c'].map(at);
    const result = useStore.getState().autoLayout('orthogonal');
    expect(result.moved, 'boxes that are things on the diagram were taken for frames').toBeGreaterThan(0);
    expect(['a', 'b', 'c'].map(at)).not.toEqual(before);
    page([box('a', 0, 0), box('b', 40, 30), box('c', 80, 60)], [link('l1', 'a', 'b'), link('l2', 'b', 'c')]);
    expect(useStore.getState().flowLayout().moved).toBeGreaterThan(0);
  });

  it('still places the devices', () => {
    drawn();
    const before = at('core');
    const result = useStore.getState().flowLayout();
    expect(result.moved).toBeGreaterThan(0);
    expect(at('core')).not.toEqual(before);
    // One step to take it all back, the section with the devices.
    const sectionAfter = at('dmz');
    useStore.getState().undo();
    expect(at('core')).toEqual(before);
    expect(at('dmz')).not.toEqual(sectionAfter);
  });
});

describe('the sheet after a layout', () => {
  const sheet = () => useStore.getState().doc.pages[0]!.canvas.sheetRect;
  const setSheet = (sheetRect: { x: number; y: number; w: number; h: number } | undefined) =>
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, canvas: { ...p.canvas, sheetRect } } : p)) } }));
  /** A core, four switches under it, three hosts on each, and two devices
   *  linked to nothing, strewn over a sheet that an earlier arrangement left
   *  far larger than any of them needs. */
  const strewn = () => {
    const nodes = [dev('core', 9000, 300, 'core-switch'), dev('spare1', -7000, 5200), dev('spare2', 6100, -3900)];
    const edges: unknown[] = [];
    for (let s = 0; s < 4; s++) {
      nodes.push(dev(`sw${s}`, s * 2300 - 3000, 1700 + s * 900));
      edges.push(link(`c${s}`, 'core', `sw${s}`));
      for (let h = 0; h < 3; h++) {
        nodes.push(dev(`h${s}${h}`, s * 1900 + h * 800 - 5000, 4000 - h * 1300, 'workstation'));
        edges.push(link(`a${s}${h}`, `sw${s}`, `h${s}${h}`));
      }
    }
    page(nodes, edges);
    setSheet({ x: -40_000, y: -40_000, w: 80_000, h: 60_000 });
  };

  afterEach(() => setSheet(undefined));

  for (const [name, kind] of [['the radial layout', 'radial'], ['the grid layout', 'orthogonal'], ['the mesh layout', 'force']] as const) {
    it(`is the sheet the drawing needs after ${name}, as after Arrange by layer`, () => {
      strewn();
      expect(useStore.getState().autoLayout(kind).moved).toBeGreaterThan(0);
      const fitted = pageForContent(useStore.getState().doc.pages[0]!.nodes);
      expect(sheet()).toEqual(fitted);
      // And the sheet it had comes back with the places, in one step.
      useStore.getState().undo();
      expect(sheet()).toEqual({ x: -40_000, y: -40_000, w: 80_000, h: 60_000 });
    });
  }
});

describe('a layout asked for again', () => {
  const places = () => Object.fromEntries(useStore.getState().doc.pages[0]!.nodes.map((n) => [n.id, { x: n.position.x, y: n.position.y }]));
  const clearMark = () =>
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, canvas: { ...p.canvas, sheetRect: undefined, arranged: undefined } } : p)) } }));
  afterEach(clearMark);

  /** Three switches in a ring, each with `hosts` devices on it, and two
   *  devices linked to nothing, strewn as a discovery leaves them. */
  const campus = (hosts: number) => {
    const nodes = [dev('alone1', -3000, 900), dev('alone2', 5200, -700)];
    const edges: unknown[] = [];
    for (let s = 0; s < 3; s++) {
      nodes.push(dev(`sw${s}`, s * 2600, 300 + s * 500, 'distribution-switch'));
      edges.push(link(`ring${s}`, `sw${s}`, `sw${(s + 1) % 3}`));
      for (let h = 0; h < hosts; h++) {
        nodes.push(dev(`h${s}-${h}`, ((h * 37 + s * 11) % 60) * 190 - 2000, 1500 + ((h * 13) % 40) * 170, 'workstation'));
        edges.push(link(`a${s}-${h}`, `sw${s}`, `h${s}-${h}`));
      }
    }
    page(nodes, edges);
  };

  for (const hosts of [8, 60, 250]) {
    it(`leaves a mesh of ${3 * hosts + 5} devices exactly where the first asking put it`, () => {
      campus(hosts);
      expect(useStore.getState().autoLayout('force').moved).toBeGreaterThan(0);
      const first = places();
      const again = useStore.getState().autoLayout('force');
      expect(again.moved).toBe(0);
      expect(again.already).toBe(true);
      expect(places()).toEqual(first);
      // Nor a third time.
      expect(useStore.getState().autoLayout('force').moved).toBe(0);
      expect(places()).toEqual(first);
    });
  }

  it('and likewise the radial and the grid layout', () => {
    for (const kind of ['radial', 'orthogonal'] as const) {
      campus(60);
      clearMark();
      expect(useStore.getState().autoLayout(kind).moved).toBeGreaterThan(0);
      const first = places();
      expect(useStore.getState().autoLayout(kind)).toMatchObject({ moved: 0, already: true });
      expect(places()).toEqual(first);
    }
  });

  it('lays the page out afresh once something on it has changed', () => {
    campus(60);
    useStore.getState().autoLayout('force');
    const first = places();
    // A device dragged away by hand: it stays where it was put, and the
    // rest are settled about it.
    useStore.getState().onNodesChange([{ type: 'position', id: 'h1-7', position: { x: first['h1-7']!.x + 900, y: first['h1-7']!.y - 600 }, dragging: false }] as never);
    expect(useStore.getState().autoLayout('force').already).toBeUndefined();
    // Another layout in between: the mesh is not the page's arrangement any more.
    campus(60);
    clearMark();
    useStore.getState().autoLayout('force');
    const mesh = places();
    useStore.getState().autoLayout('radial');
    expect(useStore.getState().autoLayout('force').already).toBeUndefined();
    // And an undo of the layout takes its mark back with it.
    campus(8);
    clearMark();
    const before = places();
    useStore.getState().autoLayout('force');
    useStore.getState().undo();
    expect(places()).toEqual(before);
    expect(useStore.getState().autoLayout('force').moved).toBeGreaterThan(0);
    void mesh;
  });
});

describe('a cable written into the page many times', () => {
  const places = () => Object.fromEntries(useStore.getState().doc.pages[0]!.nodes.map((n) => [n.id, { x: n.position.x, y: n.position.y }]));
  const clearMark = () =>
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, canvas: { ...p.canvas, sheetRect: undefined, arranged: undefined } } : p)) } }));
  afterEach(clearMark);

  /** A firewall, two switches under it and six hosts on each, every link
   *  naming its ports and written `copies` times. */
  const network = (copies: number) => {
    const nodes = [dev('fw', 900, 40, 'firewall')];
    const edges: unknown[] = [];
    const cable = (id: string, source: string, target: string, sourcePortLabel: string, targetPortLabel: string) => {
      for (let k = 0; k < copies; k++) edges.push({ id: k === 0 ? id : `${id}~${k}`, source, target, type: 'live', data: { sourcePortLabel, targetPortLabel } });
    };
    for (let s = 0; s < 2; s++) {
      nodes.push(dev(`sw${s}`, 300 + s * 1400, 700 - s * 260));
      cable(`up${s}`, 'fw', `sw${s}`, `internal${s + 1}`, 'Port 24');
      for (let h = 0; h < 6; h++) {
        nodes.push(dev(`h${s}${h}`, 2400 - h * 310 - s * 90, 1300 + ((h * 7 + s) % 4) * 240, 'workstation'));
        cable(`a${s}${h}`, `sw${s}`, `h${s}${h}`, `Port ${h + 1}`, '');
      }
    }
    page(nodes, edges);
  };

  for (const [name, run] of [
    ['the mesh layout', () => useStore.getState().autoLayout('force')],
    ['Arrange by layer', () => useStore.getState().flowLayout()],
    ['the radial layout', () => useStore.getState().autoLayout('radial')],
  ] as const) {
    it(`is one link to ${name}: twenty copies arrange as one does`, () => {
      network(1);
      run();
      const once = places();
      clearMark();
      network(20);
      run();
      expect(places()).toEqual(once);
    });
  }
});
