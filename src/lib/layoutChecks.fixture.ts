/**
 * A layout run over one of the invented topologies and measured, for the
 * tests of the layouts: the page before, the page after, and the counts
 * the rules are written in.
 */
import type { LayoutFixture } from './layoutFixtures';
import type { LayoutResult, LayoutScope } from './layoutPieces';
import { layoutReport, type RuleReport } from './layoutRules';
import { fitFor } from './farView';
import { arrangePage, layoutLinks, type ArrangeOptions, type Arranged } from './layoutScope';
import { linesDrawn } from './linesDrawn';
import { linksOver } from './linksThrough';
import { effectivePage, pageForContent } from './pageRect';
import type { TopoEdge, TopoNode } from '../state/store';

export type Engine = (scope: LayoutScope) => LayoutResult;

export interface Measured {
  done: Arranged;
  /** The page as the layout left it, each moved device signed. */
  after: TopoNode[];
  report: RuleReport;
}

/** The page with what a layout answered put on it, as the store puts it. */
export function applied(nodes: TopoNode[], done: Arranged): TopoNode[] {
  return nodes.map((n) => {
    const to = done.moved.get(n.id);
    if (to) return { ...n, position: to, data: { ...n.data, placedBy: 'layout' } } as TopoNode;
    const f = done.frames.get(n.id);
    return f ? ({ ...n, position: { x: f.x, y: f.y }, width: f.width, height: f.height } as TopoNode) : n;
  });
}

export function measured(fixture: LayoutFixture, engine: Engine, options: ArrangeOptions = {}): Measured {
  const nodes = fixture.nodes as TopoNode[];
  const edges = fixture.edges as TopoEdge[];
  const done = arrangePage(nodes, edges, engine, options);
  const at = (id: string) => done.placed.get(id) ?? nodes.find((n) => n.id === id)!.position;
  const report = layoutReport({
    devices: done.devices.map((d) => ({ id: d.id, x: at(d.id).x, y: at(d.id).y, foot: d.foot })),
    links: edges,
    unitOf: done.result.unitOf,
    owner: done.result.owner,
    blockOf: done.result.blockOf,
    pairs: fixture.facts.pairs,
    level: fixture.facts.level,
    before: new Map(nodes.map((n) => [n.id, n.position])),
    fixed: fixture.facts.locked,
  });
  return { done, after: applied(nodes, done), report };
}

/** The canvas of a window of 1440 by 900 with both side panels open. */
const CANVAS = { width: 836, height: 750 };

/** How large Fit shows a page in a window of 1440 by 900, in per cent: what
 *  the Fit button does, sheet, margin and all. */
export function fittedAt(nodes: readonly TopoNode[], canvas = CANVAS): number {
  const sheet = effectivePage(pageForContent([...nodes]), [...nodes]);
  return fitFor({ x: sheet.x, y: sheet.y, width: sheet.w, height: sheet.h }, canvas.width, canvas.height, 0.08, 2, 0.01).zoom * 100;
}

/** The links that run through a device not one of their ends where the
 *  canvas draws them: through its symbol, and only behind its name. */
export function overAsDrawn(page: { nodes: unknown; edges: unknown }, done: Arranged): { symbols: string[]; names: string[] } {
  const devices = done.devices.map((d) => ({ id: d.id, ...(done.placed.get(d.id) ?? { x: d.x, y: d.y }), foot: d.foot }));
  const links = layoutLinks(page.nodes as TopoNode[], page.edges as TopoEdge[]);
  const symbols: string[] = [];
  const names: string[] = [];
  linksOver(devices, links, linesDrawn(devices, links, 'glyph'), (a, b, by, symbol) => (symbol ? symbols : names).push(`${a}-${b} over ${by}`));
  return { symbols, names };
}

/** Which section each device stands in, by where its middle is. */
export function sectionsOf(nodes: readonly TopoNode[]): Map<string, string> {
  const zones = nodes.filter((n) => (n.data as { deviceType?: string }).deviceType === 'zone');
  const out = new Map<string, string>();
  for (const n of nodes) {
    if (zones.includes(n)) continue;
    const cx = n.position.x + (n.width ?? 76) / 2;
    const cy = n.position.y + (n.height ?? 76) / 2;
    const held = zones.filter((z) => cx >= z.position.x && cx <= z.position.x + (z.width ?? 320) && cy >= z.position.y && cy <= z.position.y + (z.height ?? 220));
    out.set(n.id, held.map((z) => z.id).sort().join('|'));
  }
  return out;
}
