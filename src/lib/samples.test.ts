/**
 * The samples are what a new person opens first: everything written on
 * them can be read. Placed as the canvas and an export place it, no link's
 * label lies on a device or on what is written under one, each stays by
 * its own link, and no port's name is left without room.
 */
import { describe, expect, it } from 'vitest';

import { canvasShapeOf, layoutLinks } from './linkLayout';
import { linkPath } from './linkPath';
import { centreLines, labelObstacles, labelSize, labelSpots, placeLabels, sceneOf, type Rect } from './linkLabels';
import { measurePath, pointAtLength } from './pathMeasure';
import { chipObstacles, layoutPortLabels, nameBlockHeight, ranksByStart, shortPortLabel } from './portLabels';
import { SAMPLES } from './samples';
import type { DeviceNodeData, LinkData } from '../types/domain';
import type { TopoNode } from '../state/store';

const meet = (a: Rect, b: Rect) => a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b;

function drawn(doc: ReturnType<(typeof SAMPLES)[number]['build']>) {
  const { nodes, edges } = doc.pages[0]!;
  const shapeOf = canvasShapeOf('glyph');
  const layout = layoutLinks(nodes as never, edges as never, { shapeOf });
  const nameH = (n: { data: unknown }) => nameBlockHeight(n.data as DeviceNodeData);
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const spots = labelSpots(edges, layout, (id, lay) => (shapeOf(byId.get(id)!).round ? lay.sBottom + nameH(byId.get(id)!) : null));
  const scene = sceneOf(nodes as never, edges, layout, shapeOf as never, nameH);
  const shifts = placeLabels(spots, scene);
  const labels = spots.map((s) => {
    const by = shifts.get(s.id) ?? { dx: 0, dy: 0 };
    const x = s.x + by.dx;
    const y = s.y + by.dy;
    return { id: s.id, x, y, l: x - s.w / 2, r: x + s.w / 2, t: y - s.h / 2, b: y + s.h / 2 };
  });
  const pathOf = (id: string) => {
    const e = edges.find((x) => x.id === id)!;
    const d = e.data as LinkData;
    return linkPath(d.pathType, layout.get(id)!, d.waypoints ?? [], d.curvature).path;
  };
  const ranks = ranksByStart(edges.map((e) => ({ id: e.id, path: pathOf(e.id) })));
  const block = (id: string, bottom: number) => (shapeOf(byId.get(id)!).round ? bottom + nameH(byId.get(id)!) : null);
  const ports = layoutPortLabels(
    edges.map((e) => {
      const d = e.data as LinkData;
      const lay = layout.get(e.id)!;
      return {
        id: e.id,
        path: pathOf(e.id),
        rank: ranks.get(e.id) ?? 0,
        centreW: d.label ? labelSize(centreLines(d)).w + 4 : 0,
        source: { text: shortPortLabel(d.sourcePortLabel ?? ''), nameBottom: block(e.source, lay.sBottom) },
        target: { text: shortPortLabel(d.targetPortLabel ?? ''), nameBottom: block(e.target, lay.tBottom) },
      } as never;
    }),
    [
      ...chipObstacles((nodes as TopoNode[]).map((n) => {
        const b = shapeOf(n as never);
        const d = n.data as DeviceNodeData;
        return { ...b, zone: false, ...(b.round ? { nameH: nameH(n), label: d.label } : {}) };
      })),
      ...labelObstacles(spots, shifts),
    ],
  );
  const text = (id: string) => (edges.find((e) => e.id === id)!.data as LinkData).label ?? '';
  return { scene, labels, ports, pathOf, text };
}

describe('the bundled samples', () => {
  for (const sample of SAMPLES) {
    it(`${sample.name}: every label is clear of the devices and their addresses`, () => {
      const page = drawn(sample.build());
      const on: string[] = [];
      for (const l of page.labels) for (const b of page.scene.boxes) if (meet(l, b)) on.push(page.text(l.id));
      expect(on).toEqual([]);
    });

    it(`${sample.name}: every label is on its own link or right beside it`, () => {
      const page = drawn(sample.build());
      for (const l of page.labels) {
        const m = measurePath(page.pathOf(l.id));
        let least = Infinity;
        for (let at = 0; at <= m.total; at += 2) {
          const p = pointAtLength(m, at)!;
          least = Math.min(least, Math.hypot(Math.max(l.l - p.x, 0, p.x - l.r), Math.max(l.t - p.y, 0, p.y - l.b)));
        }
        expect(least, page.text(l.id)).toBeLessThan(12);
      }
    });

    it(`${sample.name}: every port's name has room`, () => {
      const page = drawn(sample.build());
      expect([...page.ports].filter(([, p]) => p.hidden).map(([k]) => page.text(k.slice(0, -2)))).toEqual([]);
    });
  }
});
