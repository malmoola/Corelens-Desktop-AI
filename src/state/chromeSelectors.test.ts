/**
 * A click that selects a device, a device moved and a letter typed each
 * replace the document. What the top bar, the page tabs, the dock, the
 * sheet and the minimap read from the store has to come back as the very
 * thing it was when what they show has not changed, or each of them is
 * drawn again for every one of those writes.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import {
  anyDeviceDrawn, deviceCount, deviceHealthCounts, deviceLogins, deviceSelected, drawnSheet, healthCounts, linkSelected, monitoredEdges, monitoredNodes,
  pageBounds, pageHealthKey, pagesByName, pinnedNodeCount, selectedEdgeIds, selectedNodeCount, selectedNodeIds,
} from './chromeSelectors';
import { useStore } from './store';

const dev = (id: string, x: number, data: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x, y: 40 }, width: 76, height: 76, data: { label: id.toUpperCase(), deviceType: 'access-switch', tags: [], addresses: [], ...data } }) as never;
const link = (id: string, source: string, target: string) => ({ id, source, target, type: 'live', data: { enabled: true } }) as never;
const probe = (id: string, objectId: string) =>
  ({ id, objectId, objectKind: 'node', name: id, kind: 'icmp', target: '192.0.2.1', enabled: true, isPrimary: true, failureThreshold: 3, recoveryThreshold: 2 }) as never;
const result = (id: string, status: string) =>
  ({ probeId: id, status, consecutiveFailures: 0, consecutiveSuccesses: 3, lastRttMs: 1, lastSuccessMs: 1, lastFailureMs: null, lastSummary: 'reply' }) as never;

const s = () => useStore.getState();

/** Every selector's answer now. */
const read = () => ({
  selectedNodeIds: selectedNodeIds(s()),
  selectedEdgeIds: selectedEdgeIds(s()),
  selectedNodeCount: selectedNodeCount(s()),
  pinnedNodeCount: pinnedNodeCount(s()),
  deviceSelected: deviceSelected(s()),
  linkSelected: linkSelected(s()),
  anyDeviceDrawn: anyDeviceDrawn(s()),
  deviceLogins: deviceLogins(s()),
  pagesByName: pagesByName(s()),
  monitoredNodes: monitoredNodes(s()),
  monitoredEdges: monitoredEdges(s()),
  healthCounts: healthCounts(s()),
  deviceHealthCounts: deviceHealthCounts(s()),
  deviceCount: deviceCount(s()),
  pageHealthKey: pageHealthKey(s()),
  drawnSheet: drawnSheet(s()),
  pageBounds: pageBounds(s()),
});
type Answers = ReturnType<typeof read>;
/** The selectors whose answer is no longer the thing it was. */
const changed = (before: Answers, after: Answers) =>
  (Object.keys(before) as (keyof Answers)[]).filter((k) => !Object.is(before[k], after[k])).sort();

beforeEach(() => {
  useStore.setState((st) => ({
    doc: {
      ...st.doc,
      probes: [probe('p-a', 'a'), probe('p-b', 'b'), probe('p-c', 'c')],
      pages: st.doc.pages.map((p, n) => (n === 0
        ? { ...p, nodes: [dev('a', 40), dev('b', 240), dev('c', 440), dev('z', 640, { deviceType: 'zone' })], edges: [link('ab', 'a', 'b'), link('bc', 'b', 'c')] }
        : p)),
    },
    session: { id: 's1', state: 'running', startedAt: 1 },
    runtime: new Map([['p-a', result('p-a', 'healthy')], ['p-b', result('p-b', 'healthy')], ['p-c', result('p-c', 'down')]]),
    selectedNodeId: null,
    selectedEdgeId: null,
  }));
});
afterEach(() => {
  useStore.setState((st) => ({
    doc: { ...st.doc, probes: [], pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [], edges: [] } : p)) },
    session: { id: null, state: 'stopped', startedAt: null },
    runtime: new Map(),
  }));
});

