/**
 * What is unsaved, kept as its difference from what is saved, gives back
 * the same document as keeping all of it did, whatever was done to it.
 */
import { describe, expect, it } from 'vitest';

import type { ProjectDocument, ProjectPage, TopoEdge, TopoNode } from '../state/store';
import { keptJson, parseKept } from './longStrings';
import { changeOf, withChange, type DocumentChange } from './recoveryChange';
import { withoutViewState } from './storedDocument';

const node = (id: string, x = 0, more: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y: 0 }, width: 76, height: 76, data: { label: id, deviceType: 'switch', tags: [], addresses: [], inventory: { ports: Array.from({ length: 24 }, (_, p) => ({ port: `Gi1/0/${p}`, status: 'connected' })) } }, ...more }) as unknown as TopoNode;
const edge = (id: string, source: string, target: string) => ({ id, source, target, type: 'live', data: { label: '' } }) as unknown as TopoEdge;
const page = (id: string, nodes: TopoNode[], edges: TopoEdge[] = []) => ({ id, name: id, nodes, edges, canvas: { gridEnabled: true, snapEnabled: true } }) as unknown as ProjectPage;
const document = (pages: ProjectPage[], more: Partial<ProjectDocument> = {}) => ({ pages, activePageId: pages[0]!.id, probes: [], ...more }) as ProjectDocument;

/** Through the text the slot holds, as it is read when a project opens. */
const kept = (base: ProjectDocument, now: ProjectDocument) => {
  const change = changeOf(base, now);
  if (!change) return null;
  return withChange(base, (parseKept(keptJson({ change })) as { change: DocumentChange }).change);
};
/** As a whole copy of it would have come back. */
const whole = (doc: ProjectDocument) => JSON.parse(JSON.stringify(withoutViewState(doc))) as ProjectDocument;

const nodes = Array.from({ length: 50 }, (_, i) => node(`n${i}`, i * 10));
const base = document([page('p1', nodes, [edge('e1', 'n0', 'n1'), edge('e2', 'n1', 'n2')]), page('p2', [node('m1')])]);
const onFirst = (f: (p: ProjectPage) => Partial<ProjectPage>): ProjectDocument => ({ ...base, pages: base.pages.map((p, i) => (i === 0 ? { ...p, ...f(p) } : p)) });

describe('what is unsaved, as its difference from what is saved', () => {
  it('is whole again after anything done to a page', () => {
    const done: Record<string, ProjectDocument> = {
      moved: onFirst((p) => ({ nodes: p.nodes.map((n, i) => (i === 3 ? { ...n, position: { x: 7, y: 9 } } : n)) })),
      removed: onFirst((p) => ({ nodes: p.nodes.slice(5), edges: [] })),
      added: onFirst((p) => ({ nodes: [...p.nodes, node('new', 4)], edges: [...p.edges, edge('e3', 'n0', 'new')] })),
      reordered: onFirst((p) => ({ nodes: [...p.nodes].reverse() })),
      renamed: onFirst(() => ({ name: 'Core' })),
      'a field let go of': onFirst((p) => ({ nodes: p.nodes.map((n, i) => { if (i) return n; const rest = { ...n }; delete rest.width; return rest; }) })),
      'a field emptied': onFirst((p) => ({ nodes: p.nodes.map((n, i) => (i ? n : { ...n, width: undefined })) })),
      'a page added': { ...base, pages: [...base.pages, page('p3', [node('z')])], activePageId: 'p3' },
      'a page removed': { ...base, pages: base.pages.slice(1), activePageId: 'p2' },
      'pages in another order': { ...base, pages: [...base.pages].reverse() },
      'a check added': { ...base, probes: [{ id: 'c1', objectId: 'n0' }] as unknown as ProjectDocument['probes'] },
      'racks added': { ...base, racks: [{ id: 'r', name: 'R1' }] as unknown as ProjectDocument['racks'] },
      nothing: base,
    };
    for (const [what, now] of Object.entries(done)) expect(kept(base, now), what).toEqual(whole(now));
    // And back again: what is undone is gone from it.
    for (const [what, was] of Object.entries(done)) expect(kept(whole(was), base), `${what}, undone`).toEqual(whole(base));
  });

  it('holds only what changed, not the tables of every device', () => {
    const moved = onFirst((p) => ({ nodes: p.nodes.map((n) => ({ ...n, position: { x: n.position.x + 1, y: 0 } })) }));
    const text = keptJson({ change: changeOf(base, moved) });
    expect(text).not.toContain('inventory');
    expect(text.length).toBeLessThan(5_000);
  });

  it('takes no notice of what a canvas marks on what it shows', () => {
    const shown = onFirst((p) => ({ nodes: p.nodes.map((n) => ({ ...n, measured: { width: 76, height: 76 }, selected: true })), edges: p.edges.map((e) => ({ ...e, selected: true })) }));
    expect(changeOf(base, shown)).toEqual({ pages: [{ id: 'p1' }, { id: 'p2' }] });
    expect(kept(shown, base)).toEqual(kept(shown, shown));
  });

  it('is not tried where two objects have one id, nor joined to another copy than its own', () => {
    expect(changeOf(base, onFirst((p) => ({ nodes: [...p.nodes, p.nodes[0]!] })))).toBeNull();
    const change = changeOf(base, onFirst((p) => ({ nodes: [...p.nodes].reverse() })))!;
    expect(withChange(document([page('p1', [node('other')]), page('p2', [])]), change)).toBeNull();
  });
});
