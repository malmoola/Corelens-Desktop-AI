/**
 * The mesh on a page with more on it than devices: `forceLayout` settles
 * the devices, and this keeps the page's sections and notes out of it.
 *
 * - The devices of a section are settled by themselves, and the section with
 *   its frame then stands in the mesh as one thing of that size. Its own
 *   devices stay inside it that way, and no other comes to stand there.
 * - The drawing is then moved, as a whole, to the nearest place where nothing
 *   of it is on a note, a line of text or a drawn box; or, where something
 *   in it stays, each device that is on one is moved off it.
 *
 * A page with none of these is laid out by `forceLayout` alone, as ever.
 */
import { forceLayout, type LayoutEdge, type LayoutNode } from './autoLayout';
import { footprintBox } from './layoutFootprint';
import { Ground, clearOf, type LayoutBlock, type LayoutDevice, type LayoutResult, type LayoutScope, type Point, type Rect } from './layoutPieces';

/** What stands for a section among the devices. */
const SECTION = '\u0000section ';

export function meshLayout(scope: LayoutScope, links: readonly LayoutEdge[]): LayoutResult {
  const byId = new Map(scope.devices.map((d) => [d.id, d]));
  const node = (d: LayoutDevice): LayoutNode => ({ id: d.id, x: d.x, y: d.y, width: d.foot.width, height: d.foot.height, locked: d.fixed });
  // A section with a device in it that stays has its place already.
  const sections = scope.blocks.filter((b): b is LayoutBlock & { pad: NonNullable<LayoutBlock['pad']> } => b.pad !== undefined && !b.ids.some((id) => byId.get(id)!.fixed));
  const sectionOf = new Map(sections.flatMap((b, i) => b.ids.map((id) => [id, i] as const)));

  /** Each section laid out by itself: its devices, from the corner of its
   *  frame, and the size of that. */
  const inner = sections.map((b) => {
    const pos = forceLayout(b.ids.map((id) => node(byId.get(id)!)), links.filter((l) => sectionOf.get(l.source) !== undefined && sectionOf.get(l.source) === sectionOf.get(l.target) && b.ids.includes(l.source)));
    const around = (at: (id: string) => Point) => {
      const x1 = Math.min(...b.ids.map((id) => at(id).x));
      const y1 = Math.min(...b.ids.map((id) => at(id).y));
      return { x1, y1, x2: Math.max(...b.ids.map((id) => at(id).x + byId.get(id)!.foot.width)), y2: Math.max(...b.ids.map((id) => at(id).y + byId.get(id)!.foot.height)) };
    };
    const now = around((id) => pos.get(id)!);
    const was = around((id) => byId.get(id)!);
    const width = now.x2 - now.x1 + b.pad.left + b.pad.right;
    const height = now.y2 - now.y1 + b.pad.top + b.pad.bottom;
    return {
      pos: new Map([...pos].map(([id, p]) => [id, { x: p.x - now.x1 + b.pad.left, y: p.y - now.y1 + b.pad.top }])),
      width,
      height,
      // About the middle of where it stood.
      x: (was.x1 + was.x2 + b.pad.right - b.pad.left - width) / 2,
      y: (was.y1 + was.y2 + b.pad.bottom - b.pad.top - height) / 2,
    };
  });
  const standsFor = (id: string) => (sectionOf.has(id) ? SECTION + sectionOf.get(id)! : id);
  const nodes: LayoutNode[] = [
    ...scope.devices.filter((d) => !sectionOf.has(d.id)).map(node),
    // With a little clear space round the frame.
    ...inner.map((s, i) => ({ id: SECTION + i, x: s.x - FRAME_CLEAR, y: s.y - FRAME_CLEAR, width: s.width + 2 * FRAME_CLEAR, height: s.height + 2 * FRAME_CLEAR })),
  ];
  const settled = forceLayout(nodes, sections.length ? links.map((l) => ({ source: standsFor(l.source), target: standsFor(l.target) })) : links);
  const positions = new Map<string, Point>();
  const frames: Rect[] = [];
  for (const d of scope.devices) {
    const at = settled.get(d.id);
    if (at) positions.set(d.id, at);
  }
  inner.forEach((s, i) => {
    const at = settled.get(SECTION + i)!;
    frames.push({ x: at.x + FRAME_CLEAR, y: at.y + FRAME_CLEAR, w: s.width, h: s.height });
    for (const [id, p] of s.pos) positions.set(id, { x: Math.round(at.x + FRAME_CLEAR + p.x), y: Math.round(at.y + FRAME_CLEAR + p.y) });
  });

  if (scope.obstacles.length) {
    const ground = new Ground();
    for (const o of scope.obstacles) ground.add(o);
    const box = (id: string) => footprintBox(positions.get(id)!, byId.get(id)!.foot);
    if (scope.devices.some((d) => d.fixed)) {
      const on = [...positions.keys()].filter((id) => ground.hits(box(id)));
      for (const [id] of positions) if (!on.includes(id)) ground.add(box(id));
      for (const d of scope.devices) if (d.fixed) ground.add(footprintBox(d, d.foot));
      for (const id of on) {
        const by = clearOf([box(id)], ground);
        const p = positions.get(id)!;
        positions.set(id, { x: Math.round(p.x + by.x), y: Math.round(p.y + by.y) });
        ground.add(box(id));
      }
    } else {
      const by = clearOf([...frames, ...[...positions.keys()].map(box)], ground);
      if (by.x || by.y) for (const [id, p] of positions) positions.set(id, { x: Math.round(p.x + by.x), y: Math.round(p.y + by.y) });
    }
  }
  return { positions, unitOf: new Map(), owner: new Map(), blockOf: new Map(), tiers: 0 };
}

/** Kept clear round a section's frame, for the names of what stands by it. */
const FRAME_CLEAR = 40;
