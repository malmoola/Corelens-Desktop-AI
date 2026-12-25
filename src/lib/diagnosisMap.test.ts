import { describe, expect, it } from 'vitest';

import { diagnosisMapSvg } from './diagnosisMap';
import type { ProjectPage, TopoEdge, TopoNode } from '../state/store';
import type { ProjectMeta } from '../types/domain';

const meta: ProjectMeta = { id: 'p1', name: 'Example project', description: '', createdAt: 0, updatedAt: 0, archived: false } as ProjectMeta;

const device = (id: string, label: string, x: number, over: Record<string, unknown> = {}): TopoNode =>
  ({
    id, type: 'device', position: { x, y: 0 }, width: 176, height: 96,
    data: { label, deviceType: 'access-switch', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...over },
  }) as TopoNode;
const link = (id: string, source: string, target: string, sp: string, tp: string): TopoEdge =>
  ({ id, source, target, data: { sourcePortLabel: sp, targetPortLabel: tp, label: '', pathType: 'straight', width: 2, enabled: true, maintenance: false, healthRule: { type: 'manual', manualStatus: 'healthy' } } }) as TopoEdge;
const page = (id: string, name: string, nodes: TopoNode[], edges: TopoEdge[] = []): ProjectPage =>
  ({ id, name, nodes, edges, canvas: { gridEnabled: true, snapEnabled: true, minimap: true } }) as ProjectPage;

const ART = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const doc = {
  activePageId: 'p-other',
  pages: [
    page('p-other', 'Elsewhere', [device('x', 'UNRELATED', 0)]),
    page('p-map', 'Core', [device('n1', 'SW1', 0, { imageDataUrl: ART }), device('n2', 'SW2', 400)], [link('e1', 'n1', 'n2', 'Gi0/1', 'Gi1/0/1')]),
  ],
};
const check = (what: string, ok: boolean) => ({ what, ok, detail: what });
const report = {
  id: 'd7', startedMs: Date.UTC(2026, 10, 30, 9, 0, 0),
  findings: [], causes: [], devices: [], notChecked: [], tables: {},
  path: {
    src: 'SW1', dst: 'SW2', probe: [], note: '', firstBreak: 1,
    hops: [
      { device: 'SW1', inPort: '', outPort: 'Gi0/1', checks: [check('up', true)] },
      { device: 'SW2', inPort: 'Gi1/0/1', outPort: '', checks: [check('route', false)] },
    ],
  },
} as never;

describe('the map page of a diagnosis', () => {
  it('is drawn from the document on the page that holds the report, whatever page is open', () => {
    const svg = diagnosisMapSvg(doc as never, meta, report, { now: new Date(0) })!;
    // The other pages of the file write each time as `2026-11-30 09:00 UTC`.
    expect(svg).toContain('Example project — diagnosis of 2026-11-30 09:00 UTC on Core');
    expect(svg).toContain('Exported 1970-01-01 00:00:00 UTC');
    expect(svg).toContain('SW1');
    expect(svg).toContain('SW2');
    expect(svg).not.toContain('UNRELATED');
    expect(svg).toContain('<g class="cv-diag" data-run="d7" data-kind="path"');
    expect(svg).toMatch(/data-node="n2" data-state="break"/);
    // A4 landscape, on the light sheet.
    expect(svg).toMatch(/width="842" height="595"/);
  });

  it('carries imported artwork unless vendor-safe is on', () => {
    expect(diagnosisMapSvg(doc as never, meta, report)!).toContain(ART);
    expect(diagnosisMapSvg(doc as never, meta, report, { vendorSafe: true })!).not.toContain(ART);
  });

  it('is null where none of the devices is drawn', () => {
    const none = { activePageId: 'p-other', pages: [doc.pages[0]!] };
    expect(diagnosisMapSvg(none as never, meta, report)).toBeNull();
  });

  it('changes nothing in the document', () => {
    const before = JSON.stringify(doc);
    diagnosisMapSvg(doc as never, meta, report, { vendorSafe: true });
    expect(JSON.stringify(doc)).toBe(before);
  });
});
