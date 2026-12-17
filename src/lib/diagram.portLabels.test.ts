import { describe, expect, it } from 'vitest';

import { linkGeometry, renderDiagramSvg, textWidth } from './diagram';
import { measurePath, pointAtLength } from './pathMeasure';
import { CHIP_H, chipWidthOf } from './portLabels';
import type { TopoEdge, TopoNode } from '../state/store';
import type { HealthStatus, ProjectMeta } from '../types/domain';

const meta: ProjectMeta = {
  id: 'p1', name: 'Ports', customer: '', site: '', ticket: '',
  engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false,
};

function device(id: string, x: number, y: number): TopoNode {
  return {
    id, type: 'device', position: { x, y }, width: 176, height: 96,
    data: { label: `Switch ${id}`, deviceType: 'access-switch', tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
  } as TopoNode;
}

const link = (id: string, sourceHandle: string, targetHandle: string, s: string, t: string): TopoEdge => ({
  id, source: 'n1', target: 'n2', sourceHandle, targetHandle,
  data: {
    sourcePortLabel: s, targetPortLabel: t, label: '',
    pathType: 'smoothstep', direction: 'none', width: 2, color: '#2fbf6b',
    enabled: true, maintenance: false, healthRule: { type: 'manual' },
  },
}) as TopoEdge;

/** The nearest a box comes to a path, and how far along it that is. */
function nearest(d: string, c: { x: number; y: number; w: number; h: number }): { gap: number; at: number } {
  const m = measurePath(d);
  let gap = Infinity;
  let at = 0;
  for (let l = 0; l <= m.total; l += 1) {
    const p = pointAtLength(m, l)!;
    const g = Math.hypot(Math.max(0, Math.abs(p.x - c.x) - c.w / 2), Math.max(0, Math.abs(p.y - c.y) - c.h / 2));
    if (g < gap) {
      gap = g;
      at = l / m.total;
    }
  }
  return { gap, at };
}

const overlaps = (a: { x: number; y: number; w: number; h: number }, b: { x: number; y: number; w: number; h: number }) =>
  Math.abs(a.x - b.x) * 2 < a.w + b.w && Math.abs(a.y - b.y) * 2 < a.h + b.h;

describe('port labels in the exported drawing', () => {
  it('sit beside their own link, near their own end, and clear of the device names', () => {
    // A switch above and to the left of another: a short link drops from
    // the first's underside into the second's top with a jog, and a long one
    // is routed by hand out to the left, down past both and back up into
    // the second from below.
    const nodes = [device('n1', 0, 0), device('n2', 260, 150)];
    const long = link('long', 'l', 'b', 'TenGigabitEthernet1/1/4', 'TenGigabitEthernet2/1/4');
    (long.data as { waypoints?: { x: number; y: number }[] }).waypoints = [{ x: -160, y: 27 }, { x: -160, y: 360 }, { x: 348, y: 360 }];
    const edges = [link('short', 'b', 't', 'Gi1/0/1', 'Gi1/0/2'), long];
    const svg = renderDiagramSvg({
      meta, nodes, edges,
      nodeStatus: () => 'healthy' as HealthStatus,
      linkStatus: () => 'healthy' as HealthStatus,
      includeTitleBlock: false, nodeStyle: 'glyph', now: new Date(0),
    });
    const byId = new Map(nodes.map((n) => [n.id, n]));
    // Each glyph's name, under its 46-wide icon: one 12 px bold line.
    const names = nodes.map((n) => {
      const label = (n.data as { label: string }).label;
      const w = textWidth(label, 12, true);
      return { x: n.position.x + 88, y: n.position.y + 4 + 46 + 4 + 8, w, h: 16 };
    });
    for (const e of edges) {
      const g = linkGeometry(e, byId, 'glyph', edges)!;
      for (const [end, text] of [['source', (e.data as { sourcePortLabel: string }).sourcePortLabel], ['target', (e.data as { targetPortLabel: string }).targetPortLabel]] as const) {
        const short = text.replace('TenGigabitEthernet', 'Te');
        // Written in the drawing's own coordinates, its baseline 3 below the middle.
        const m = new RegExp(`<text x="(-?[\\d.]+)" y="(-?[\\d.]+)"[^>]*>${short.replace(/\//g, '\\/')}</text>`).exec(svg);
        expect(m, `${e.id} ${end} is written`).not.toBeNull();
        const box = { x: Number(m![1]), y: Number(m![2]) - 3, w: chipWidthOf(short), h: CHIP_H };
        const n = nearest(g.path, box);
        expect.soft(n.gap, `${e.id} ${end} beside its line`).toBeLessThanOrEqual(7);
        if (end === 'source') expect.soft(n.at, `${e.id} source at its own end`).toBeLessThan(0.5);
        else expect.soft(n.at, `${e.id} target at its own end`).toBeGreaterThan(0.5);
        for (const name of names) expect.soft(overlaps(box, name), `${e.id} ${end} on a device's name`).toBe(false);
      }
    }
  });
});
