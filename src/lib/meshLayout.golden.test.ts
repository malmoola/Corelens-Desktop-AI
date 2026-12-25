/**
 * The mesh layout gives the positions it gave when this file was written.
 *
 * The golden file beside this test holds, for each of the nine invented
 * topologies, where the mesh put every device from the topology's own start
 * positions. The other layouts were reworked around it; the mesh is held
 * still, to the pixel.
 */
import { afterEach, describe, expect, it } from 'vitest';

import { forceLayout } from './autoLayout';
import { LAYOUT_FIXTURES, type LayoutFixture } from './layoutFixtures';
import { distinctLinks } from './sameLinks';
import { laidOut } from './zones';
import { useStore } from '../state/store';
import GOLDEN from './meshLayout.golden.json';

type Golden = Record<string, Record<string, [number, number]>>;

/** What the page hands the mesh: the devices as they stand, a locked one
 *  held, each cable once. */
function meshInput(f: LayoutFixture) {
  const devices = laidOut(f.nodes as never);
  return {
    nodes: devices.map((n) => ({
      id: n.id,
      x: n.position.x,
      y: n.position.y,
      width: n.width ?? 76,
      height: n.height ?? 76,
      locked: Boolean((n.data as { locked?: boolean }).locked),
    })),
    links: distinctLinks(f.edges).map((e) => ({ source: e.source, target: e.target })),
  };
}

function meshOf(f: LayoutFixture): Record<string, [number, number]> {
  const { nodes, links } = meshInput(f);
  const moved = forceLayout(nodes, links);
  const out: Record<string, [number, number]> = {};
  for (const n of nodes) {
    const at = moved.get(n.id) ?? { x: n.x, y: n.y };
    out[n.id] = [at.x, at.y];
  }
  return out;
}

describe('the mesh layout, as it was', () => {
  for (const make of LAYOUT_FIXTURES) {
    const f = make();
    it(`${f.title}: every device where the mesh put it before`, () => {
      const golden = (GOLDEN as unknown as Golden)[f.key];
      expect(golden, 'no golden positions for this topology').toBeDefined();
      expect(meshOf(f)).toEqual(golden);
    });
  }
});

describe('the mesh layout through the page', () => {
  const load = (f: LayoutFixture) =>
    useStore.setState((st) => ({
      doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: f.nodes as never, edges: f.edges as never, canvas: { ...p.canvas, arranged: undefined } } : p)) },
      past: [],
      future: [],
    }));
  afterEach(() =>
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [], edges: [] } : p)) }, past: [], future: [] })),
  );

  for (const key of ['2-campus', '8-locked']) {
    it(`${key}: the page's own press lands on the same positions`, () => {
      const f = LAYOUT_FIXTURES.map((make) => make()).find((x) => x.key === key)!;
      // Without the section on it: with one, its devices are kept in it and
      // the others out (`layoutSections.test.ts`), which the mesh by itself
      // did not do.
      load({ ...f, nodes: f.nodes.filter((n) => (n.data.deviceType as string) !== 'zone') });
      useStore.getState().autoLayout('force');
      const golden = (GOLDEN as unknown as Golden)[key]!;
      const now: Record<string, [number, number]> = {};
      for (const n of useStore.getState().doc.pages[0]!.nodes) if (golden[n.id]) now[n.id] = [n.position.x, n.position.y];
      expect(now).toEqual(golden);
    });
  }
});
