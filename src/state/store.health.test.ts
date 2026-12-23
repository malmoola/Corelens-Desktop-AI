/**
 * A device's and a link's health is worked out again only when something it
 * is worked out from has changed.
 *
 * Every device and link on the page asks for its health on every store
 * write. A click that selects, a device moved and a letter typed into a name
 * all replace the document and change no health, and each used to throw
 * every kept answer away, so the next write worked all of them out again.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../health/evaluate', async (original) => {
  const real = await original<typeof import('../health/evaluate')>();
  return { ...real, nodeStatus: vi.fn(real.nodeStatus), linkStatus: vi.fn(real.linkStatus) };
});

import { linkStatus as evaluateLink, nodeStatus as evaluateNode } from '../health/evaluate';
import { useStore } from './store';

const dev = (id: string, data: Record<string, unknown> = {}) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { label: id.toUpperCase(), deviceType: 'access-switch', tags: [], addresses: [], ...data } }) as never;
const link = (id: string, source: string, target: string) =>
  ({ id, source, target, type: 'live', data: { enabled: true, healthRule: { type: 'both-endpoints' } } }) as never;
const probe = (id: string, objectId: string) =>
  ({ id, objectId, objectKind: 'node', name: id, kind: 'icmp', target: '192.0.2.1', enabled: true, isPrimary: true, failureThreshold: 3, recoveryThreshold: 2 }) as never;

const IDS = ['a', 'b', 'c'];
const LINKS = ['ab', 'bc'];

function open() {
  useStore.setState((st) => ({
    doc: {
      ...st.doc,
      probes: IDS.map((id) => probe(`p-${id}`, id)),
      pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: IDS.map((id) => dev(id)), edges: [link('ab', 'a', 'b'), link('bc', 'b', 'c')] } : p)),
    },
    session: { id: 's1', state: 'running', startedAt: 1 },
    runtime: new Map(IDS.map((id) => [`p-${id}`, { probeId: `p-${id}`, status: 'healthy', consecutiveFailures: 0, consecutiveSuccesses: 3, lastRttMs: 1, lastSuccessMs: 1, lastFailureMs: null, lastSummary: 'reply' }])) as never,
    selectedNodeId: null,
    selectedEdgeId: null,
  }));
}
/** Every device and link asked, as the canvas asks after a write. */
function askAll() {
  const s = useStore.getState();
  return [...IDS.map((id) => s.nodeStatus(id)), ...LINKS.map((id) => s.linkStatus(id))].join(',');
}
const worked = () => ({ nodes: vi.mocked(evaluateNode).mock.calls.length, links: vi.mocked(evaluateLink).mock.calls.length });
const reset = () => {
  vi.mocked(evaluateNode).mockClear();
  vi.mocked(evaluateLink).mockClear();
};

beforeEach(() => {
  open();
  askAll();
  reset();
});
afterEach(() => {
  useStore.setState((st) => ({
    doc: { ...st.doc, probes: [], pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, nodes: [], edges: [] } : p)) },
    session: { id: null, state: 'stopped', startedAt: null },
    runtime: new Map(),
  }));
});

describe('health is kept across writes that change none', () => {
  it('is all healthy to begin with', () => {
    expect(askAll()).toBe('healthy,healthy,healthy,healthy,healthy');
    expect(worked()).toEqual({ nodes: 0, links: 0 });
  });

  it('a click that selects a device works nothing out again', () => {
    useStore.getState().selectOnly('a', null);
    expect(askAll()).toBe('healthy,healthy,healthy,healthy,healthy');
    expect(worked()).toEqual({ nodes: 0, links: 0 });
  });

  it('a link selected works nothing out again', () => {
    useStore.getState().selectOnly(null, 'ab');
    askAll();
    expect(worked()).toEqual({ nodes: 0, links: 0 });
  });

  it('a device moved works nothing out again', () => {
    useStore.getState().onNodesChange([{ id: 'b', type: 'position', position: { x: 40, y: 10 }, dragging: false }]);
    askAll();
    expect(worked()).toEqual({ nodes: 0, links: 0 });
  });

  it('a name typed works nothing out again', () => {
    useStore.getState().updateNodeData('b', { label: 'B2' });
    askAll();
    expect(worked()).toEqual({ nodes: 0, links: 0 });
  });
});

describe('health follows what it is worked out from', () => {
  it('a device put into maintenance changes its own health and its links follow', () => {
    useStore.getState().updateNodeData('a', { maintenance: true });
    expect(askAll()).toBe('maintenance,healthy,healthy,maintenance,healthy');
    // The device itself, and the one link that has it at an end.
    expect(worked()).toEqual({ nodes: 1, links: 1 });
    reset();
    useStore.getState().updateNodeData('a', { maintenance: false });
    expect(askAll()).toBe('healthy,healthy,healthy,healthy,healthy');
  });

  it('a link switched off changes that link alone', () => {
    useStore.getState().updateEdgeData('bc', { enabled: false });
    expect(askAll()).toBe('healthy,healthy,healthy,healthy,disabled');
    expect(worked()).toEqual({ nodes: 0, links: 1 });
  });

  it('a result that arrives is read', () => {
    const runtime = new Map(useStore.getState().runtime);
    runtime.set('p-c', { ...runtime.get('p-c')!, status: 'down' });
    useStore.setState({ runtime });
    expect(askAll()).toBe('healthy,healthy,down,healthy,down');
  });

  it('checks stopped leave nothing known', () => {
    useStore.setState({ session: { id: null, state: 'stopped', startedAt: null } });
    expect(useStore.getState().nodeStatus('a')).toBe('unknown');
  });

  it('a check removed is no longer counted', () => {
    useStore.getState().removeProbe('p-a');
    expect(useStore.getState().nodeStatus('a')).toBe('unknown');
  });

  it('a link that is gone has no health', () => {
    useStore.setState((st) => ({ doc: { ...st.doc, pages: st.doc.pages.map((p, n) => (n === 0 ? { ...p, edges: [] } : p)) } }));
    expect(useStore.getState().linkStatus('ab')).toBe('unknown');
  });
});
