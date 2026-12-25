/**
 * Undo takes back one thing.
 *
 * What is typed into the inspector, a name changed on the canvas, a check
 * added or removed and the edits made from a menu took no step of their
 * own: one Undo went back to before the last thing that did (a drag, say),
 * and everything typed since went with it: fifteen devices' serial numbers
 * for one Ctrl+Z, kept by the next autosave. Each edit is now a step, and
 * typing in one field is one edit, not one a key.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { packHistory, unpackHistory } from '../lib/historyStore';
import { useStore } from './store';

const dev = (id: string, label: string) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label, deviceType: 'router', tags: [], addresses: [], serial: '', notes: '' } }) as never;
const link = (id: string, source: string, target: string) => ({ id, source, target, type: 'live', data: { label: '' } }) as never;
const probe = (id: string, objectId: string) =>
  ({ id, objectId, objectKind: 'node', name: id, kind: 'icmp', target: '192.0.2.1', enabled: true, intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 1 }) as never;

function page(nodes: unknown[], edges: unknown[] = [], probes: unknown[] = []) {
  useStore.setState((st) => ({
    doc: { ...st.doc, probes: probes as never, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never } : p)) },
    past: [],
    future: [],
    dirty: false,
  }));
}
const data = (id: string) => useStore.getState().doc.pages[0]!.nodes.find((n) => n.id === id)!.data as { label: string; serial: string; notes: string };
const steps = () => useStore.getState().past.length;
const type = (id: string, field: 'label' | 'serial' | 'notes', text: string) => {
  // A key at a time, as a field's onChange delivers it.
  for (let n = 1; n <= text.length; n += 1) {
    vi.advanceTimersByTime(90);
    useStore.getState().editNodeData(id, { [field]: text.slice(0, n) });
  }
};

beforeEach(() => vi.useFakeTimers({ now: 1_800_000_000_000 }));
afterEach(() => {
  vi.useRealTimers();
  page([]);
});

describe('an edit typed into a field', () => {
  it('is one step, however many keys it took', () => {
    page([dev('a', 'SW-A')]);
    type('a', 'serial', 'FAKE0000001');
    expect(data('a').serial).toBe('FAKE0000001');
    expect(steps()).toBe(1);
    useStore.getState().undo();
    expect(data('a').serial, 'undo left half a serial number').toBe('');
  });

  it('is taken back alone: what was done before it stays', () => {
    page([dev('a', 'SW-A'), dev('b', 'SW-B')]);
    // Something with a step of its own, then three things typed.
    const first = useStore.getState().doc.activePageId;
    useStore.getState().addPage('Second');
    useStore.getState().setActivePage(first);
    type('a', 'serial', 'FAKE0000001');
    expect(data('a').serial, 'the fixture: the edits are made on the first page').toBe('FAKE0000001');
    type('a', 'notes', 'spare PSU in the cupboard');
    type('b', 'serial', 'FAKE0000002');
    expect(steps()).toBe(4);
    useStore.getState().undo();
    expect(data('b').serial, 'the last thing typed was not taken back').toBe('');
    expect(data('a').serial, 'one Undo took back more than the last thing typed').toBe('FAKE0000001');
    expect(data('a').notes).toBe('spare PSU in the cupboard');
    expect(useStore.getState().doc.pages.length, 'and the page added before went with it').toBe(2);
    useStore.getState().redo();
    expect(data('b').serial).toBe('FAKE0000002');
  });

  it('is a new step after a pause, another field, or anything done in between', () => {
    page([dev('a', 'SW-A')]);
    type('a', 'notes', 'first thought');
    vi.advanceTimersByTime(5_000);
    type('a', 'notes', 'first thought, and a second');
    expect(steps(), 'a pause in the same field').toBe(2);
    type('a', 'serial', 'FAKE1');
    expect(steps(), 'another field').toBe(3);
    type('a', 'notes', 'back to the notes');
    expect(steps(), 'the first field again, after another').toBe(4);
    useStore.getState().undo();
    vi.advanceTimersByTime(200);
    useStore.getState().editNodeData('a', { notes: 'typed straight after an undo' });
    useStore.getState().undo();
    expect(data('a').notes, 'an edit after an undo was folded into the step before the undo').not.toBe('typed straight after an undo');
  });
});

describe('the other edits a person makes', () => {
  it('a link\'s field, a check changed, added and removed are each a step', () => {
    page([dev('a', 'SW-A'), dev('b', 'SW-B')], [link('e1', 'a', 'b')], [probe('p1', 'a')]);
    useStore.getState().editEdgeData('e1', { label: 'uplink' });
    expect(steps()).toBe(1);
    useStore.getState().editProbe({ ...(probe('p1', 'a') as object), target: '192.0.2.9' } as never);
    expect(steps()).toBe(2);
    useStore.getState().editProbe(probe('p2', 'a'));
    expect(steps()).toBe(3);
    useStore.getState().dropProbe('p1');
    expect(steps()).toBe(4);
    expect(useStore.getState().doc.probes.map((p) => p.id)).toEqual(['p2']);
    useStore.getState().undo();
    expect(useStore.getState().doc.probes.map((p) => p.id).sort(), 'the check removed came back alone').toEqual(['p1', 'p2']);
    useStore.getState().undo();
    expect(useStore.getState().doc.probes.map((p) => p.id)).toEqual(['p1']);
    useStore.getState().undo();
    expect((useStore.getState().doc.probes[0] as { target: string }).target).toBe('192.0.2.1');
    useStore.getState().undo();
    expect((useStore.getState().doc.pages[0]!.edges[0]!.data as { label: string }).label).toBe('');
  });
});

describe('a step taken twice with nothing between', () => {
  it('is one step', () => {
    page([dev('a', 'SW-A')]);
    useStore.getState().commit();
    useStore.getState().commit();
    useStore.getState().updateNodeData('a', { label: 'CORE-A' });
    expect(steps(), 'an empty step was left to be undone into nothing').toBe(1);
    useStore.getState().undo();
    expect(data('a').label).toBe('SW-A');
  });
});

describe('the tables a project keeps beside its pages', () => {
  const row = (model: string) => ({ model, endOfSale: '', endOfSupport: '', note: '' });
  const rule = (id: string) => ({ id, name: id }) as never;
  const assertions = (...ids: string[]) => ({ version: 1, assertions: ids.map((id) => ({ id, kind: 'no_half_duplex' })) }) as never;
  afterEach(() => useStore.setState((st) => ({ doc: { ...st.doc, lifecycle: undefined, intentRules: undefined, assertions: undefined } })));

  it('come back with Undo: a lifecycle table read over another', () => {
    page([dev('a', 'SW-A')]);
    useStore.getState().setLifecycle([row('OLD-1')]);
    useStore.getState().setLifecycle([row('NEW-1')]);
    useStore.getState().undo();
    expect(useStore.getState().doc.lifecycle, 'the table replaced by mistake did not come back').toEqual([row('OLD-1')]);
    useStore.getState().undo();
    expect(useStore.getState().doc.lifecycle, 'a first table could not be taken away').toBeUndefined();
    useStore.getState().redo();
    useStore.getState().redo();
    expect(useStore.getState().doc.lifecycle).toEqual([row('NEW-1')]);
  });

  it('take a step of their own: undoing new rules leaves the edit before them', () => {
    page([dev('a', 'SW-A')]);
    useStore.getState().editNodeData('a', { label: 'CORE-A' });
    useStore.getState().setIntentRules([rule('r1')]);
    expect(steps()).toBe(2);
    useStore.getState().undo();
    expect(useStore.getState().doc.intentRules, 'the press changed nothing and used a step').toBeUndefined();
    expect(data('a').label).toBe('CORE-A');
    expect(steps()).toBe(1);
  });

  it('come back with Undo: an assertion removed', () => {
    page([dev('a', 'SW-A')]);
    useStore.getState().setAssertions(assertions('a1', 'a2'));
    useStore.getState().setAssertions(assertions('a2'));
    useStore.getState().undo();
    expect(useStore.getState().doc.assertions).toEqual(assertions('a1', 'a2'));
  });
});

describe('history kept across a reopen', () => {
  afterEach(() => useStore.setState((st) => ({ doc: { ...st.doc, racks: undefined } })));

  it('undoes a rack given another name whole: the rack and the devices in it', () => {
    page([{ ...(dev('a', 'SW-A') as object), data: { label: 'SW-A', deviceType: 'switch', tags: [], addresses: [], rackUnits: 1 } }]);
    useStore.setState((st) => ({ doc: { ...st.doc, racks: undefined } }));
    expect(useStore.getState().addRack('R1', 42)).toBeNull();
    const rackId = useStore.getState().doc.racks![0]!.id;
    expect(useStore.getState().placeInRack('a', rackId, 1)).toBeNull();
    expect(useStore.getState().updateRack(rackId, { name: 'Row-A-1' })).toBeNull();
    // What a save keeps and the next open reads back.
    const { past, future } = useStore.getState();
    const kept = unpackHistory(JSON.parse(JSON.stringify(packHistory(1, past, future))));
    useStore.setState({ past: kept.past, future: kept.future });
    useStore.getState().undo();
    const doc = useStore.getState().doc;
    expect((doc.pages[0]!.nodes[0]!.data as { rack?: string }).rack).toBe('R1');
    expect(doc.racks?.map((r) => r.name), 'the devices went back to a rack name the rack no longer has').toEqual(['R1']);
  });
});

describe('the object the inspector is on', () => {
  const marked = () => useStore.getState().doc.pages[0]!.nodes.filter((n) => n.selected).map((n) => n.id);
  afterEach(() => useStore.setState({ selectedNodeId: null, selectedEdgeId: null }));

  it('is the one Undo leaves highlighted, and Redo after it', () => {
    page([dev('a', 'SW-A'), dev('b', 'SW-B')]);
    const st = () => useStore.getState();
    st().selectOnly('a', null);
    st().commit();
    st().updateNodeData('a', { label: 'A2' });
    st().selectOnly('b', null);
    st().commit();
    st().updateNodeData('b', { label: 'B2' });
    st().undo();
    st().undo();
    expect(marked()).toEqual(['a']);
    expect(st().selectedNodeId, 'the inspector stayed on a device that is not the one highlighted').toBe('a');
    st().redo();
    expect(marked()).toEqual(['b']);
    expect(st().selectedNodeId).toBe('b');
  });

  it('stays where it is when the step moved no mark: a device named from a list, then edited', () => {
    page([dev('a', 'SW-A'), dev('b', 'SW-B')]);
    const st = () => useStore.getState();
    // Found by name, or shown from a report: named for the inspector, not marked.
    st().select('b', null);
    st().editNodeData('b', { serial: 'FAKE0000002' });
    st().undo();
    expect(data('b').serial).toBe('');
    expect(marked()).toEqual([]);
    expect(st().selectedNodeId, 'undoing what was typed closed the inspector it was typed in').toBe('b');
  });

  it('is nobody once Undo has taken the named device away', () => {
    page([dev('a', 'SW-A')]);
    const st = () => useStore.getState();
    st().commit();
    useStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [...p.nodes, { ...(dev('b', 'SW-B') as object), selected: true } as never] } : p)) }, selectedNodeId: 'b' }));
    st().undo();
    expect(st().doc.pages[0]!.nodes.map((n) => n.id)).toEqual(['a']);
    expect(st().selectedNodeId).toBeNull();
  });
});

describe('work done in one go', () => {
  const node = (id: string) => dev(id, id);
  beforeEach(() => useStore.setState((st) => ({ doc: { ...st.doc, activePageId: st.doc.pages[0]!.id, pages: st.doc.pages.slice(0, 1) } })));

  it('is one step however many things it adds, and one Undo takes all of it back', () => {
    page([node('was')]);
    useStore.getState().editNodeData('was', { serial: 'FAKE0000001' });
    const before = steps();
    const store = useStore.getState();
    const said = store.asOneStep(() => {
      for (let i = 0; i < 300; i += 1) {
        store.addNode(node(`n${i}`));
        store.upsertProbe(probe(`p${i}`, `n${i}`));
        if (i > 0) store.addEdge(link(`e${i}`, 'n0', `n${i}`));
      }
      store.editNodeData('was', { notes: 'filled in' });
      store.addPage('More');
      return 'done';
    });
    expect(said).toBe('done');
    expect(steps()).toBe(before + 1);
    store.undo();
    const { doc } = useStore.getState();
    expect(doc.pages.length).toBe(1);
    expect(doc.pages[0]!.nodes.map((n) => n.id)).toEqual(['was']);
    expect(doc.pages[0]!.edges.length).toBe(0);
    expect(doc.probes.length).toBe(0);
    expect(data('was').serial, 'what was done before it went with it').toBe('FAKE0000001');
    store.redo();
    expect(useStore.getState().doc.pages[0]!.nodes.length).toBe(301);
    // And what is done after it takes steps again.
    store.addNode(node('after'));
    expect(steps()).toBe(before + 2);
  });

  it('that changes nothing takes no step and leaves what Redo holds', () => {
    page([node('a')]);
    const store = useStore.getState();
    store.addNode(node('b'));
    store.undo();
    const { past, future } = useStore.getState();
    store.asOneStep(() => undefined);
    expect(useStore.getState().past).toBe(past);
    expect(useStore.getState().future).toBe(future);
  });

  it('that fails half way still takes steps afterwards', () => {
    page([node('a')]);
    const store = useStore.getState();
    expect(() => store.asOneStep(() => {
      store.addNode(node('b'));
      throw new Error('a bad row');
    })).toThrow('a bad row');
    expect(steps()).toBe(1);
    store.addNode(node('c'));
    expect(steps()).toBe(2);
  });
});

describe('the eraser', () => {
  it('takes one step a drag, whatever it passes over', () => {
    page([]);
    const store = useStore.getState();
    for (const id of ['x', 'y', 'z']) store.addInkStroke({ id, points: [0, 0, 10, 10], color: '#ff0000', width: 2 });
    const before = steps();
    store.removeInkStroke('x');
    store.removeInkStroke('y', true);
    expect(steps()).toBe(before + 1);
    store.undo();
    expect((useStore.getState().doc.pages[0]!.canvas.ink ?? []).map((s) => s.id)).toEqual(['x', 'y', 'z']);
  });
});

describe('the page a step is on', () => {
  const on = () => useStore.getState().doc.pages.find((p) => p.id === useStore.getState().doc.activePageId)!.name;
  /** Two pages, the first in front. */
  const two = () => {
    page([dev('a', 'SW-A')]);
    useStore.setState((st) => ({ doc: { ...st.doc, activePageId: st.doc.pages[0]!.id, pages: st.doc.pages.slice(0, 1).map((p) => ({ ...p, name: 'One' })) } }));
    useStore.getState().addPage('Four');
    const [one, four] = useStore.getState().doc.pages.map((p) => p.id);
    return { one: one!, four: four! };
  };
  const count = (id: string) => useStore.getState().doc.pages.find((p) => p.id === id)!.nodes.length;

  it('is in front after Redo, as after Undo', () => {
    const { one, four } = two();
    const s = useStore.getState();
    s.setActivePage(four);
    s.addNode(dev('f', 'ON-FOUR'));
    s.setActivePage(one);
    s.addNode(dev('o', 'ON-ONE'));
    s.undo();
    expect(on()).toBe('One');
    s.undo();
    expect(on()).toBe('Four');
    s.redo();
    expect(count(four)).toBe(1);
    expect(on(), 'the first Redo shows the page it changed').toBe('Four');
    s.redo();
    expect(count(one)).toBe(2);
    expect(on(), 'and the second the page it changed').toBe('One');
    // And back again, from yet another page than the one it is on.
    s.setActivePage(four);
    s.undo();
    expect(on()).toBe('One');
  });

  it('is the one the step changed though something is selected elsewhere since', () => {
    const { one, four } = two();
    const s = useStore.getState();
    s.setActivePage(four);
    s.addNode(dev('f', 'ON-FOUR'));
    s.setActivePage(one);
    s.selectOnly('a', null);
    s.keepSheet({ x: 0, y: 0, w: 900, h: 700 });
    s.undo();
    s.setActivePage(one);
    s.redo();
    expect(on()).toBe('Four');
    // Undone from the other page after a Redo, it is that page again.
    s.setActivePage(one);
    s.undo();
    expect(on()).toBe('Four');
  });

  it('is the page that was added, and for a check the page it was added on', () => {
    const { one, four } = two();
    const s = useStore.getState();
    s.undo();
    expect(useStore.getState().doc.pages.length).toBe(1);
    s.redo();
    expect(on()).toBe('Four');
    s.setActivePage(one);
    s.editProbe(probe('p1', 'a'));
    s.setActivePage(four);
    s.undo();
    expect(on()).toBe('One');
    s.setActivePage(four);
    s.redo();
    expect(on()).toBe('One');
  });
});
