import { describe, expect, it } from 'vitest';

import { drawioFile } from './drawio';
import type { TopoEdge, TopoNode } from '../state/store';

const device = (id: string, x: number, deviceType: string, label: string, address?: string): TopoNode =>
  ({
    id, type: 'device', position: { x, y: 100 }, width: 76, height: 76,
    data: { label, deviceType, tags: [], addresses: address ? [{ id: 'a', label: 'Mgmt', address, isPrimary: true }] : [], locked: false, maintenance: false },
  }) as unknown as TopoNode;

const link = (id: string, source: string, target: string, over: Record<string, unknown> = {}): TopoEdge =>
  ({ id, source, target, data: { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi1/0/1', label: '', colorMode: 'fixed', color: '#0070c0', ...over } }) as unknown as TopoEdge;

const parse = (xml: string) => new DOMParserish(xml);

/** Enough of an XML reader for the assertions, without a DOM. */
class DOMParserish {
  constructor(private xml: string) {}
  all(tag: string) {
    return [...this.xml.matchAll(new RegExp(`<${tag}\\b([^>]*?)/?>`, 'g'))].map((m) => Object.fromEntries([...m[1]!.matchAll(/(\w+)="([^"]*)"/g)].map((a) => [a[1], a[2]])));
  }
}

describe('draw.io export', () => {
  const file = drawioFile(
    [
      { name: 'Core & edge', nodes: [device('n1', 0, 'router', 'EDGE-RTR1', '192.0.2.1'), device('n2', 300, 'l3-switch', 'CORE-SW1')], edges: [link('e1', 'n1', 'n2', { waypoints: [{ x: 40, y: 20 }, { x: 340, y: 20 }] })] },
      { name: 'Branch', nodes: [device('n1', 0, 'rectangle', 'Room <1>')], edges: [link('e2', 'n1', 'ghost')] },
    ],
    new Date(0),
  );
  const doc = parse(file);

  // A link has two ports and a label, and each was written only where
  // the other was not: with both ports named the label was left out, with
  // one port and a label the port was, and a link with one port and no
  // label was written with nothing on it at all.
  it('writes a label beside the ports, and a port that stands alone', () => {
    const n1 = device('n1', 0, 'router', 'A');
    const n2 = device('n2', 300, 'access-switch', 'B');
    const xml = drawioFile([{ name: 'P', nodes: [n1, n2], edges: [
      link('e1', 'n1', 'n2', { label: 'Trunk VLAN 10,20,30' }),
      link('e2', 'n1', 'n2', { targetPortLabel: '', label: '' }),
      link('e3', 'n1', 'n2', { targetPortLabel: '', label: 'PoE' }),
    ] }]);
    const cells = parse(xml).all('mxCell');
    const on = (edge: string) => cells.filter((c) => c.id === edge || c.parent === edge).map((c) => c.value ?? '');
    expect(on('e1')).toEqual(expect.arrayContaining(['Gi0/1 &lt;&gt; Gi1/0/1', 'Trunk VLAN 10,20,30']));
    expect(on('e2')).toContain('Gi0/1');
    expect(on('e3')).toEqual(expect.arrayContaining(['PoE', 'Gi0/1']));
    // What is written beside a line is a label of that line, as draw.io keeps one.
    const beside = cells.filter((c) => ['e1', 'e2', 'e3'].includes(c.parent ?? ''));
    expect(beside.length).toBe(3);
    expect(beside.every((c) => (c.style ?? '').startsWith('edgeLabel'))).toBe(true);
    expect(new Set(cells.map((c) => c.id)).size).toBe(cells.length);
  });

  it('writes one diagram per page, named, with ids unique across the file', () => {
    expect(file.startsWith('<?xml')).toBe(true);
    expect(doc.all('diagram').map((d) => d.name)).toEqual(['Core &amp; edge', 'Branch']);
    const ids = doc.all('mxCell').map((c) => c.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('draws devices as draw.io network stencils with the address under the name', () => {
    const cells = doc.all('mxCell');
    const rtr = cells.find((c) => c.value?.startsWith('EDGE-RTR1'))!;
    expect(rtr.value).toBe('EDGE-RTR1&#10;192.0.2.1');
    expect(rtr.style).toContain('shape=mxgraph.networks.router;');
    expect(cells.find((c) => c.value === 'CORE-SW1')!.style).toContain('shape=mxgraph.networks.switch;');
    expect(cells.find((c) => c.value === 'Room &lt;1&gt;')!.style).toMatch(/^rounded=0;/);
    // The kind itself too: draw.io has one switch for all of them.
    expect(rtr.style).toContain('corelensType=router;');
    expect(cells.find((c) => c.value === 'Room &lt;1&gt;')!.style).toContain('corelensType=');
  });

  it('glues links to both ends, keeps bends and colour, and names the ports as a pair', () => {
    const edges = doc.all('mxCell').filter((c) => c.edge === '1');
    expect(edges).toHaveLength(1);
    expect(edges[0]).toMatchObject({ value: 'Gi0/1 &lt;&gt; Gi1/0/1' });
    expect(edges[0]!.style).toContain('strokeColor=#0070c0;');
    expect(edges[0]!.style).toContain('corelensPorts=1;');
    expect(file).toContain('<Array as="points"><mxPoint x="40" y="20"/><mxPoint x="340" y="20"/></Array>');
  });
});

describe('a styled name in draw.io', () => {
  it('carries its face with its size and weight', () => {
    const styled = device('n1', 0, 'router', 'EDGE-RTR1');
    (styled.data as { labelStyle?: unknown }).labelStyle = { font: 'serif', size: 20, bold: true };
    const xml = drawioFile([{ name: 'P', nodes: [styled], edges: [] }], new Date(0));
    const cell = parse(xml).all('mxCell').find((c) => c.value === 'EDGE-RTR1')!;
    expect(cell.style).toContain('fontFamily=Times New Roman;');
    expect(cell.style).toContain('fontSize=20;');
  });
});

describe('a note in draw.io', () => {
  const noteOf = (data: Record<string, unknown>) =>
    ({ id: 'm', type: 'note', position: { x: 0, y: 0 }, width: 200, height: 80, data: { title: 'Window', body: '', variant: 'plain', fontSize: 13, locked: false, ...data } }) as unknown as TopoNode;
  const styleOf = (n: TopoNode) => parse(drawioFile([{ name: 'P', nodes: [n], edges: [] }], new Date(0))).all('mxCell').find((c) => c.value === 'Window')!.style!;

  it('carries its face, size and colour, plain or sticky', () => {
    for (const variant of ['plain', 'sticky']) {
      const style = styleOf(noteOf({ variant, font: 'serif', fontSize: 20, textColor: '#112233' }));
      expect(style).toContain('fontFamily=Times New Roman;');
      expect(style).toContain('fontSize=20;');
      expect(style).toContain('fontColor=#112233;');
    }
  });

  it('leaves a note at the size every note is made at to draw.io’s default', () => {
    expect(styleOf(noteOf({}))).not.toMatch(/font(Size|Family|Color)=/);
  });
});

describe('a styled link label in draw.io', () => {
  const ends = [device('n1', 0, 'router', 'A'), device('n2', 300, 'router', 'B')];
  const cells = (e: TopoEdge) => parse(drawioFile([{ name: 'P', nodes: ends, edges: [e] }], new Date(0))).all('mxCell');
  const styles = { labelStyle: { font: 'serif', size: 14, color: '#112233' }, portLabelStyle: { font: 'mono', bold: true } };

  it('writes the ports in their face and the label beside them in its own', () => {
    const all = cells(link('e', 'n1', 'n2', { label: 'Trunk', ...styles }));
    const line = all.find((c) => c.edge === '1')!;
    expect(line.style).toContain('fontFamily=Consolas;');
    expect(line.style).toContain('fontStyle=1;');
    const label = all.find((c) => c.value === 'Trunk')!;
    expect(label.style).toContain('fontFamily=Times New Roman;');
    expect(label.style).toContain('fontSize=14;');
    expect(label.style).toContain('fontColor=#112233;');
  });

  it('writes a label on the line in its face, and a port standing alone in the ports’ face', () => {
    const all = cells(link('e', 'n1', 'n2', { label: 'Trunk', targetPortLabel: '', ...styles }));
    expect(all.find((c) => c.edge === '1')!.style).toContain('fontFamily=Times New Roman;');
    expect(all.find((c) => c.value === 'Gi0/1')!.style).toContain('fontFamily=Consolas;');
  });

  it('writes nothing of a style a link does not have', () => {
    for (const c of cells(link('e', 'n1', 'n2', { label: 'Trunk' }))) expect(c.style ?? '').not.toMatch(/font(Size|Family|Color|Style)=/);
  });
});