describe('what they answer', () => {
  it('counts health over the devices, and a section drawn round them is not one that was not checked', () => {
    expect(healthCounts(s())).toEqual({ unknown: 0, healthy: 2, warning: 0, down: 1, disabled: 0, maintenance: 0 });
    expect(deviceHealthCounts(s())).toEqual({ unknown: 0, healthy: 2, warning: 0, down: 1, disabled: 0, maintenance: 0 });
    expect(deviceCount(s())).toBe(3);
  });

  it('counts no boundary and no plain shape either, in the top bar or as a device', () => {
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        pages: st.doc.pages.map((p, n) => (n === 0
          ? { ...p, nodes: [...p.nodes, dev('vlan', 840, { deviceType: 'zone', boundaryKind: 'vlan' }), dev('box', 1040, { deviceType: 'rectangle' }), dev('words', 1240, { deviceType: 'text' })] }
          : p)),
      },
    }));
    expect(healthCounts(s())).toEqual({ unknown: 0, healthy: 2, warning: 0, down: 1, disabled: 0, maintenance: 0 });
    expect(deviceCount(s())).toBe(3);
  });

  it('counts a shape a check was put on by that check, in the top bar, and still not as a device', () => {
    useStore.setState((st) => ({
      doc: {
        ...st.doc,
        probes: [...st.doc.probes, probe('p-cloud', 'cloud')],
        pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [...p.nodes, dev('cloud', 840, { deviceType: 'cloud' })] } : p)),
      },
      runtime: new Map([...st.runtime, ['p-cloud', result('p-cloud', 'down')]]),
    }));
    expect(healthCounts(s()).down).toBe(2);
    expect(deviceHealthCounts(s()).down).toBe(1);
    expect(deviceCount(s())).toBe(3);
  });

  it('gives the sheet grown to what stands on it, and the box round the page', () => {
    const sheet = drawnSheet(s());
    expect(sheet.x + sheet.w).toBeGreaterThanOrEqual(640 + 76);
    expect(pageBounds(s())).toMatchObject({ x: 40, y: 40, width: 676, height: 76 });
  });

  it('lists the saved logins the devices name, each once, and anew only when one is named or dropped', () => {
    expect(deviceLogins(s())).toEqual([]);
    s().updateNodeData('a', { sshCredentialId: 'login-1' });
    s().updateNodeData('b', { sshCredentialId: 'login-1', snmpCredentialId: ' community-1 ' });
    const named = deviceLogins(s());
    expect(named).toEqual(['login-1', 'community-1']);
    s().updateNodeData('c', { label: 'Renamed' });
    s().selectOnly('a', null);
    expect(deviceLogins(s())).toBe(named);
    s().updateNodeData('a', { sshCredentialId: undefined });
    expect(deviceLogins(s())).toBe(named);
    s().updateNodeData('b', { sshCredentialId: undefined });
    expect(deviceLogins(s())).toEqual(['community-1']);
  });

  it('names the pages and what is selected', () => {
    expect(pagesByName(s()).map((p) => p.id)).toEqual(s().doc.pages.map((p) => p.id));
    s().selectOnly('b', null);
    expect(selectedNodeIds(s())).toEqual(['b']);
    expect(selectedNodeCount(s())).toBe(1);
    expect(deviceSelected(s())).toBe(true);
    s().selectOnly(null, 'bc');
    expect(selectedEdgeIds(s())).toEqual(['bc']);
    expect(linkSelected(s())).toBe(true);
    expect(deviceSelected(s())).toBe(false);
  });
});

describe('a write that changes nothing they show leaves each as it was', () => {
  it('a click that selects a device changes only what is selected', () => {
    const before = read();
    s().selectOnly('a', null);
    expect(changed(before, read())).toEqual(['deviceSelected', 'selectedNodeCount', 'selectedNodeIds']);
  });

  it('a click from one device to another changes only which', () => {
    s().selectOnly('a', null);
    const before = read();
    s().selectOnly('b', null);
    expect(changed(before, read())).toEqual(['selectedNodeIds']);
  });

  it('a device moved inside the page changes only the box round the page', () => {
    const before = read();
    s().onNodesChange([{ id: 'a', type: 'position', position: { x: 20, y: 60 }, dragging: false }]);
    expect(changed(before, read())).toEqual(['pageBounds']);
  });

  it('a device moved between two others changes nothing', () => {
    const before = read();
    s().onNodesChange([{ id: 'b', type: 'position', position: { x: 260, y: 40 }, dragging: false }]);
    expect(changed(before, read())).toEqual([]);
  });

  it('a name typed changes the table of objects alone', () => {
    const before = read();
    s().updateNodeData('b', { label: 'B2' });
    expect(changed(before, read())).toEqual(['monitoredNodes']);
  });

  it('a batch of results that changes no health changes nothing', () => {
    const before = read();
    const runtime = new Map(s().runtime);
    runtime.set('p-a', result('p-a', 'healthy'));
    useStore.setState({ runtime });
    expect(changed(before, read())).toEqual([]);
  });

  it('a write that is not to the document changes nothing', () => {
    const before = read();
    s().setStatusMessage('said');
    expect(changed(before, read())).toEqual([]);
  });
});

describe('a write that changes what they show is seen', () => {
  it('a result that changes a health', () => {
    const before = read();
    const runtime = new Map(s().runtime);
    runtime.set('p-c', result('p-c', 'healthy'));
    useStore.setState({ runtime });
    expect(changed(before, read())).toEqual(['deviceHealthCounts', 'healthCounts', 'pageHealthKey']);
    expect(healthCounts(s()).healthy).toBe(3);
  });

  it('a device added', () => {
    const before = read();
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [...p.nodes, dev('d', 9000)] } : p)) } }));
    expect(changed(before, read())).toEqual(['deviceCount', 'deviceHealthCounts', 'drawnSheet', 'healthCounts', 'monitoredNodes', 'pageBounds', 'pageHealthKey']);
  });

  it('a page renamed', () => {
    const before = read();
    s().renamePage(s().doc.pages[0]!.id, 'Core');
    expect(changed(before, read())).toEqual(['pagesByName']);
    expect(pagesByName(s())[0]!.name).toBe('Core');
  });

  it('a device put where it is by hand', () => {
    const before = read();
    s().updateNodeData('a', { placedBy: 'hand' } as never);
    expect(changed(before, read())).toEqual(['monitoredNodes', 'pinnedNodeCount']);
  });

  it('a link switched off', () => {
    const before = read();
    s().updateEdgeData('ab', { enabled: false });
    expect(changed(before, read())).toEqual(['monitoredEdges']);
  });
});
