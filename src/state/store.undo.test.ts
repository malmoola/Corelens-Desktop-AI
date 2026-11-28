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
