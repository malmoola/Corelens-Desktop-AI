import { describe, expect, it } from 'vitest';

import { hubLayout } from './hubLayout';
import { arrangePage } from './layoutScope';
import { tierLayout } from './tierLayout';
import type { TopoEdge, TopoNode } from '../state/store';

const node = (id: string, label: string, deviceType: string, pair?: string) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, data: { label, deviceType, tags: [], addresses: [], ...(pair ? { stackPair: pair } : {}) } }) as unknown as TopoNode;
const cable = (source: string, target: string) => ({ id: `${source}-${target}`, source, target, data: { pathType: 'bezier' } }) as unknown as TopoEdge;

/** Two providers, each on one of two cores, and what hangs off both cores. */
const campus = (first: string) => ({
  nodes: [
    node('isp-1', '203.0.113.1', 'cloud'), node('isp-2', '203.0.113.5', 'cloud'),
    node('core-1', first, 'core-switch', 'core'), node('core-2', 'CORE-2', 'core-switch', 'core'),
    node('dist-1', 'DIST-1', 'distribution-switch', 'dist'), node('dist-2', 'DIST-2', 'distribution-switch', 'dist'),
    node('acc-1', 'ACC-1', 'access-switch'), node('acc-2', 'ACC-2', 'access-switch'),
  ],
  edges: [
    cable('isp-1', 'core-1'), cable('isp-2', 'core-2'), cable('core-1', 'core-2'), cable('dist-1', 'dist-2'),
    ...['core-1', 'core-2'].flatMap((c) => [cable(c, 'dist-1'), cable(c, 'dist-2')]),
    ...['dist-1', 'dist-2'].flatMap((d) => [cable(d, 'acc-1'), cable(d, 'acc-2')]),
  ],
});

describe('two devices each cabled to one of a pair', () => {
  for (const [name, engine] of [['Arrange by layer', tierLayout], ['Hub and spoke', hubLayout]] as const) {
    it.each(['CORE-1', 'Harbour main core switch, comms room A'])(`${name} stands them on the side of the one each is cabled to, whatever that is called: %s`, (first) => {
      const { nodes, edges } = campus(first);
      const { placed } = arrangePage(nodes, edges, engine);
      const x = (id: string) => placed.get(id)!.x;
      expect(Math.sign(x('isp-1') - x('isp-2'))).toBe(Math.sign(x('core-1') - x('core-2')));
    });
  }
});
