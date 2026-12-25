import { describe, expect, it } from 'vitest';
import { migrateDocument, pagesAsRead } from './migrate';

const legacyDoc = (nodes: unknown[]) => ({ nodes, edges: [], probes: [], canvas: {} });
/** A document already in the post-LT-094 shape, so a test can isolate
 *  glyph-squaring's `changed` count from the page-wrap's own. */
const pagedDoc = (nodes: unknown[]) => ({
  pages: [{ id: 'p1', name: 'Page 1', nodes, edges: [], canvas: {} }],
  activePageId: 'p1',
  probes: [],
});
const node = (over: Record<string, unknown>) => ({
  id: 'n', type: 'device', position: { x: 100, y: 100 }, width: 168, height: 92,
  data: { label: 'Dev', deviceType: 'router', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true },
  ...over,
}) as never;

describe('migrateDocument — page wrapping', () => {
  it('wraps a pre-pages document into one page named "Page 1"', () => {
    const { doc, changed, reshaped } = migrateDocument(legacyDoc([node({})]));
    expect(doc.pages).toHaveLength(1);
    expect(doc.pages[0]!.name).toBe('Page 1');
    expect(doc.pages[0]!.id).toBe(doc.activePageId);
    expect(changed).toBeGreaterThan(0);
    // One for the wrapping; the symbol squared on it is not a new shape.
    expect(reshaped).toBe(1);
  });

  it('carries nodes, edges and canvas settings onto the new page unchanged', () => {
    const raw = {
      nodes: [node({ width: 76, height: 76 })],
      edges: [{ id: 'e', source: 'n', target: 'n' }],
      probes: [],
      canvas: { gridEnabled: false, snapEnabled: true, minimap: true, nodeStyle: 'card' as const },
    };
    const { doc } = migrateDocument(raw);
    expect(doc.pages[0]!.nodes).toHaveLength(1);
    expect(doc.pages[0]!.edges).toHaveLength(1);
    expect(doc.pages[0]!.canvas.gridEnabled).toBe(false);
    expect(doc.pages[0]!.canvas.nodeStyle).toBe('card');
  });

  // Pages once carried a field for the overview box, which was only ever
  // shown or hidden per computer. A file that has it opens as it did.
  it('opens a page that carries the overview field an older version wrote', () => {
    const canvas = { gridEnabled: false, snapEnabled: true, minimap: false, nodeStyle: 'card' as const, foldParallel: true };
    const paged = migrateDocument({ pages: [{ id: 'p1', name: 'Core', nodes: [node({ width: 76, height: 76 })], edges: [], canvas }], activePageId: 'p1', probes: [] }).doc;
    expect(paged.pages).toHaveLength(1);
    expect(paged.pages[0]!.name).toBe('Core');
    expect(paged.pages[0]!.nodes).toHaveLength(1);
    expect(paged.pages[0]!.canvas).toMatchObject({ gridEnabled: false, snapEnabled: true, nodeStyle: 'card', foldParallel: true });
    // And one from before pages, where the field sat on the flat canvas.
    const flat = migrateDocument({ nodes: [], edges: [], probes: [], canvas: { gridEnabled: true, snapEnabled: false, minimap: true } }).doc;
    expect(flat.pages[0]!.canvas).toMatchObject({ gridEnabled: true, snapEnabled: false });
  });

  it('is idempotent on a document that already has pages', () => {
    const once = migrateDocument(legacyDoc([node({ width: 76, height: 76 })])).doc;
    const { doc: twice, changed } = migrateDocument(once);
    expect(twice.pages).toHaveLength(1);
    expect(twice.activePageId).toBe(once.activePageId);
    expect(changed).toBe(0);
  });

  it('falls back to a fresh empty page for a completely empty document', () => {
    const { doc } = migrateDocument({});
    expect(doc.pages).toHaveLength(1);
    expect(doc.pages[0]!.nodes).toEqual([]);
    expect(doc.activePageId).toBe(doc.pages[0]!.id);
  });
});

