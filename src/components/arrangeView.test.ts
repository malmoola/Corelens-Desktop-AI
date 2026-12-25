/** The window after a layout: what was asked for is what is in it. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { viewToResult, viewWithStep } from './arrangeView';
import { useStore, type TopoNode } from '../state/store';

const node = (id: string, x: number, y: number, selected = false) => ({ id, type: 'device', position: { x, y }, width: 76, height: 76, selected, data: {} }) as unknown as TopoNode;
const nodes = [node('a', 0, 0), node('b', 3000, 2000)];
const near = [node('a', 0, 0, true), node('b', 200, 100, true)];
const flow = { getViewport: () => ({ x: 0, y: 0, zoom: 1 }) };
const size = { width: 1600, height: 1000 };
const shown = (...args: [Parameters<typeof viewToResult>[0], TopoNode[], boolean?]) => {
  const fit = vi.fn();
  viewToResult(args[0], args[1], flow, size, fit, args[2]);
  return fit.mock.calls.length > 0;
};

describe('the view after a layout', () => {
  it('shows the page whole when something moved, and when all of it stood there already', () => {
    expect(shown({ moved: 5, scope: 'page' }, nodes)).toBe(true);
    expect(shown({ moved: 0, scope: 'page', already: true }, nodes)).toBe(true);
  });

  it('stays where it is when there was nothing to lay out', () => {
    expect(shown({ moved: 0, scope: 'page' }, nodes)).toBe(false);
    expect(shown({ moved: 0, scope: 'page', already: false }, nodes)).toBe(false);
  });

  it('stays on a selection that is in the window, moved or not', () => {
    expect(shown({ moved: 2, scope: 'selection' }, near)).toBe(false);
    expect(shown({ moved: 0, scope: 'selection', already: true }, near)).toBe(false);
  });
});

describe('the view of a layout undone', () => {
  const was = [node('a', 0, 0), node('b', 100, 0)];
  const now = [node('a', 0, 0), node('b', 9000, 0)];
  /** The canvas's view, moved by a fit and by hand. */
  const canvas = () => {
    let view = { x: 0, y: 0, zoom: 1 };
    return { getViewport: () => view, setViewport: (v: typeof view) => { view = v; } };
  };
  const laidOut = (flow: ReturnType<typeof canvas>) => {
    useStore.setState((s) => ({ past: [{ ...s.past[0], pages: s.doc.pages.map((p) => ({ ...p, nodes: was })), activePageId: s.doc.activePageId, probes: [] }] }));
    viewToResult({ moved: 1, scope: 'page' }, now, flow, size, () => flow.setViewport({ x: 5, y: 5, zoom: 0.1 }));
    vi.advanceTimersByTime(500);
  };
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => {
    vi.useRealTimers();
    useStore.setState({ past: [] });
  });

  it('is the one the page had before it, and done again the layout’s', () => {
    const flow = canvas();
    laidOut(flow);
    expect(flow.getViewport().zoom).toBe(0.1);
    viewWithStep(now, was, flow);
    expect(flow.getViewport()).toEqual({ x: 0, y: 0, zoom: 1 });
    viewWithStep(was, now, flow);
    expect(flow.getViewport()).toEqual({ x: 5, y: 5, zoom: 0.1 });
  });

  it('stays where it was moved to since, and is left alone by any other change of the page', () => {
    const flow = canvas();
    laidOut(flow);
    viewWithStep(now, [...now], flow);
    expect(flow.getViewport().zoom).toBe(0.1);
    flow.setViewport({ x: 70, y: 70, zoom: 0.5 });
    viewWithStep(now, was, flow);
    expect(flow.getViewport()).toEqual({ x: 70, y: 70, zoom: 0.5 });
  });
});
