/**
 * Sections on a diagram: a labelled area that holds the devices inside it.
 *
 * Grouping by selection already exists and is the right tool for "these three
 * things belong together". It is the wrong tool for "everything in this half
 * of the picture is the DMZ", because that membership is not a list somebody
 * maintains — it is wherever the boxes happen to be. A section is drawn, it
 * says what it is, and anything standing in it moves with it.
 *
 * Membership is therefore geometric and recomputed, never stored. Nothing has
 * to be re-assigned when a device is dragged into a section, and a device
 * dragged out is simply out.
 */
import type { TopoNode } from '../state/store';

export const ZONE_TYPE = 'zone';

export function isZone(node: TopoNode | undefined): boolean {
  return (
    node?.type === 'device' &&
    (node.data as { deviceType?: string }).deviceType === ZONE_TYPE
  );
}

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

function boxOf(node: TopoNode): Box {
  return {
    x: node.position.x,
    y: node.position.y,
    w: node.width ?? node.measured?.width ?? 320,
    h: node.height ?? node.measured?.height ?? 220,
  };
}

/** Whether a node's middle stands inside a box.
 *
 *  The middle rather than the whole outline: a device half over the edge of a
 *  section belongs to whichever side most of it is on, and requiring full
 *  containment means a device touching the border silently stops moving with
 *  the section it visibly sits in. */
function centreInside(node: TopoNode, box: Box): boolean {
  const b = boxOf(node);
  const cx = b.x + b.w / 2;
  const cy = b.y + b.h / 2;
  return cx >= box.x && cx <= box.x + box.w && cy >= box.y && cy <= box.y + box.h;
}

/**
 * What a section currently holds.
 *
 * A section inside another section is held by the outer one, and so is
 * everything in it — that is what makes "Site A" containing "DMZ" work. A
 * section never holds itself.
 */
export function contentsOf(zone: TopoNode, nodes: TopoNode[]): TopoNode[] {
  const box = boxOf(zone);
  return nodes.filter((n) => n.id !== zone.id && centreInside(n, box));
}

/**
 * How much each node should move when sections are dragged.
 *
 * Returned as a map rather than applied here so the caller can skip nodes
 * React Flow has already moved — dragging a selection emits a change per node,
 * and moving those again would send anything both selected and inside a
 * section twice as far.
 */
export function zoneDeltas(
  moved: { id: string; dx: number; dy: number }[],
  before: TopoNode[],
): Map<string, { dx: number; dy: number }> {
  const out = new Map<string, { dx: number; dy: number }>();
  for (const m of moved) {
    if (m.dx === 0 && m.dy === 0) continue;
    const zone = before.find((n) => n.id === m.id);
    if (!zone || !isZone(zone)) continue;
    for (const held of contentsOf(zone, before)) {
      if ((held.data as { locked?: boolean }).locked) continue;
      // A node inside two sections that both moved follows the first; adding
      // both deltas would send it twice as far as either.
      if (!out.has(held.id)) out.set(held.id, { dx: m.dx, dy: m.dy });
    }
  }
  return out;
}

/** Never part of what a layout places: a section holds devices, and a line
 *  of text or a callout is about them. */
const ABOUT_THE_DIAGRAM = new Set(['zone', 'text', 'callout']);
/** Drawn boxes. One with links, or standing alone, is a thing on the
 *  diagram like any device (a diagram may be made of nothing else); one
 *  with things standing on it is a frame drawn round them. */
const DRAWN_BOXES = new Set(['rectangle', 'rounded', 'circle', 'diamond']);

const kindOf = (node: TopoNode) => (node.data as { deviceType?: string }).deviceType ?? '';

/**
 * What a layout places, of a page's nodes: the devices, and the drawn
 * boxes that are things on the diagram and not frames round other things.
 *
 * Left where somebody put them: notes, sections, text and callouts, and a
 * drawn box that has something standing on it. They are shapes on the page
 * like any device, with no links and no place in a hierarchy, and a layout
 * that took them for unlinked devices filed each one in a row away from
 * what it was about.
 */
export function laidOut(nodes: TopoNode[]): TopoNode[] {
  // What can stand on a frame: anything that is itself a thing on the page.
  const things = nodes.filter((n) => n.type === 'device' && !ABOUT_THE_DIAGRAM.has(kindOf(n)));
  return things.filter((n) => {
    if (!DRAWN_BOXES.has(kindOf(n))) return true;
    const box = boxOf(n);
    // A frame has something wholly inside it. Boxes merely overlapping, a
    // heap of them waiting to be arranged, are not frames of one another.
    return !things.some((other) => other.id !== n.id && wholeInside(other, box));
  });
}

/**
 * What Tidy evens out: everything that stands free on the page, notes and
 * text among them, so that what was left of or above another thing still
 * is. Not a section or a frame: those are round other things, and moved as
 * one of a row they came away from what they held.
 */
export function standingFree(nodes: TopoNode[]): TopoNode[] {
  const placed = new Set(laidOut(nodes).map((n) => n.id));
  return nodes.filter((n) => n.type !== 'device' || placed.has(n.id) || (ABOUT_THE_DIAGRAM.has(kindOf(n)) && !isZone(n)));
}

/** Whether a node lies wholly inside a box. */
function wholeInside(node: TopoNode, box: Box): boolean {
  const b = boxOf(node);
  return b.x >= box.x && b.y >= box.y && b.x + b.w <= box.x + box.w && b.y + b.h <= box.y + box.h && (b.w < box.w || b.h < box.h);
}

/**
 * Sections put back round what stood in them, after a layout moved the
 * devices and left the sections where they were.
 *
 * A section holds whatever stands in it, by where things are. A layout that
 * moves the devices and not the section empties it; one that moved the
 * section as a device of its own did the same from the other side. So each
 * section that held devices is redrawn round those same devices where they
 * now are, with the margin it had round them before. One that held none, or
 * is locked, stays as it was.
 */
export function refitZones(
  before: TopoNode[],
  moved: ReadonlyMap<string, { x: number; y: number }>,
): Map<string, { x: number; y: number; width: number; height: number }> {
  const out = new Map<string, { x: number; y: number; width: number; height: number }>();
  const placed = new Set(laidOut(before).map((n) => n.id));
  const around = (nodes: TopoNode[], where: (n: TopoNode) => { x: number; y: number }) => {
    let left = Infinity, top = Infinity, right = -Infinity, bottom = -Infinity;
    for (const n of nodes) {
      const b = boxOf(n);
      const at = where(n);
      left = Math.min(left, at.x);
      top = Math.min(top, at.y);
      right = Math.max(right, at.x + b.w);
      bottom = Math.max(bottom, at.y + b.h);
    }
    return { left, top, right, bottom };
  };
  for (const zone of before) {
    if (!isZone(zone) || (zone.data as { locked?: boolean }).locked) continue;
    const held = contentsOf(zone, before).filter((n) => placed.has(n.id));
    if (held.length === 0 || !held.some((n) => moved.has(n.id))) continue;
    const z = boxOf(zone);
    const was = around(held, (n) => n.position);
    const now = around(held, (n) => moved.get(n.id) ?? n.position);
    // The room it left round its devices, and never less than a little.
    const room = (v: number) => Math.max(12, v);
    const x = now.left - room(was.left - z.x);
    const y = now.top - room(was.top - z.y);
    const width = now.right + room(z.x + z.w - was.right) - x;
    const height = now.bottom + room(z.y + z.h - was.bottom) - y;
    if (x !== z.x || y !== z.y || width !== z.w || height !== z.h) out.set(zone.id, { x, y, width, height });
  }
  return out;
}
