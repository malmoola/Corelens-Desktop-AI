/**
 * The three layouts on a page with sections and notes on it: a section's own
 * devices stay inside it and no other comes to stand there; nothing is put
 * on a note, a line of text or a drawn box, and none of those covers a
 * device; and the links between a section and the rest pass between devices,
 * as they do on a page without one.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { hubLayout } from './hubLayout';
import { applied, overAsDrawn, sectionsOf } from './layoutChecks.fixture';
import { headOffice, lockedAndSection } from './layoutFixtures';
import { footprintBox } from './layoutFootprint';
import { canvasShapeOf, layoutLinks } from './linkLayout';
import { linkReach } from './linkPath';
import { arrangePage, footprintsOf } from './layoutScope';
import { tierLayout } from './tierLayout';
import { useStore, type TopoEdge, type TopoNode } from '../state/store';

const load = (nodes: unknown, edges: unknown) =>
  useStore.setState((st) => ({
    doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: nodes as never, edges: edges as never, canvas: { ...p.canvas, arranged: undefined } } : p)) },
    past: [],
    future: [],
  }));
const page = () => useStore.getState().doc.pages[0]!;
afterEach(() => load([], []));

const about = (n: TopoNode) => n.type !== 'device' || (n.data as { deviceType?: string }).deviceType === 'text';
/** The devices something written on the page lies over, with their names. */
function covered(nodes: readonly TopoNode[], edges: readonly TopoEdge[]): string[] {
  const devices = nodes.filter((n) => !about(n) && (n.data as { deviceType?: string }).deviceType !== 'zone');
  const feet = footprintsOf(devices, edges);
  return nodes.filter(about).flatMap((n) => {
    const r = { x: n.position.x, y: n.position.y, w: n.width ?? 180, h: n.height ?? 60 };
    return devices.filter((d) => {
      const b = footprintBox(d.position, feet.get(d.id)!);
      return b.x < r.x + r.w && r.x < b.x + b.w && b.y < r.y + r.h && r.y < b.y + b.h;
    }).map((d) => `${n.id} over ${d.id}`);
  });
}

const LAYOUTS: [string, () => { moved: number }][] = [
  ['Arrange by layer', () => useStore.getState().flowLayout()],
  ['Hub and spoke', () => useStore.getState().autoLayout('radial')],
  ['the mesh', () => useStore.getState().autoLayout('force')],
];

describe('a page with sections and notes', () => {
  it.each(LAYOUTS)('%s keeps each section to its own devices, and notes and devices clear of each other', (_name, press) => {
    const f = headOffice();
    load(f.nodes, f.edges);
    const before = sectionsOf(page().nodes);
    const notes = page().nodes.filter(about).map((n) => n.position);
    expect(press().moved).toBeGreaterThan(0);
    expect(sectionsOf(page().nodes)).toEqual(before);
    expect(covered(page().nodes, page().edges)).toEqual([]);
    expect(page().nodes.filter(about).map((n) => n.position)).toEqual(notes);
    // A device wholly inside its frame, and one of no section wholly outside.
    const zones = page().nodes.filter((n) => (n.data as { deviceType?: string }).deviceType === 'zone');
    for (const n of page().nodes) {
      if (about(n) || zones.includes(n)) continue;
      for (const z of zones) {
        const [w, h] = [z.width!, z.height!];
        const inside = n.position.x >= z.position.x && n.position.y >= z.position.y && n.position.x + 76 <= z.position.x + w && n.position.y + 76 <= z.position.y + h;
        const outside = n.position.x >= z.position.x + w || n.position.x + 76 <= z.position.x || n.position.y >= z.position.y + h || n.position.y + 76 <= z.position.y;
        expect(before.get(n.id)!.includes(z.id) ? inside : outside, `${n.id} and ${z.id}`).toBe(true);
      }
    }
    // Asked again, it stands.
    expect(press().moved).toBe(0);
  });

  it.each([['Arrange by layer', 'bezier', tierLayout], ['Arrange by layer', 'smoothstep', tierLayout], ['Arrange by layer', 'straight', tierLayout], ['Hub and spoke', 'bezier', hubLayout], ['Hub and spoke', 'smoothstep', hubLayout], ['Hub and spoke', 'straight', hubLayout]] as const)(
    '%s, %s: every link between a section and the rest passes between devices, and no two lie on one line',
    (_name, pathType, engine) => {
      const f = headOffice();
      for (const e of f.edges) (e.data as { pathType: string }).pathType = pathType;
      const nodes = f.nodes as unknown as TopoNode[];
      const edges = f.edges as unknown as TopoEdge[];
      const done = arrangePage(nodes, edges, engine);
      expect(overAsDrawn(f, done).symbols).toEqual([]);
      if (pathType === 'smoothstep') return;
      const after = applied(nodes, done).filter((n) => !about(n));
      const lay = layoutLinks(after, edges, { shapeOf: canvasShapeOf('glyph') });
      const lines = edges.map((e) => ({ e, line: linkReach(pathType, lay.get(e.id)!) }));
      const near = (p: { x: number; y: number }, line: readonly { x: number; y: number }[]) => line.some((q, i) => {
        if (i === 0) return false;
        const a = line[i - 1]!;
        const t = Math.max(0, Math.min(1, ((p.x - a.x) * (q.x - a.x) + (p.y - a.y) * (q.y - a.y)) / Math.max(1e-6, (q.x - a.x) ** 2 + (q.y - a.y) ** 2)));
        return Math.hypot(p.x - a.x - t * (q.x - a.x), p.y - a.y - t * (q.y - a.y)) < 1;
      });
      for (const [i, a] of lines.entries()) for (const b of lines.slice(i + 1)) {
        // Points a tenth of the way apart along the one that lie on the other.
        const on = Array.from({ length: 9 }, (_, k) => a.line[Math.floor(((k + 1) * a.line.length) / 10)]!).filter((p) => near(p, b.line)).length;
        expect(a.line.length > 4 ? on : 0, `${a.e.source}-${a.e.target} on ${b.e.source}-${b.e.target}`).toBeLessThan(4);
      }
    },
  );

  it('moves nothing of a section that has a locked device in it apart, in the mesh', () => {
    const f = lockedAndSection();
    f.nodes.find((n) => n.id === 'srv-2')!.data.locked = true;
    load(f.nodes, f.edges);
    const before = sectionsOf(page().nodes);
    useStore.getState().autoLayout('force');
    expect(sectionsOf(page().nodes)).toEqual(before);
  });
});