describe('migrateDocument — keeps what belongs to the whole project', () => {
  it('keeps captured shapes, grid snap and racks on a document that already has pages', () => {
    const shape = { id: 's1', name: 'Captured', path: 'project:s1', svg: '<svg/>' };
    const raw = { ...pagedDoc([]), customShapes: [shape], gridSnap: true, racks: [{ id: 'r1', name: 'R1', units: 42 }] };
    const { doc } = migrateDocument(raw);
    expect(doc.customShapes).toEqual([shape]);
    expect(doc.gridSnap).toBe(true);
    expect(doc.racks).toEqual([{ id: 'r1', name: 'R1', units: 42 }]);
  });

  it('keeps them through the pre-pages wrapping too', () => {
    const { doc } = migrateDocument({ ...legacyDoc([]), gridSnap: true });
    expect(doc.gridSnap).toBe(true);
  });
});

describe('migrateDocument — glyph squaring', () => {
  it('squares an old 168x92 device glyph and keeps its centre', () => {
    // Already paged with the oversized node still on it, so `changed`
    // reflects only the glyph square, not the page-wrap itself (see the
    // page-wrapping describe block above for that).
    const { doc: out, changed } = migrateDocument(pagedDoc([node({})]));
    expect(changed).toBe(1);
    const n = out.pages[0]!.nodes[0]!;
    expect(n.width).toBe(76);
    expect(n.height).toBe(76);
    // Old centre was (184, 146); new top-left keeps it.
    expect(n.position.x + 38).toBeCloseTo(184, 0);
    expect(n.position.y + 38).toBeCloseTo(146, 0);
  });

  it('leaves a shape node alone', () => {
    const doc = pagedDoc([
      node({ data: { label: 'Box', deviceType: 'rectangle', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } }),
    ]);
    expect(migrateDocument(doc).changed).toBe(0);
  });

  it('leaves an already-square glyph alone (idempotent)', () => {
    expect(migrateDocument(pagedDoc([node({ width: 76, height: 76 })])).changed).toBe(0);
    // And running it twice does nothing more.
    const once = migrateDocument(pagedDoc([node({})])).doc;
    expect(migrateDocument(once).changed).toBe(0);
  });
});

describe('migrateDocument, a device placed at a card\'s footprint on a page of symbols', () => {
  // What adding a discovery's devices to a page stores: the 176x96 footprint
  // of a card, on a page drawn as symbols.
  const placed = (id: string, x: number, y: number) =>
    node({ id, position: { x, y }, width: 176, height: 96, data: { label: id, deviceType: 'core-switch', tags: ['discovered'], addresses: [], locked: false, maintenance: false, showDetails: true, placedBy: 'layout' } });

  it('is read as its symbol about the same middle', () => {
    const { doc: out } = migrateDocument(pagedDoc([placed('a', 732, 80)]));
    const n = out.pages[0]!.nodes[0]!;
    expect([n.width, n.height]).toEqual([76, 76]);
    expect(n.position).toEqual({ x: 782, y: 90 });
  });

  it('is still the document its undo history was taken from', () => {
    // Reading a symbol into its square gives the page no other shape: the
    // history kept with the save is read the same way and goes on from it.
    const { changed, reshaped } = migrateDocument(pagedDoc([placed('a', 0, 0), placed('b', 300, 0)]));
    expect(changed).toBe(2);
    expect(reshaped).toBe(0);
  });

  it('reads a step of the kept history the way it reads the document', () => {
    const stored = pagedDoc([placed('a', 732, 80)]);
    const { pages, squared } = pagesAsRead(stored.pages as never);
    expect(squared).toBe(1);
    expect(pages[0]!.nodes[0]).toEqual(migrateDocument(stored).doc.pages[0]!.nodes[0]);
    // And hands back what needed nothing.
    const again = pagesAsRead(pages);
    expect(again.squared).toBe(0);
    expect(again.pages).toBe(pages);
  });
});

