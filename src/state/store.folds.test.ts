/**
 * What is done to a selection does not depend on what is folded.
 *
 * Far out every fan folds into a chip under the device that carries it, and
 * the canvas can select only what it draws. Select all took a third of the
 * page, Delete left the rest behind without its links, and a distribution
 * switch was dragged off without its fan. What is behind a chip is selected
 * with what carries it, goes where it goes, and is counted in what is said.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { foldsNow, useStore, type TopoEdge, type TopoNode } from './store';
import { withinReach } from '../lib/folds';

const dev = (id: string, deviceType: string, x: number, y: number, data: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType, tags: [], addresses: [], ...data } }) as unknown as TopoNode;
const link = (source: string, target: string) => ({ id: `${source}-${target}`, source, target, type: 'live', data: {} }) as unknown as TopoEdge;

/** A core over two distribution switches, with seven and six switches. */
function estate(over: Record<string, Record<string, unknown>> = {}) {
  const nodes = [dev('core', 'core-switch', 600, 0, over.core), dev('d1', 'distribution-switch', 300, 200, over.d1), dev('d2', 'distribution-switch', 900, 200, over.d2)];
  const edges = [link('core', 'd1'), link('core', 'd2')];
  for (let i = 1; i <= 7; i += 1) { nodes.push(dev(`a${i}`, 'access-switch', i * 90, 400, over[`a${i}`])); edges.push(link('d1', `a${i}`)); }
  for (let i = 1; i <= 6; i += 1) { nodes.push(dev(`b${i}`, 'access-switch', 700 + i * 90, 400, over[`b${i}`])); edges.push(link('d2', `b${i}`)); }
  return { nodes, edges };
}
const fold = (now: { collapsed?: string[]; autoCollapsed?: string[]; foldedGroups?: string[] }) =>
  useStore.setState({ collapsed: [], autoCollapsed: [], foldedGroups: [], ...now });
function open(page = estate(), autoCollapsed = ['d1', 'd2']) {
  useStore.setState((st) => ({
    doc: { ...st.doc, probes: [], pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: page.nodes, edges: page.edges } : p)) },
    selectedNodeId: null, selectedEdgeId: null, dirty: false, past: [], future: [], statusMessage: null, printing: false,
  }));
  fold({ autoCollapsed });
}
const st = () => useStore.getState();
const page = () => st().doc.pages[0]!;
const at = (id: string) => { const p = page().nodes.find((n) => n.id === id)!.position; return `${p.x},${p.y}`; };
const marked = () => page().nodes.filter((n) => n.selected).map((n) => n.id).sort().join(',');
/** What the canvas draws: all but what is behind a chip. */
const drawn = () => new Set(page().nodes.map((n) => n.id).filter((id) => !foldsNow(st()).holderOf.has(id)));
const reach = () => withinReach(drawn(), foldsNow(st()), null);
const links = () => page().edges.filter((e) => e.selected).map((e) => e.id);
const BOX = 'collapsed:site:Branch';
/** The same estate with the second distribution switch and its fan a site. */
const branch = () => estate(Object.fromEntries(['d2', 'b1', 'b2', 'b3', 'b4', 'b5', 'b6'].map((id) => [id, { site: 'Branch' }])));
const mark = (...ids: string[]) => st().onNodesChange(page().nodes.map((n) => ({ type: 'select' as const, id: n.id, selected: ids.includes(n.id) })));
const nudge = (id: string, dx: number, dy: number) => {
  const p = page().nodes.find((n) => n.id === id)!.position;
  st().onNodesChange([{ type: 'position', id, position: { x: p.x + dx, y: p.y + dy }, dragging: false }]);
};

afterEach(() => open({ nodes: [], edges: [] }, []));

