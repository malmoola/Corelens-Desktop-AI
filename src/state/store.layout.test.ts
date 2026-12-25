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

import { LAYOUT_FIXTURES } from '../lib/layoutFixtures';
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
    ['Hub and spoke', () => useStore.getState().autoLayout('radial')],
    ['Tidy', () => useStore.getState().tidyLayout()],
  ] as const) {
    const left = ABOUT;
    it(`${name} leaves text, frames, callouts and notes where they were put`, () => {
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
    const result = useStore.getState().autoLayout('radial');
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

  for (const [name, kind] of [['Hub and spoke', 'radial'], ['the mesh layout', 'force']] as const) {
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

  it('and likewise Hub and spoke', () => {
    campus(60);
    clearMark();
    expect(useStore.getState().autoLayout('radial').moved).toBeGreaterThan(0);
    const first = places();
    expect(useStore.getState().autoLayout('radial')).toMatchObject({ moved: 0, already: true });
    expect(places()).toEqual(first);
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
    ['Hub and spoke', () => useStore.getState().autoLayout('radial')],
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

describe('one press of a layout', () => {
  /** A firewall, a core and four access switches, heaped. */
  const heap = () =>
    page(
      [dev('fw', 10, 10, 'firewall'), dev('core', 30, 20, 'core-switch'), dev('a1', 50, 30), dev('a2', 70, 40), dev('a3', 90, 50), dev('a4', 110, 60)],
      [link('l1', 'fw', 'core'), link('l2', 'core', 'a1'), link('l3', 'core', 'a2'), link('l4', 'core', 'a3'), link('l5', 'core', 'a4')],
    );
  const steps = () => useStore.getState().past.length;
  const places = () => Object.fromEntries(useStore.getState().doc.pages[0]!.nodes.map((n) => [n.id, n.position]));
  const signed = (id: string) => (useStore.getState().doc.pages[0]!.nodes.find((n) => n.id === id)!.data as { placedBy?: string }).placedBy;

  for (const [name, run] of [
    ['Arrange by layer', () => useStore.getState().flowLayout()],
    ['Hub and spoke', () => useStore.getState().autoLayout('radial')],
    ['Mesh', () => useStore.getState().autoLayout('force')],
    ['Tidy', () => useStore.getState().tidyLayout()],
  ] as const) {
    it(`${name} is one undo step, and none when it is pressed again; no link is changed`, () => {
      heap();
      const before = places();
      const links = useStore.getState().doc.pages[0]!.edges;
      expect(run().moved).toBeGreaterThan(0);
      expect(steps()).toBe(1);
      expect(useStore.getState().doc.pages[0]!.edges).toEqual(links);
      const first = places();
      const again = run();
      expect(again.moved).toBe(0);
      expect(steps()).toBe(1);
      expect(places()).toEqual(first);
      useStore.getState().undo();
      expect(places()).toEqual(before);
    });
  }

  it('Arrange by layer says the page stands as it would arrange it, and signs what it placed', () => {
    heap();
    expect(useStore.getState().flowLayout()).toMatchObject({ scope: 'page' });
    for (const id of ['fw', 'core', 'a1', 'a4']) expect(signed(id)).toBe('layout');
    expect(useStore.getState().flowLayout()).toMatchObject({ moved: 0, already: true });
  });

  it('Hub and spoke puts the one device that is selected in the middle', () => {
    heap();
    useStore.getState().autoLayout('radial');
    const usual = places();
    // By itself the core is the hub: every access switch as near it as any other.
    const far = (from: string, to: string, p: Record<string, { x: number; y: number }>) => Math.hypot(p[from]!.x - p[to]!.x, p[from]!.y - p[to]!.y);
    expect(far('core', 'a1', usual)).toBeLessThan(far('fw', 'a1', usual));
    heap();
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: p.nodes.map((x) => ({ ...x, selected: x.id === 'a1' })) } : p)) } }));
    expect(useStore.getState().autoLayout('radial')).toMatchObject({ scope: 'page' });
    const asked = places();
    // Now the core is one step from it, and every other switch two.
    expect(far('a1', 'core', asked)).toBeLessThan(far('a1', 'a2', asked));
    expect(far('a1', 'core', asked)).toBeLessThan(far('a1', 'fw', asked));
    expect(asked).not.toEqual(usual);
  });

  it('Tidy moves a device placed by hand like any other, and leaves it placed by hand', () => {
    page([dev('a', 0, 100), { ...(dev('b', 300, 108) as object), data: { label: 'B', deviceType: 'access-switch', tags: [], addresses: [], placedBy: 'hand' } }, dev('c', 600, 96)]);
    expect(useStore.getState().tidyLayout().moved).toBeGreaterThan(0);
    expect(at('b').y).toBe(100);
    expect(signed('b')).toBe('hand');
    expect(signed('a')).toBeUndefined();
  });

  it('Tidy after a mesh clears what lies on something else and leaves the drawing its shape', () => {
    const f = LAYOUT_FIXTURES.find((b) => b().key === '5-site')!();
    page(f.nodes, f.edges);
    useStore.getState().autoLayout('force');
    const size = () => {
      const nodes = useStore.getState().doc.pages[0]!.nodes.filter((n) => n.type === 'device');
      const xs = nodes.map((n) => n.position.x);
      const ys = nodes.map((n) => n.position.y);
      return { w: Math.max(...xs) - Math.min(...xs), h: Math.max(...ys) - Math.min(...ys) };
    };
    const was = size();
    expect(useStore.getState().tidyLayout().moved).toBeGreaterThan(0);
    const is = size();
    // It used to come out twice as tall.
    expect(is.h).toBeLessThanOrEqual(was.h * 1.15);
    expect(is.w).toBeLessThanOrEqual(was.w * 1.15);
    expect(useStore.getState().tidyLayout().moved).toBe(0);
  });

  it('Tidy says whether there are rows to straighten: none after a mesh, and after Arrange by layer there are', () => {
    const f = LAYOUT_FIXTURES.find((b) => b().key === '2-campus')!();
    page(f.nodes, f.edges);
    useStore.getState().autoLayout('force');
    expect(useStore.getState().tidyLayout().noRows).toBe(true);
    expect(useStore.getState().tidyLayout()).toMatchObject({ moved: 0, noRows: true });
    useStore.getState().flowLayout();
    expect(useStore.getState().tidyLayout()).toMatchObject({ moved: 0, noRows: false });
  });

  it('Mesh runs again after Tidy moved something: the mark of its own arrangement is its alone', () => {
    const f = LAYOUT_FIXTURES.find((b) => b().key === '5-site')!();
    for (const kind of ['force'] as const) {
      page(f.nodes, f.edges);
      useStore.getState().autoLayout(kind);
      const mark = useStore.getState().doc.pages[0]!.canvas.arranged;
      expect(mark?.kind).toBe(kind);
      // The page is crowded where the layout left it, so Tidy moves something.
      expect(useStore.getState().tidyLayout().moved).toBeGreaterThan(0);
      expect(useStore.getState().doc.pages[0]!.canvas.arranged).toEqual(mark);
      // Asked for again, the layout is not told the page is already as it left it.
      expect(useStore.getState().autoLayout(kind)).not.toMatchObject({ already: true });
    }
  });

  it('Tidy after Hub and spoke finds nothing to do on a page that has nothing on anything else', () => {
    const f = LAYOUT_FIXTURES.find((b) => b().key === '2-campus')!();
    page(f.nodes, f.edges);
    useStore.getState().autoLayout('radial');
    expect(useStore.getState().tidyLayout().moved).toBe(0);
    useStore.getState().flowLayout();
    expect(useStore.getState().tidyLayout().moved).toBe(0);
  });

  it('Tidy leaves a locked device where it is and tidies only the selection when two or more are selected', () => {
    page([dev('a', 0, 100), { ...(dev('b', 300, 108) as object), data: { label: 'B', deviceType: 'access-switch', tags: [], addresses: [], locked: true } }, dev('c', 600, 96), dev('d', 900, 104)]);
    const r = useStore.getState().tidyLayout();
    expect(r.locked).toBe(1);
    expect(at('b').y).toBe(108);
    // The row takes the locked device's height.
    expect([at('a').y, at('c').y, at('d').y]).toEqual([108, 108, 108]);
    page([dev('a', 0, 100, 'access-switch', { selected: true }), dev('c', 600, 96, 'access-switch', { selected: true }), dev('d', 900, 104)]);
    useStore.getState().tidyLayout();
    expect(at('d').y).toBe(104);
    expect(at('a').y).toBe(at('c').y);
  });
});
