/**
 * Whatever draws a page stores each device at its own size.
 *
 * A page is drawn as symbols unless it says otherwise, and a device's
 * symbol is a square. One stored at a card's footprint is drawn stretched
 * until the project is next opened, when it is read into its square: the
 * page then looks different from the one that was saved. Reading a page a
 * builder has just made must find nothing to bring up to date.
 */
import { describe, expect, it } from 'vitest';

import { buildApplicationPage, type Application } from './appPath';
import { migrateDocument } from './migrate';
import { tracePath, type PathDevice } from './pathTrace';
import { SAMPLES } from './samples';
import { TEMPLATES } from './templates';
import type { TopoNode } from '../state/store';

const wide = (nodes: TopoNode[]) => nodes.filter((n) => n.type === 'device' && Math.abs((n.width ?? 0) - (n.height ?? 0)) > 12).map((n) => `${String((n.data as { label?: string }).label)} ${n.width}x${n.height} (${String((n.data as { deviceType?: string }).deviceType)})`);

describe('a page as it is first made', () => {
  for (const sample of SAMPLES) {
    it(`${sample.name}: reading it brings nothing up to date`, () => {
      expect(migrateDocument(sample.build()).changed).toBe(0);
    });
  }

  for (const template of TEMPLATES) {
    it(`the template ${template.name}: reading it brings nothing up to date`, () => {
      expect(migrateDocument(template.build()).changed).toBe(0);
    });
  }

  it('the page a path is drawn on: every device is a square', () => {
    // Edge, firewall and a server behind it. Invented names and addresses.
    const fw: PathDevice = {
      hostname: 'FW-EXAMPLE',
      addresses: [{ ip: '203.0.113.1' }],
      routes: [{ family: 4, protocol: 'static', prefix: '10.20.0.0/16', nextHops: ['10.20.0.11'], interface: 'Gi0/1' }],
      neighbours: [{ localInterface: 'Gi0/1', name: 'WEB-EXAMPLE' }],
    };
    const web: PathDevice = { hostname: 'WEB-EXAMPLE', addresses: [{ ip: '10.20.0.11' }], routes: [] };
    const app: Application = { name: 'Example portal', source: 'FW-EXAMPLE', destination: '10.20.0.11', protocol: 'tcp', port: 443 };
    const page = buildApplicationPage(tracePath({ devices: [fw, web], from: 'FW-EXAMPLE', to: '10.20.0.11', port: 443 }), app);
    expect(page.nodes.length).toBeGreaterThan(1);
    expect(wide(page.nodes)).toEqual([]);
    const doc = { pages: [{ id: 'p1', name: 'Path', nodes: page.nodes, edges: page.edges, canvas: {} }], activePageId: 'p1', probes: [] };
    expect(migrateDocument(doc).changed).toBe(0);
  });
});
