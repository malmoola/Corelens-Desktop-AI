import { describe, expect, it } from 'vitest';

import type { LinkCsvRow } from './csv';
import { idsByName, linkEndsByName, linkFromRow, linksImportedSaid, matchLinkRows } from './linkImport';
import { canvasShapeOf, layoutLinks } from './linkLayout';
import type { TopoEdge, TopoNode } from '../state/store';

const row = (source: string, target: string): LinkCsvRow => ({ source, target, sourcePort: '', targetPort: '', label: '', healthRule: 'both-endpoints' });
const drawn = idsByName([{ id: 'n1', label: 'CORE-1' }, { id: 'n2', label: 'Acc-1' }, { id: 'n3', label: ' ACC-2 ' }]);

describe('a file of links matched to what is drawn', () => {
  it('adds a row whose two ends are on the page, whatever the capitals and the spaces', () => {
    const got = matchLinkRows([row('core-1', 'ACC-1'), row(' Core-1 ', 'acc-2')], drawn);
    expect(got.matched.map((m) => [m.source, m.target])).toEqual([['n1', 'n2'], ['n1', 'n3']]);
    expect(got).toMatchObject({ skipped: 0, missing: [] });
  });

  it('accounts for every row: added and left out come to the rows read', () => {
    // Many rows to few missing names, as a file of uplinks to one absent core is.
    const rows = [
      row('CORE-1', 'ACC-1'),
      ...Array.from({ length: 16 }, (_, i) => row(`EDGE-${i % 4}`, 'CORE-1')),
      ...Array.from({ length: 5 }, () => row('ACC-1', 'DIST-9')),
    ];
    const got = matchLinkRows(rows, drawn);
    expect(got.matched).toHaveLength(1);
    expect(got.skipped).toBe(21);
    expect(got.matched.length + got.skipped).toBe(rows.length);
    // Each name once, in the order met.
    expect(got.missing).toEqual(['EDGE-0', 'EDGE-1', 'EDGE-2', 'EDGE-3', 'DIST-9']);
  });

  it('names both ends of a row when neither is drawn', () => {
    expect(matchLinkRows([row('X-1', 'Y-1')], drawn)).toMatchObject({ skipped: 1, missing: ['X-1', 'Y-1'] });
  });

  it('on a page with none of the devices, leaves out every row and says how many', () => {
    const rows = Array.from({ length: 654 }, (_, i) => row(`SW-${i % 638}`, `SW-${(i + 1) % 638}`));
    const got = matchLinkRows(rows, new Map());
    expect(got.matched).toHaveLength(0);
    expect(got.skipped).toBe(654);
    expect(got.missing).toHaveLength(638);
    const said = linksImportedSaid(got.matched.length, got);
    expect(said).toBe('Added 0 links. 654 rows left out: no device on the diagram is called "SW-0", "SW-1", "SW-2" or one of 635 other names.');
  });

  it('says only what was added when nothing was left out, and counts one of each as one', () => {
    expect(linksImportedSaid(2, { skipped: 0, missing: [] })).toBe('Added 2 links.');
    expect(linksImportedSaid(1, { skipped: 1, missing: ['DIST-9'] })).toBe('Added 1 link. 1 row left out: no device on the diagram is called "DIST-9".');
    expect(linksImportedSaid(0, { skipped: 4, missing: ['A', 'B', 'C', 'D'] })).toBe('Added 0 links. 4 rows left out: no device on the diagram is called "A", "B", "C" or 1 other name.');
  });

  // What "Devices and links as CSV" writes is read back here: it lists a
  // cloud, a box and a section as rows, and the links drawn to them.
  const drawnAs = (id: string, label: string, deviceType: string) => ({ id, type: 'device', data: { label, deviceType } });

  it('ends a link on a shape drawn about the diagram, as the export of the page writes it', () => {
    const page = [drawnAs('r1', 'EDGE-R1', 'router'), drawnAs('c1', 'Internet', 'cloud'), drawnAs('b1', 'Patch panel', 'rectangle'), { id: 'n1', type: 'note', data: { text: 'Internet' } }];
    const got = matchLinkRows([row('EDGE-R1', 'Internet'), row('patch panel', 'EDGE-R1')], linkEndsByName(page));
    expect(got.matched.map((m) => [m.source, m.target])).toEqual([['r1', 'c1'], ['b1', 'r1']]);
    expect(got).toMatchObject({ skipped: 0, missing: [] });
  });

  it('of a device and a shape or a section of one name, ends the link on the device, wherever each is in the page', () => {
    // A site's frame is named for the site, and so may a device in it be.
    for (const page of [
      [drawnAs('z1', 'North hall', 'zone'), drawnAs('d1', 'North hall', 'access-switch'), drawnAs('d2', 'CORE-1', 'core-switch')],
      [drawnAs('d1', 'North hall', 'access-switch'), drawnAs('d2', 'CORE-1', 'core-switch'), drawnAs('z1', 'North hall', 'zone')],
    ]) {
      expect(matchLinkRows([row('CORE-1', 'north hall')], linkEndsByName(page)).matched.map((m) => m.target)).toEqual(['d1']);
    }
    // A box before the frame round it; a frame when nothing else has the name.
    const boxed = [drawnAs('b1', 'DMZ', 'rectangle'), drawnAs('z1', 'DMZ', 'zone'), drawnAs('z2', 'Lab', 'zone'), drawnAs('d2', 'CORE-1', 'core-switch')];
    expect(matchLinkRows([row('CORE-1', 'DMZ'), row('CORE-1', 'Lab')], linkEndsByName(boxed)).matched.map((m) => m.target)).toEqual(['b1', 'z2']);
  });

  // A sheet of links names the access switch first and the distribution
  // switch above it second.
  const at = (id: string, x: number, y: number) =>
    ({ id, type: 'device', position: { x, y }, width: 76, height: 76, data: { label: id, deviceType: 'access-switch', tags: [], addresses: [] } }) as unknown as TopoNode;
  const drawnSides = (e: TopoEdge, nodes: TopoNode[]) => {
    const l = layoutLinks(nodes, [e], { shapeOf: canvasShapeOf('glyph') }).get(e.id)!;
    return [l.s.side, l.t.side].join('');
  };

  it('makes a link by the sides that face each other, and one kept to its sides stays there', () => {
    const access = at('acc', 400, 900);
    for (const [other, sides] of [[at('up', 400, 100), 'tb'], [at('down', 400, 1700), 'bt'], [at('right', 1400, 900), 'rl'], [at('left', 0, 900), 'lr']] as const) {
      const e = linkFromRow(row('acc', other.id), access, other, 'e1');
      expect(`${e.sourceHandle}${e.targetHandle}`).toBe(sides);
      expect(drawnSides(e, [access, other])).toBe(sides);
      expect(drawnSides({ ...e, data: { ...e.data, pinnedSides: true } } as TopoEdge, [access, other])).toBe(sides);
    }
  });
});
