/**
 * What a document carries when it is written out: the network as it was
 * drawn, and nothing of the window it was drawn in.
 */
import { describe, expect, it } from 'vitest';

import type { ProjectDocument } from '../state/store';
import { withoutViewState } from './storedDocument';

const device = (id: string, over: Record<string, unknown> = {}) => ({
  id, type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76,
  data: { label: id, deviceType: 'router', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true },
  ...over,
});
const link = (id: string, over: Record<string, unknown> = {}) => ({ id, source: 'a', target: 'b', type: 'live', data: { label: '' }, ...over });
const docOf = (nodes: unknown[], edges: unknown[]) =>
  ({ pages: [{ id: 'p1', name: 'Page 1', nodes, edges, canvas: {} }, { id: 'p2', name: 'Page 2', nodes: [device('c')], edges: [], canvas: {} }], activePageId: 'p1', probes: [] }) as unknown as ProjectDocument;

describe('a document as it is written', () => {
  it('carries nothing that was selected, dragged, resized or measured in the window', () => {
    const doc = docOf(
      [device('a', { selected: true, dragging: false, resizing: false, measured: { width: 76, height: 76 } }), device('b', { selected: false })],
      [link('l1', { selected: true }), link('l2')],
    );
    const written = withoutViewState(doc);
    for (const n of written.pages[0]!.nodes) {
      expect(Object.keys(n).sort()).toEqual(['data', 'height', 'id', 'position', 'type', 'width']);
    }
    for (const e of written.pages[0]!.edges) expect('selected' in e).toBe(false);
  });

  it('keeps everything else of each object, and leaves the open document as it is', () => {
    const a = device('a', { selected: true, zIndex: 3, data: { label: 'EDGE-1', deviceType: 'firewall', placedBy: 'hand' } });
    const doc = docOf([a], [link('l1', { selected: true, data: { label: 'uplink', pinnedSides: true } })]);
    const written = withoutViewState(doc);
    expect(written.pages[0]!.nodes[0]).toEqual({ ...a, selected: undefined });
    expect(JSON.parse(JSON.stringify(written.pages[0]!.nodes[0]))).toEqual({ id: 'a', type: 'device', position: { x: 0, y: 0 }, width: 76, height: 76, zIndex: 3, data: { label: 'EDGE-1', deviceType: 'firewall', placedBy: 'hand' } });
    expect(written.pages[0]!.edges[0]!.data).toEqual({ label: 'uplink', pinnedSides: true });
    // The window still has its selection.
    expect(doc.pages[0]!.nodes[0]!.selected).toBe(true);
    expect(doc.pages[0]!.edges[0]!.selected).toBe(true);
  });

  it('copies nothing when there is nothing to take off', () => {
    const doc = docOf([device('a'), device('b')], [link('l1')]);
    expect(withoutViewState(doc)).toBe(doc);
    // And only the page that had something on it otherwise.
    const marked = docOf([device('a', { selected: true }), device('b')], [link('l1')]);
    const written = withoutViewState(marked);
    expect(written.pages[1]).toBe(marked.pages[1]);
    expect(written.pages[0]!.nodes[1]).toBe(marked.pages[0]!.nodes[1]);
    expect(written.pages[0]!.edges).toBe(marked.pages[0]!.edges);
  });
  it('reads a document stored before there were pages, and anything that is no document, without failing', () => {
    // A copy is kept aside from what is stored, in whatever shape that is.
    const flat = {
      nodes: [{ id: 'a', type: 'device', position: { x: 0, y: 0 }, selected: true, measured: { width: 76, height: 76 }, data: { label: 'A' } }],
      edges: [{ id: 'l', source: 'a', target: 'a', selected: true }],
      probes: [],
    } as unknown as ProjectDocument;
    const got = withoutViewState(flat) as unknown as { nodes: Record<string, unknown>[]; edges: Record<string, unknown>[] };
    expect(got.nodes[0]).toEqual({ id: 'a', type: 'device', position: { x: 0, y: 0 }, data: { label: 'A' } });
    expect(got.edges[0]).toEqual({ id: 'l', source: 'a', target: 'a' });
    const bare = { probes: [] } as unknown as ProjectDocument;
    expect(withoutViewState(bare)).toBe(bare);
    expect(withoutViewState(null as unknown as ProjectDocument)).toBeNull();
  });
});
