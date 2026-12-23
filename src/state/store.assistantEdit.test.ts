/**
 * What the assistant's tools worked out is written as one step: one entry
 * of undo history whatever the edit held, taken back whole, and refused in
 * view only.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { planEdit } from '../lib/assistantDiagram';
import { ipc } from '../lib/ipc';
import { emptyDocument, useStore, type TopoNode } from './store';
import type { Probe } from '../types/domain';

// Invented names, documentation-range addresses.

const meta = { id: 'p-ai', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const s = () => useStore.getState();
const device = (id: string, label: string, address: string) =>
  ({ id, type: 'device', position: { x: 100, y: 100 }, width: 76, height: 76, data: { label, deviceType: 'access-switch', tags: [], locked: false, maintenance: false, showDetails: true, addresses: [{ id: `a-${id}`, label: '', address, isPrimary: true }] } }) as unknown as TopoNode;
const check = (id: string, objectId: string) =>
  ({ id, projectId: meta.id, objectKind: 'node', objectId, name: id, kind: 'icmp', target: '192.0.2.1', intervalSeconds: 60, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2 }) as unknown as Probe;
let made = 0;
const uid = () => `x${++made}`;

beforeEach(() => {
  vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
  const doc = emptyDocument();
  doc.pages[0]!.name = 'Core';
  doc.pages[0]!.nodes = [device('n1', 'SW-A', '192.0.2.11'), device('n2', 'PC-1', '198.51.100.9')];
  doc.probes = [check('pr1', 'n2')];
  useStore.setState({ viewOnly: false, meta, doc, dirty: false, past: [], future: [], statusMessage: null, selectedNodeId: 'n2', selectedEdgeId: null });
});

afterEach(() => {
  useStore.setState({ viewOnly: false, meta: null, dirty: false, past: [], future: [], selectedNodeId: null });
  vi.restoreAllMocks();
});

/** A new page, a device placed, two added, two links, in one call. */
const compound = () => {
  const plan = planEdit(
    s().doc,
    {
      newPage: 'Servers',
      place: ['SW-A'],
      add: [{ name: 'SRV-1', kind: 'server' }, { name: 'SRV-2', kind: 'server' }],
      connect: [{ a: 'SRV-1', aPort: 'eth0', b: 'SW-A', bPort: 'Gi1/0/1' }, { a: 'SRV-2', aPort: 'eth0', b: 'SW-A', bPort: 'Gi1/0/2' }],
    },
    {},
    uid,
  );
  if (!plan.ok) throw new Error(plan.problems.join(' '));
  return plan;
};

describe('an edit the assistant worked out', () => {
  it('is one entry of undo history, and undo restores the pages, the page in front and the checks', () => {
    const before = s().doc;
    expect(s().applyAssistantEdit(compound().doc)).toBe(true);
    expect(s().past).toHaveLength(1);
    expect(s().dirty).toBe(true);
    expect(s().doc.pages.map((p) => p.name)).toEqual(['Core', 'Servers']);
    expect(s().doc.activePageId).not.toBe(before.activePageId);

    // A second edit takes a device and its check away.
    const removal = planEdit(s().doc, { diagramPage: 'Core', remove: ['PC-1'], evenIfLast: true }, {}, uid);
    if (!removal.ok) throw new Error(removal.problems.join(' '));
    expect(s().applyAssistantEdit(removal.doc)).toBe(true);
    expect(s().past).toHaveLength(2);
    expect(s().doc.probes).toEqual([]);
    // What it took away is no longer named as selected.
    expect(s().selectedNodeId).toBeNull();

    s().undo();
    expect(s().doc.probes).toEqual(before.probes);
    expect(s().doc.pages.map((p) => p.name)).toEqual(['Core', 'Servers']);
    s().undo();
    expect(s().doc.pages).toEqual(before.pages);
    expect(s().doc.activePageId).toBe(before.activePageId);
    expect(s().doc.probes).toEqual(before.probes);
    expect(s().past).toHaveLength(0);
  });

  it('is refused in view only: the document is the same object and the status line says why', async () => {
    const next = compound().doc;
    await s().setViewOnly(true);
    const before = s().doc;
    expect(s().applyAssistantEdit(next)).toBe(false);
    expect(s().doc).toBe(before);
    expect(s().past).toHaveLength(0);
    expect(s().dirty).toBe(false);
    expect(s().statusMessage).toBe(t('licence.viewOnly.refused'));
  });
});
