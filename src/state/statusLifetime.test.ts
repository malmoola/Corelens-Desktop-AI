/**
 * The status line's lifetime, wired to the store: which lines an undo or
 * another page takes away. One about the diagram, whether it was said with
 * the step it tells of or said to be about the page; and no other, however
 * lately somebody moved the pointer.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { installStatusLifetime } from './statusLifetime';
import { useStore } from './store';

const initial = useStore.getState();
const line = () => useStore.getState().statusMessage;
let stop: () => void = () => undefined;

beforeEach(() => {
  vi.useFakeTimers();
  // As much of a window as the line's timing asks of one.
  vi.stubGlobal('window', Object.assign(new EventTarget(), {
    setTimeout: (run: () => void, ms: number) => setTimeout(run, ms),
    clearTimeout: (timer: number) => clearTimeout(timer),
  }));
  vi.stubGlobal('document', { querySelectorAll: () => [] });
  stop = installStatusLifetime();
  useStore.getState().addPage();
  vi.advanceTimersByTime(1000);
  window.dispatchEvent(new Event('pointermove'));
});
afterEach(() => {
  stop();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  useStore.setState(initial, true);
});

/** Another page, as a click on its tab goes to it. */
const otherPage = () => {
  const { doc, setActivePage } = useStore.getState();
  setActivePage(doc.pages.find((p) => p.id !== doc.activePageId)!.id);
};

describe('what an undo or another page takes away', () => {
  it('is not a save that failed, nor how a run ended', () => {
    const failed = 'Saved on this machine, but not to the shared folder: it is offline.';
    useStore.setState({ statusMessage: failed });
    vi.advanceTimersByTime(300);
    otherPage();
    expect(line()).toBe(failed);
    vi.advanceTimersByTime(300);
    useStore.getState().commit();
    vi.advanceTimersByTime(3500);
    useStore.getState().undo();
    expect(line()).toBe(failed);
    vi.advanceTimersByTime(10_000);
    expect(line()).toBeNull();
  });

  it('is what a step said it did', () => {
    useStore.getState().commit();
    useStore.getState().setStatusMessage('Moved 2 objects.');
    vi.advanceTimersByTime(300);
    expect(line()).toBe('Moved 2 objects.');
    useStore.getState().undo();
    expect(line()).toBeNull();
  });

  it('is what went with a device that was dragged, said long after the drag began', () => {
    const dev = (id: string, deviceType: string, x: number, y: number) => ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType, tags: [], addresses: [] } });
    const nodes = [dev('d1', 'distribution-switch', 300, 0), ...[1, 2, 3, 4, 5, 6].map((i) => dev(`a${i}`, 'access-switch', i * 90, 200))];
    const edges = [1, 2, 3, 4, 5, 6].map((i) => ({ id: `e${i}`, source: 'd1', target: `a${i}`, type: 'live', data: {} }));
    useStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p) => (p.id === s.doc.activePageId ? { ...p, nodes, edges } : p)) } as never, autoCollapsed: ['d1'] }));
    useStore.getState().commit();
    for (const x of [320, 340, 360]) {
      vi.advanceTimersByTime(100);
      useStore.getState().onNodesChange([{ type: 'position', id: 'd1', position: { x, y: 0 }, dragging: x < 360 }]);
    }
    vi.advanceTimersByTime(500);
    expect(line()).toBe('Moved 7 devices, 6 of them folded away.');
    useStore.getState().undo();
    expect(line()).toBeNull();
  });

  it('is what was said to be selected, once something else is or nothing', () => {
    const say = () => {
      useStore.setState((s) => ({ doc: { ...s.doc, pages: s.doc.pages.map((p) => (p.id === s.doc.activePageId ? { ...p, nodes: ['n1', 'n2', 'n3'].map((id) => ({ id, type: 'device', position: { x: 0, y: 0 }, selected: id !== 'n3', data: { label: id } })) } : p)) } as never }));
      useStore.getState().sayOfDiagram('Selected 2 devices.', 'selection');
      // The box ends with its links marked, in the same act.
      useStore.getState().select('n1', null);
      vi.advanceTimersByTime(300);
      expect(line()).toBe('Selected 2 devices.');
    };
    say();
    // What changes nothing of what is selected leaves it.
    useStore.getState().updateNodeData('n3', { label: 'renamed' });
    useStore.getState().sayOfDiagram('Selected 2 devices.', 'selection');
    vi.advanceTimersByTime(300);
    expect(line()).toBe('Selected 2 devices.');
    useStore.getState().selectNone();
    expect(line()).toBeNull();
    say();
    useStore.getState().selectOnly('n3', null);
    expect(line()).toBeNull();
    // One that says something else of the diagram is not about the selection.
    useStore.getState().sayOfDiagram('Everything is expanded.');
    vi.advanceTimersByTime(300);
    useStore.getState().selectNone();
    expect(line()).toBe('Everything is expanded.');
  });

  it('is what was said of the page without a step', () => {
    useStore.getState().sayOfDiagram('3 links selected.');
    vi.advanceTimersByTime(300);
    otherPage();
    expect(line()).toBeNull();
    // And one said after it, about something else, is not.
    vi.advanceTimersByTime(300);
    useStore.getState().sayOfDiagram('3 links selected.');
    useStore.getState().setStatusMessage('That address did not answer.');
    vi.advanceTimersByTime(300);
    otherPage();
    expect(line()).toBe('That address did not answer.');
  });
});