describe('a selection on a page with folded fans', () => {
  it('takes everything at Select all, and says how much of it is behind chips', () => {
    open();
    expect(drawn().size).toBe(3);
    st().selectAll(reach());
    expect(page().nodes.every((n) => n.selected)).toBe(true);
    st().sayFolded('fold.selected');
    expect(st().statusMessage).toBe('Selected 16 devices, 13 of them folded away.');
  });

  it('is deleted whole, counted, and comes back at one undo', () => {
    open();
    st().selectAll(reach());
    st().deleteSelected();
    expect(page().nodes).toHaveLength(0);
    expect(page().edges).toHaveLength(0);
    expect(st().statusMessage).toBe('Deleted 16 devices, 13 of them folded away. Undo puts it back.');
    st().undo();
    expect(page().nodes).toHaveLength(16);
    expect(page().edges).toHaveLength(15);
  });

  it('is copied and duplicated whole', () => {
    open();
    st().selectAll(reach());
    expect(st().copySelection()).toBe(16);
    expect(st().duplicate()).toBe(16);
    expect(st().statusMessage).toBe('Duplicated 16 devices, 13 of them folded away.');
    expect(page().nodes).toHaveLength(32);
    expect(page().edges).toHaveLength(30);
  });

  it('takes with a device a box caught the fan behind it, and its links', () => {
    open();
    mark('d1');
    expect(st().selectFolded(['d1'], reach())).toBe(7);
    expect(marked()).toBe('a1,a2,a3,a4,a5,a6,a7,d1');
    expect(page().edges.filter((e) => e.selected).map((e) => e.id).sort().join(',')).toBe('d1-a1,d1-a2,d1-a3,d1-a4,d1-a5,d1-a6,d1-a7');
  });

  it('is replaced by the next: nothing stays selected unseen behind a chip', () => {
    open();
    st().selectAll(reach());
    st().dropFolded();
    expect(marked()).toBe('core,d1,d2');
  });

  it('lets go of the links behind a chip with the devices behind it', () => {
    open();
    st().selectFolded(['d1'], reach());
    expect(links()).toHaveLength(7);
    st().unselectFolded('d1');
    expect([marked(), links()]).toEqual(['', []]);
  });

  it('lets go of the links in and into a folded site too, whose box answers only for its devices', () => {
    open(branch(), []);
    fold({ foldedGroups: ['site:Branch'] });
    st().selectFolded([BOX], withinReach(new Set([BOX, 'core', 'd1']), foldsNow(st()), null));
    expect(links()).toHaveLength(7);
    st().dropFolded();
    // The box is let go of by the canvas, which holds it.
    expect(marked()).toBe('b1,b2,b3,b4,b5,b6,d2');
    expect(links()).toEqual([]);
    st().selectFolded([BOX], withinReach(new Set([BOX, 'core', 'd1']), foldsNow(st()), null));
    st().unselectFolded(BOX);
    expect([marked(), links()]).toEqual(['', []]);
  });

  it('says so when links went from behind a chip, alone or beside a device', () => {
    open();
    st().onEdgesChange(['d1-a1', 'd1-a2'].map((id) => ({ type: 'select' as const, id, selected: true })));
    st().deleteSelected();
    expect(st().statusMessage).toBe('Deleted 2 links, 2 of them folded away. Undo puts it back.');
    st().undo();
    useStore.setState({ statusMessage: null });
    st().selectNone();
    mark('b1');
    st().onEdgesChange([{ type: 'select', id: 'd1-a1', selected: true }]);
    st().deleteSelected();
    expect(st().statusMessage).toBe('Deleted 1 device, 1 of them folded away, and 1 link, 1 of them folded away. Undo puts it back.');
  });

  it('leaves out of a folded site what a filter hides of it, as of a fan', () => {
    open(branch(), []);
    fold({ foldedGroups: ['site:Branch'] });
    // The box is drawn for the one device in it that matches.
    expect([...withinReach(new Set([BOX]), foldsNow(st()), new Set(['b3']))].sort()).toEqual(['b3', BOX]);
  });

  it('leaves out what a view keeps off the page', () => {
    const e = estate({ a7: { layers: ['later'] } });
    open(e);
    useStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, n) => (n === 0 ? { ...p, canvas: { ...p.canvas, layers: [{ id: 'base', name: 'Base', visible: true, locked: false }, { id: 'later', name: 'Later', visible: false, locked: false }] } } : p)) } }));
    // Drawn is what the canvas draws: the hidden view is not in it.
    const shown = new Set([...drawn()].filter((id) => id !== 'a7'));
    st().selectAll(withinReach(shown, foldsNow(st()), null));
    expect(marked()).toBe('a1,a2,a3,a4,a5,a6,b1,b2,b3,b4,b5,b6,core,d1,d2');
    useStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, n) => (n === 0 ? { ...p, canvas: {} as typeof p.canvas } : p)) } }));
  });
});

