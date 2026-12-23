import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { CULL_MIN_NODES, sideHandles, sizeHints } from './flowCull';

describe('drawing only what is in sight', () => {
  it('is for a large page, and never for paper: the canvas asks React Flow for it by that rule and no other', () => {
    expect(CULL_MIN_NODES).toBe(500);
    const src = readFileSync(new URL('../components/CanvasFlow.tsx', import.meta.url), 'utf8');
    expect(src).toContain('onlyRenderVisibleElements={!printing && nodes.length >= CULL_MIN_NODES}');
    expect(src.match(/onlyRenderVisibleElements/g)).toHaveLength(1);
  });
});

describe('what React Flow is told about an object it has not drawn', () => {
  it('a device has a handle at the middle of each side, named as its element names them', () => {
    const h = sideHandles(76, 76);
    expect(h.map((x) => x.id)).toEqual(['t', 'r', 'b', 'l']);
    expect(h.map((x) => [x.x, x.y])).toEqual([[38, 0], [76, 38], [38, 76], [0, 38]]);
    // Every one a source: links are looked for among sources at both ends.
    expect(new Set(h.map((x) => x.type))).toEqual(new Set(['source']));
    // And the names the device's own element gives them.
    const device = readFileSync(new URL('../components/nodes/DeviceNode.tsx', import.meta.url), 'utf8');
    for (const id of ['t', 'r', 'b', 'l']) expect(device).toContain(`id="${id}" className="cv-handle"`);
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
