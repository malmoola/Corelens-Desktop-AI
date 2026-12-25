/**
 * A device an earlier version drew with the wrong role or symbol.
 *
 * Switches are told apart by where they sit, and an earlier version told
 * them apart by other rules: an access switch was drawn as a core. A device
 * on a diagram kept what it was drawn as for good, with nothing to say that
 * a run now reads it otherwise. The review offers it, on a line of its own,
 * ticked only where nobody can have written the role or chosen the symbol.
 */
import { describe, expect, it } from 'vitest';

import type { CrawledDevice } from './ipc';
import { applyChanges, reconcile, type Change } from './reconcile';
import { readText } from './sourceText.fixture';
import { buildTopology } from './topology';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

const campus = (JSON.parse(readText(new URL('./fixtures/collected-networks.json', import.meta.url))) as Record<string, CrawledDevice[]>).campus!;
interface Page { nodes: TopoNode[]; edges: TopoEdge[] }

let clock = 1_767_225_600_000;
const review = (page: Page, devices: CrawledDevice[]) => {
  const topo = buildTopology({ devices, notVisited: [] }, 'p', { existingNodes: page.nodes, existingEdges: page.edges, collectedAt: (clock += 60_000) });
  return reconcile({ page, topo, devices, inScope: (a) => a.startsWith('127.31.1.'), tellNotFound: true });
};
const drawn: Page = applyChanges({ nodes: [], edges: [] }, review({ nodes: [], edges: [] }, campus));
const of = (page: Page, name: string) => page.nodes.find((n) => (n.data as DeviceNodeData).label === name)!.data as DeviceNodeData;
/** The page with a device as an earlier version, or somebody, left it. */
const left = (name: string, how: Partial<DeviceNodeData>): Page => ({ ...drawn, nodes: drawn.nodes.map((n) => ((n.data as DeviceNodeData).label === name ? ({ ...n, data: { ...n.data, ...how } } as TopoNode) : n)) });
const offers = (changes: Change[]) => changes.filter((c) => c.aside === 'role').map((c) => [c.title, c.accept, c.details.slice(0, 2)]);

const AS_CORE = { role: 'Core', roleEvidence: 'learns routes from a routing protocol', deviceType: 'core-switch' } as const;

describe('a drawn role a run does not bear out', () => {
  it('is what the campus is not: read again, nothing is offered', () => {
    expect([of(drawn, 'ACC-1').role, of(drawn, 'ACC-1').deviceType]).toEqual(['Access', 'access-switch']);
    expect(offers(review(drawn, campus))).toEqual([]);
  });

  it('is offered ticked where a run wrote it, and taken with its symbol', () => {
    const page = left('ACC-1', AS_CORE);
    const changes = review(page, campus);
    expect(offers(changes)).toEqual([['ACC-1: role Access', true, ['Role: Core → Access', 'Symbol: Core switch → Access switch']]]);
    // Said on its own line, never within another change.
    expect(changes.filter((c) => c.aside !== 'role').some((c) => c.patch && ('role' in c.patch.data || 'deviceType' in c.patch.data))).toBe(false);
    const after = applyChanges(page, changes.filter((c) => c.accept));
    expect([of(after, 'ACC-1').role, of(after, 'ACC-1').deviceType]).toEqual(['Access', 'access-switch']);
    expect(of(after, 'ACC-1').roleEvidence).toBe(of(drawn, 'ACC-1').roleEvidence);
    expect(offers(review(after, campus))).toEqual([]);
    // Not taken, it stays as it is.
    expect(of(applyChanges(page, changes.filter((c) => c.accept && c.aside !== 'role')), 'ACC-1').role).toBe('Core');
  });

  it('is offered unticked where somebody wrote the role or chose the symbol', () => {
    expect(offers(review(left('ACC-1', { ...AS_CORE, roleEvidence: undefined }), campus))).toEqual([['ACC-1: role Access', false, ['Role: Core → Access', 'Symbol: Core switch → Access switch']]]);
    // A symbol of its own is left as it is: only the role is offered.
    expect(offers(review(left('ACC-1', { ...AS_CORE, deviceType: 'l3-switch' }), campus)).map((o) => [o[1], (o[2] as string[])[0]])).toEqual([[false, 'Role: Core → Access']]);
    // The role right and another role's symbol: whose doing it was, nothing says.
    expect(offers(review(left('ACC-1', { deviceType: 'core-switch' }), campus))).toEqual([['ACC-1: drawn as Access', false, ['Symbol: Core switch → Access switch', 'The role or the symbol may have been set by hand, so this is left to you']]]);
  });

  it('is offered for the symbol a run drew before it could tell a role', () => {
    const page = left('ACC-1', { role: undefined, roleEvidence: undefined, deviceType: 'core-switch' });
    expect(offers(review(page, campus)).map((o) => [o[0], o[1]])).toEqual([['ACC-1: drawn as Access', true]]);
    // Drawn by hand and found again, it is somebody's.
    expect(offers(review(left('ACC-1', { role: undefined, roleEvidence: undefined, deviceType: 'core-switch', tags: [] }), campus)).map((o) => o[1])).toEqual([false]);
  });

  it('is let be where the role is a word of somebody’s own, or the symbol is', () => {
    expect(offers(review(left('ACC-1', { role: 'Lab bench', roleEvidence: undefined }), campus))).toEqual([]);
    expect(offers(review(left('ACC-1', { deviceType: 'l2-switch' }), campus))).toEqual([]);
  });

  it('is not judged by a run that read less of the network than the diagram has', () => {
    const page = left('ACC-1', AS_CORE);
    // The distribution switches and what is under them, without the cores.
    const lower = campus.filter((d) => !d.hostname.startsWith('CORE-'));
    expect(offers(review(page, lower))).toEqual([]);
    expect(offers(review(drawn, lower))).toEqual([]);
  });
});