describe('migrateDocument, what a window left on a saved document', () => {
  it('reads no selection, no drag and no measured size from it', () => {
    const stored = {
      pages: [{
        id: 'p1', name: 'Page 1', canvas: {},
        nodes: [node({ id: 'a', width: 76, height: 76, selected: true, dragging: false, resizing: false, measured: { width: 76, height: 76 } }), node({ id: 'b', width: 76, height: 76, selected: false })],
        edges: [{ id: 'l', source: 'a', target: 'b', selected: true, data: {} }],
      }],
      activePageId: 'p1',
      probes: [],
    };
    const { doc: out, changed, reshaped } = migrateDocument(stored);
    for (const n of out.pages[0]!.nodes) {
      for (const field of ['selected', 'dragging', 'resizing', 'measured']) expect(field in n, `${n.id} still carries ${field}`).toBe(false);
    }
    expect('selected' in out.pages[0]!.edges[0]!).toBe(false);
    // Nothing of the drawing was brought up to date by it.
    expect(changed).toBe(0);
    expect(reshaped).toBe(0);
  });

  it('hands back the pages of a document that carries none of it', () => {
    const stored = pagedDoc([node({ width: 76, height: 76 })]);
    expect(migrateDocument(stored).doc.pages[0]).toBe(stored.pages[0]);
  });
});

describe('migrateDocument, a page drawn as cards', () => {
  const cardPage = (nodes: unknown[]) => ({
    pages: [{ id: 'p1', name: 'Page 1', nodes, edges: [], canvas: { nodeStyle: 'card' } }],
    activePageId: 'p1',
    probes: [],
  });

  it('leaves a device resized as a card at the size and place it was given', () => {
    // A card is a box and is resized freely, so one wider than it is tall
    // is what the engineer drew, not a symbol from before squaring.
    const { doc: out, changed } = migrateDocument(cardPage([node({ width: 220, height: 110 })]));
    expect(changed).toBe(0);
    const n = out.pages[0]!.nodes[0]!;
    expect(n.width).toBe(220);
    expect(n.height).toBe(110);
    expect(n.position).toEqual({ x: 100, y: 100 });
  });

  it('still squares the same device on a page drawn as symbols beside it', () => {
    const doc = cardPage([node({ width: 220, height: 110 })]);
    doc.pages.push({ id: 'p2', name: 'Page 2', nodes: [node({ id: 'm', width: 220, height: 110 })], edges: [], canvas: { nodeStyle: 'glyph' } });
    const { doc: out, changed } = migrateDocument(doc);
    expect(changed).toBe(1);
    expect(out.pages[0]!.nodes[0]!.width).toBe(220);
    expect(out.pages[1]!.nodes[0]!.width).toBe(76);
    expect(out.pages[1]!.nodes[0]!.height).toBe(76);
  });
});

describe('the address register', () => {
  it('turns held addresses into records with a kind', () => {
    const raw = {
      ...pagedDoc([]),
      ipam: {
        subnets: [{ id: 's1', cidr: '192.0.2.0/24' }],
        reservations: [{ id: 'r1', address: '192.0.2.5', label: 'New firewall', note: 'Held' }],
      },
    };
    const { doc, changed } = migrateDocument(raw);
    expect(changed).toBe(1);
    expect(doc.ipam?.entries).toEqual([
      { id: 'r1', address: '192.0.2.5', label: 'New firewall', note: 'Held', kind: 'reserved' },
    ]);
    expect(doc.ipam?.reservations).toBeUndefined();
    // The subnets it did not touch are still there.
    expect(doc.ipam?.subnets).toHaveLength(1);
  });

  it('leaves a register that has already moved, and one that is empty', () => {
    const already = {
      ...pagedDoc([]),
      ipam: { entries: [{ id: 'e1', address: '192.0.2.5', label: 'Printer', kind: 'in-use' as const }] },
    };
    expect(migrateDocument(already).changed).toBe(0);
    expect(migrateDocument(already).doc.ipam?.entries).toHaveLength(1);
    expect(migrateDocument(pagedDoc([])).doc.ipam).toBeUndefined();
  });
});

