import { describe, expect, it } from 'vitest';
import { CULL_MIN_NODES, sideHandles, sizeHints } from './flowCull';
import { readText } from './sourceText.fixture';

describe('drawing only what is in sight', () => {
  it('is for a large page, and never for paper: the canvas asks React Flow for it by that rule and no other', () => {
    expect(CULL_MIN_NODES).toBe(500);
    const src = readText(new URL('../components/CanvasFlow.tsx', import.meta.url));
    expect(src).toContain('onlyRenderVisibleElements={!printing && nodes.length >= CULL_MIN_NODES}');
    expect(src.match(/onlyRenderVisibleElements/g)).toHaveLength(1);
  });
});

describe('what React Flow is told about an object it has not drawn', () => {
  it('a device has one handle, at the middle of its top, named as its element names it', () => {
    const h = sideHandles(76, 76);
    expect(h.map((x) => x.id)).toEqual(['t']);
    expect(h.map((x) => [x.x, x.y])).toEqual([[38, 0]]);
    // A source: links are looked for among sources at both ends.
    expect(h[0]!.type).toBe('source');
    // The device's own element has it first in both of its forms, before
    // any handle a theme adds, since a link ends on the first.
    const device = readText(new URL('../components/nodes/DeviceNode.tsx', import.meta.url));
    const first = '<Handle type="source" position={Position.Top} id="t" className="cv-handle" isConnectable={false} />';
    const forms = device.split(first);
    expect(forms).toHaveLength(3);
    expect(forms[1]!.trimStart().startsWith('{theme === BLUEPRINT_THEME && <OtherHandles />}')).toBe(true);
    expect(forms[2]!.trimStart().startsWith('{theme === BLUEPRINT_THEME && <OtherHandles />}')).toBe(true);
  });

  it('a link is handed to React Flow with no handle named, whatever side the page names for it', () => {
    // A link that names a handle its device does not have is not drawn at all.
    const canvas = readText(new URL('../components/CanvasFlow.tsx', import.meta.url));
    expect(canvas).toContain('const plain = { ...e, sourceHandle: null, targetHandle: null, ariaLabel, zIndex };');
    expect(canvas).toContain('const out = dimmed ? { ...plain,');
  });

  it('one list per size, however many devices are that size', () => {
    expect(sideHandles(76, 76)).toBe(sideHandles(76, 76));
    expect(sideHandles(168, 92)).not.toBe(sideHandles(76, 76));
  });

  it('an object with a size of its own is known without being drawn', () => {
    const hints = sizeHints({ width: 76, height: 76 }, true)!;
    expect(hints.measured).toEqual({ width: 76, height: 76 });
    expect(hints.handles).toBe(sideHandles(76, 76));
  });

  it('a size the canvas has measured is kept over the one asked for', () => {
    const measured = { width: 80, height: 91 };
    expect(sizeHints({ width: 76, height: 76, measured }, true)!.measured).toBe(measured);
    expect(sizeHints({ width: 76, height: 76, measured: {} }, true)!.measured).toEqual({ width: 76, height: 76 });
  });

  it('text and notes have a size and no handles', () => {
    const hints = sizeHints({ width: 168, height: 44 }, false)!;
    expect(hints.handles).toEqual([]);
    expect(hints.measured).toEqual({ width: 168, height: 44 });
  });

  it('an object that takes the size of what it holds is left to be drawn and measured', () => {
    expect(sizeHints({}, true)).toBeNull();
    expect(sizeHints({ width: 120 }, true)).toBeNull();
    expect(sizeHints({ width: 0, height: 0 }, true)).toBeNull();
  });
});
