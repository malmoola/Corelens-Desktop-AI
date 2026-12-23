/**
 * Drawing only what is in sight, on a large page.
 *
 * A page of a thousand devices zoomed in to read shows fifteen of them.
 * Every device and link drawn costs the browser on each frame whether it is
 * in sight or not: the page's elements are walked to paint and to layer
 * what moved, and each one's place is worked out again. Past
 * `CULL_MIN_NODES` objects the canvas hands that to React Flow, which then
 * keeps elements only for what the window shows. Below it nothing changes:
 * a small page is drawn whole, as it always was.
 *
 * React Flow draws every object once whatever the window shows, to measure
 * it and its handles, unless it is told both up front. A device's size is
 * its own, and its four handles are at the middles of its sides, so both
 * are said here (`sizeHints`), and a large page opens without first
 * drawing all of itself.
 */
import { Position, type Node } from '@xyflow/react';

/** From this many objects on, a page is drawn only where it is in sight.
 *  Never on paper, which is printed from the elements. */
export const CULL_MIN_NODES = 500;

type Handles = NonNullable<Node['handles']>;

const NO_HANDLES: Handles = [];
const sets = new Map<string, Handles>();

/** The four handles of an object of this size, one at the middle of each
 *  side, as the object's own element has them. One list per size, shared. */
export function sideHandles(width: number, height: number): Handles {
  const key = `${width}x${height}`;
  let set = sets.get(key);
  if (!set) {
    set = [
      { id: 't', type: 'source', position: Position.Top, x: width / 2, y: 0, width: 1, height: 1 },
      { id: 'r', type: 'source', position: Position.Right, x: width, y: height / 2, width: 1, height: 1 },
      { id: 'b', type: 'source', position: Position.Bottom, x: width / 2, y: height, width: 1, height: 1 },
      { id: 'l', type: 'source', position: Position.Left, x: 0, y: height / 2, width: 1, height: 1 },
    ];
    sets.set(key, set);
  }
  return set;
}

/**
 * What React Flow is told about an object it has not drawn yet: its size
 * and where its handles are. Null for an object whose size is not its own
 * (one that takes the size of what it holds): that one is drawn once and
 * measured, as before. `linked` is whether links can end on it; text and
 * notes have no handles.
 */
export function sizeHints(
  node: { width?: number; height?: number; measured?: { width?: number; height?: number } },
  linked: boolean,
): { handles: Handles; measured: { width?: number; height?: number } } | null {
  const { width, height } = node;
  if (typeof width !== 'number' || typeof height !== 'number' || !(width > 0) || !(height > 0)) return null;
  const measured = node.measured?.width && node.measured?.height ? node.measured : { width, height };
  return { handles: linked ? sideHandles(width, height) : NO_HANDLES, measured };
}