describe('migrateDocument — links whose end is a folded box', () => {
  // A link drawn onto a group folded into one box was stored against the
  // box's own id, which no document has. It can never be drawn again and
  // is taken out, with any check that was put on it.
  const doc = () => ({
    pages: [{
      id: 'p1', name: 'Page 1', canvas: {},
      nodes: [node({ id: 'hq', width: 76, height: 76 }), node({ id: 'br', width: 76, height: 76 })],
      edges: [
        { id: 'kept', source: 'hq', target: 'br', data: {} },
        { id: 'to-box', source: 'hq', target: 'collapsed:branch', data: {} },
        { id: 'from-box', source: 'collapsed:branch', target: 'br', data: {} },
      ],
    }],
    activePageId: 'p1',
    probes: [
      { id: 'p-kept', objectId: 'kept', objectKind: 'link' },
      { id: 'p-gone', objectId: 'to-box', objectKind: 'link' },
      { id: 'p-dev', objectId: 'hq', objectKind: 'node' },
    ],
  });

  it('takes them out, and the document is then not the one its history was taken from', () => {
    const { doc: out, changed, reshaped } = migrateDocument(doc());
    expect(out.pages[0]!.edges.map((e) => e.id)).toEqual(['kept']);
    expect(out.probes.map((p) => p.id)).toEqual(['p-kept', 'p-dev']);
    expect(changed).toBeGreaterThan(0);
    expect(reshaped).toBe(2);
  });

  it('changes nothing in a document that has none', () => {
    const clean = doc();
    clean.pages[0]!.edges = clean.pages[0]!.edges.slice(0, 1);
    clean.probes = clean.probes.filter((p) => p.id !== 'p-gone');
    expect(migrateDocument(clean).changed).toBe(0);
  });
});

describe('migrateDocument — link ends saved today', () => {
  it('opens a page of hand-placed, ring, port and pinned ends without rewriting a byte of them', () => {
    const glyph = (id: string, x: number, y: number) =>
      node({ id, position: { x, y }, width: 76, height: 76, data: { label: id, deviceType: 'access-switch', portCount: 4, portNaming: 'Gi1/0/{n}', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } });
    const edges = [
      // A ring anchor outside 0..1 on a glyph.
      { id: 'ring', source: 'a', target: 'b', sourceHandle: 'r', targetHandle: 'l', data: { pathType: 'bezier', sourceAnchor: { x: 1.0789, y: 0.5 }, pinnedSides: true } },
      // A perimeter anchor on a card, and the centre of a box.
      { id: 'card', source: 'box', target: 'b', sourceHandle: 'b', targetHandle: 't', data: { sourceAnchor: { x: 1, y: 0.3 }, targetAnchor: { x: 0.5, y: 0.5 }, pinnedSides: true } },
      // A port end with both a coordinate and a label.
      { id: 'port', source: 'a', target: 'c', sourceHandle: 'b', targetHandle: 't', data: { sourceAnchor: { x: 0.6125, y: 0.7 }, sourcePortLabel: 'Gi1/0/3', pinnedSides: true } },
      // pinnedSides with handle ids.
      { id: 'pinned', source: 'b', target: 'c', sourceHandle: 'l', targetHandle: 'r', data: { pinnedSides: true } },
      // Two hand ends within a slot of each other.
      { id: 'h1', source: 'c', target: 'a', sourceHandle: 'r', targetHandle: 'l', data: { sourceAnchor: { x: 1, y: 0.5 }, pinnedSides: true } },
      { id: 'h2', source: 'c', target: 'b', sourceHandle: 'r', targetHandle: 'l', data: { sourceAnchor: { x: 1, y: 0.55 }, pinnedSides: true } },
    ];
    const box = node({ id: 'box', position: { x: 600, y: 0 }, data: { label: 'Box', deviceType: 'rectangle', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } });
    const doc = {
      pages: [{ id: 'p1', name: 'Page 1', nodes: [glyph('a', 0, 0), glyph('b', 300, 0), glyph('c', 0, 300), box], edges, canvas: { nodeStyle: 'glyph' } }],
      activePageId: 'p1',
      probes: [],
    };
    const before = JSON.stringify(edges);
    const { doc: out, changed } = migrateDocument(JSON.parse(JSON.stringify(doc)));
    expect(changed).toBe(0);
    expect(JSON.stringify(out.pages[0]!.edges)).toBe(before);
  });
});