describe('a device that carries a folded fan', () => {
  it('carries it when it is moved, and one undo puts all of it back', () => {
    open();
    st().commit();
    nudge('d1', 500, -40);
    expect([at('d1'), at('a1'), at('a7')]).toEqual(['800,160', '590,360', '1130,360']);
    // Nothing else.
    expect([at('d2'), at('b1'), at('core')]).toEqual(['900,200', '790,400', '600,0']);
    expect(st().statusMessage).toBe('Moved 8 devices, 7 of them folded away.');
    st().undo();
    expect([at('d1'), at('a1'), at('a7')]).toEqual(['300,200', '90,400', '630,400']);
  });

  it('moves alone once its fan is open', () => {
    open(estate(), []);
    nudge('d1', 500, -40);
    expect([at('d1'), at('a1')]).toEqual(['800,160', '90,400']);
    expect(st().statusMessage).toBeNull();
  });

  it('leaves what is locked, and moves nothing twice', () => {
    open(estate({ a2: { locked: true } }));
    st().selectAll(reach());
    // The arrow keys name what is selected and not locked.
    st().onNodesChange(page().nodes.filter((n) => n.id !== 'a2').map((n) => ({ type: 'position' as const, id: n.id, position: { x: n.position.x + 60, y: n.position.y } })));
    expect([at('d1'), at('a1'), at('a2'), at('b6')]).toEqual(['360,200', '150,400', '180,400', '1300,400']);
  });

  it('is carried with its fan by a group and by a section', () => {
    open(estate({ d1: { groupId: 'g' }, core: { groupId: 'g' } }));
    nudge('core', 10, 10);
    expect([at('d1'), at('a1'), at('b1')]).toEqual(['310,210', '100,410', '790,400']);
  });

  it('brings its fan when it is lined up', () => {
    open();
    mark('d1', 'core');
    expect(st().arrange(['d1', 'core'], 'top')).toBe(8);
    expect([at('d1'), at('a1'), at('a7')]).toEqual(['300,0', '90,200', '630,200']);
    st().undo();
    expect([at('d1'), at('a1')]).toEqual(['300,200', '90,400']);
  });

  it('is lined up as one with its fan when both are selected', () => {
    open();
    st().selectAll(reach());
    st().arrange(page().nodes.map((n) => n.id), 'left');
    // The three drawn are in line; each fan keeps its shape under its device.
    expect([at('core'), at('d1'), at('d2')]).toEqual(['300,0', '300,200', '300,200']);
    expect([at('a1'), at('b1'), at('b6')]).toEqual(['90,400', '190,400', '640,400']);
  });

  it('brings its fan when a selection is arranged', () => {
    open(estate({}), ['d1', 'd2']);
    mark('core', 'd1', 'd2');
    const before = page().nodes.map((n) => n.position);
    const r = st().flowLayout();
    expect(r.scope).toBe('selection');
    const moved = (id: string) => { const i = page().nodes.findIndex((n) => n.id === id); return `${page().nodes[i]!.position.x - before[i]!.x},${page().nodes[i]!.position.y - before[i]!.y}`; };
    expect(r.moved).toBeGreaterThan(0);
    expect(moved('a3')).toBe(moved('d1'));
    expect(moved('b3')).toBe(moved('d2'));
  });
});

describe('what stands behind which chip', () => {
  it('is behind the nearest of two, and a fan the zoom folds inside a branch folded by hand stays in it', () => {
    open(estate(), []);
    fold({ collapsed: ['core'], autoCollapsed: ['d1', 'd2'] });
    // The branch is folded: its distribution switches do not come back.
    expect([...drawn()]).toEqual(['core']);
    expect(foldsNow(st()).behind.get('core')).toHaveLength(15);
    // Both by hand: each stays on the page with what is its own.
    fold({ collapsed: ['core', 'd1'] });
    expect([...drawn()].sort()).toEqual(['core', 'd1']);
    expect(foldsNow(st()).behind.get('d1')).toHaveLength(7);
    expect(foldsNow(st()).behind.get('core')).toHaveLength(7);
  });

  it('is behind a folded site\'s box, which is selected, moved and lined up as one', () => {
    open(branch(), []);
    fold({ foldedGroups: ['site:Branch'] });
    expect(foldsNow(st()).behind.get(BOX)).toHaveLength(7);
    st().selectAll(withinReach(new Set([BOX, 'core']), foldsNow(st()), null));
    expect(marked()).toBe('b1,b2,b3,b4,b5,b6,core,d2');
    st().arrange(page().nodes.filter((n) => n.selected).map((n) => n.id), 'top');
    // The box stands at its devices' top left corner, 790,200: up to the core.
    expect([at('core'), at('d2'), at('b1')]).toEqual(['600,0', '900,0', '790,200']);
  });
});
