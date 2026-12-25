/**
 * A diagram change an assistant's tool asked for, carried out in the
 * window: one undo step, saved, answered; refused whole when it cannot be
 * done, in view only, or when another project is open.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { carryOut } from './diagramRequests';
import { ipc, type CrawledDevice, type CrawlResult, type DiagramRequest, type Neighbor } from './ipc';
import { emptyDocument, useStore, type TopoEdge, type TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

// Invented names, documentation-range addresses.

const meta = { id: 'p-ai', name: 'Site A', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
const s = () => useStore.getState();
const device = (id: string, label: string, address: string, more: Record<string, unknown> = {}) =>
  ({
    id,
    type: 'device',
    position: { x: 100, y: 100 },
    width: 76,
    height: 76,
    data: { label, deviceType: 'access-switch', tags: [], locked: false, maintenance: false, showDetails: true, addresses: [{ id: `a-${id}`, label: '', address, isPrimary: true }], ...more },
  }) as unknown as TopoNode;
const data = (n: TopoNode) => n.data as DeviceNodeData;
const page = (name: string) => s().doc.pages.find((p) => p.name === name)!;

let asked = 0;
const request = (tool: DiagramRequest['tool'], args: Record<string, unknown>, known: Record<string, string> = {}): DiagramRequest => ({
  id: `dgm-${++asked}`,
  projectId: meta.id,
  tool,
  askedBy: 'Ask AI',
  createdMs: 1,
  args,
  known,
});

let saves: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  saves = vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
  vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
  vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
  const doc = emptyDocument();
  doc.pages[0]!.name = 'Core';
  doc.pages[0]!.nodes = [device('n1', 'SW-A', '192.0.2.11', { sshCredentialId: 'cred-1' }), device('n2', 'SW-B', '192.0.2.12')];
  useStore.setState({ viewOnly: false, meta, doc, dirty: false, past: [], future: [], statusMessage: null, saveConflict: null });
});

afterEach(() => {
  useStore.setState({ viewOnly: false, meta: null, dirty: false, past: [], future: [] });
  vi.restoreAllMocks();
});

const SERVERS = {
  newPage: 'Servers',
  place: ['SW-A'],
  add: [{ name: 'SRV-1', kind: 'server', address: '198.51.100.21', mac: '02:00:5e:00:53:01' }],
  connect: [{ a: 'SRV-1', aPort: 'eth0', b: 'SW-A', bPort: 'Gi1/0/5' }],
};

describe('an edit the assistant asked for', () => {
  it('is drawn as one step that one Undo takes back whole, and is saved', async () => {
    const before = s().doc;
    const answer = await carryOut(request('edit_diagram', SERVERS, { 'SW-A': 'n1' }));
    expect(answer.ok).toBe(true);
    expect(answer.text).toContain('Page "Servers" (new, now in front): placed 1 device of the project, added 1, drew 1 link, removed 0.');
    expect(s().doc.pages.map((p) => p.name)).toEqual(['Core', 'Servers']);
    expect(s().doc.activePageId).toBe(page('Servers').id);
    expect(page('Servers').nodes.map((n) => data(n).label).sort()).toEqual(['SRV-1', 'SW-A']);
    expect(data(page('Servers').nodes.find((n) => data(n).label === 'SW-A')!).sshCredentialId).toBe('cred-1');
    expect((page('Servers').edges[0]!.data as LinkData).targetPortLabel).toBe('Gi1/0/5');
    expect(s().past).toHaveLength(1);
    // Saved with what was drawn, so the tools that read the project see it.
    expect(saves).toHaveBeenCalledTimes(1);
    const written = saves.mock.calls[0]![0] as { document: { pages: { name: string }[] } };
    expect(written.document.pages.map((p) => p.name)).toEqual(['Core', 'Servers']);
    expect(s().statusMessage).toBe(t('assistantDiagram.edited', { page: 'Servers', placed: 1, added: 1, links: '1 link', removed: 0 }));

    s().undo();
    expect(s().doc.pages.map((p) => p.name)).toEqual(['Core']);
    expect(s().doc.pages[0]!.nodes).toEqual(before.pages[0]!.nodes);
    expect(s().past).toHaveLength(0);
    s().redo();
    expect(page('Servers').nodes).toHaveLength(2);
  });

  it('changes nothing when part of it cannot be done, and says why', async () => {
    const before = s().doc;
    const answer = await carryOut(request('edit_diagram', { ...SERVERS, place: ['SW-A', 'SW-Z'] }));
    expect(answer.ok).toBe(false);
    expect(answer.text).toContain('Not devices of this project: "SW-Z"');
    expect(s().doc).toBe(before);
    expect(s().past).toHaveLength(0);
    expect(saves).not.toHaveBeenCalled();
    expect(s().statusMessage).toBe(t('assistantDiagram.refused', { why: answer.text }));
  });

  it('takes no step for a page that already is as asked', async () => {
    const before = s().doc;
    const answer = await carryOut(request('edit_diagram', { place: ['SW-A'] }));
    expect(answer).toEqual({ ok: true, text: 'Page "Core" already is as asked; nothing was changed. Already on the page: SW-A.' });
    expect(s().doc).toBe(before);
    expect(s().past).toHaveLength(0);
    expect(saves).not.toHaveBeenCalled();
  });

  it('is refused in view only, by the page as well as by the backend', async () => {
    await s().setViewOnly(true);
    const before = s().doc;
    const answer = await carryOut(request('edit_diagram', SERVERS));
    expect(answer).toEqual({ ok: false, text: t('licence.viewOnly.refused') });
    expect(s().doc).toBe(before);
    expect(s().statusMessage).toBe(t('licence.viewOnly.refused'));
    // And the store's own action refuses, whoever calls it.
    expect(s().applyAssistantEdit({ ...before, pages: [...before.pages] })).toBe(false);
    expect(s().doc).toBe(before);
  });

  it('is refused for a project that is not the one open', async () => {
    const before = s().doc;
    const answer = await carryOut({ ...request('edit_diagram', SERVERS), projectId: 'p-other' });
    expect(answer).toEqual({ ok: false, text: t('assistantDiagram.otherProject') });
    expect(s().doc).toBe(before);
  });

  it('says so when the drawing is on the page and could not be saved', async () => {
    saves.mockRejectedValueOnce(new Error('the disk is full'));
    const answer = await carryOut(request('edit_diagram', SERVERS));
    expect(answer.ok).toBe(true);
    expect(answer.text).toContain('not saved yet (the disk is full)');
    expect(page('Servers').nodes).toHaveLength(2);
    expect(s().statusMessage).toBe(t('assistantDiagram.notSaved', { why: 'the disk is full' }));
  });
});

const neighbor = (shortName: string, ip: string, local: string, remote: string): Neighbor =>
  ({ deviceId: shortName, shortName, addresses: [{ ip, interface: null, isManagement: true }], localInterface: local, remoteInterface: remote, platform: null, serial: null, capabilities: ['Switch'], version: null, class: 'switch', discoveredBy: 'cdp', chassisId: null }) as unknown as Neighbor;
const crawled = (hostname: string, address: string, neighbors: Neighbor[]): CrawledDevice =>
  ({ hostname, address, addresses: [{ ip: address, interface: 'Vlan1', isManagement: true }], probeTarget: address, class: 'switch', platform: 'Example 9300', serial: null, version: null, neighbors, hops: 0, reachedBy: 'ssh', attached: [] });

/** SW-A - SW-B - SW-C, and SW-D on SW-A. */
const RUN = {
  devices: [
    crawled('SW-A', '192.0.2.11', [neighbor('SW-B', '192.0.2.12', 'Te1/1/1', 'Te1/1/1'), neighbor('SW-D', '192.0.2.14', 'Te1/1/2', 'Te1/1/1')]),
    crawled('SW-B', '192.0.2.12', [neighbor('SW-A', '192.0.2.11', 'Te1/1/1', 'Te1/1/1'), neighbor('SW-C', '192.0.2.13', 'Te1/1/2', 'Te1/1/1')]),
    crawled('SW-C', '192.0.2.13', [neighbor('SW-B', '192.0.2.12', 'Te1/1/1', 'Te1/1/2')]),
    crawled('SW-D', '192.0.2.14', [neighbor('SW-A', '192.0.2.11', 'Te1/1/1', 'Te1/1/2')]),
  ],
  notVisited: [],
  failures: [],
  cancelled: false,
} as unknown as CrawlResult;

describe('a discovery run the assistant asked to draw', () => {
  const labels = (name: string) => page(name).nodes.map((n) => data(n).label).sort();
  const cables = (name: string) =>
    page(name)
      .edges.map((e: TopoEdge) => [data(page(name).nodes.find((n) => n.id === e.source)!).label, data(page(name).nodes.find((n) => n.id === e.target)!).label].sort().join('-'))
      .sort();

  beforeEach(() => {
    vi.spyOn(ipc, 'crawlRunResult').mockResolvedValue(RUN);
    vi.spyOn(ipc, 'listCrawlRuns').mockResolvedValue([{ id: 'c1', takenAt: 1_700_000_000_000, seed: '192.0.2.11', devices: 4, status: 'complete' }]);
  });

  it('draws a device and its neighbours on a new page, the project\'s own device among them', async () => {
    const answer = await carryOut(request('draw_discovery', { run: 'c1', runKind: 'crawl', around: ['SW-B'], hops: 1, newPage: 'Around SW-B' }));
    expect(answer.ok, answer.text).toBe(true);
    expect(labels('Around SW-B')).toEqual(['SW-A', 'SW-B', 'SW-C']);
    expect(cables('Around SW-B')).toEqual(['SW-A-SW-B', 'SW-B-SW-C']);
    // SW-A is the project's device, login and all; SW-C is new to it.
    expect(data(page('Around SW-B').nodes.find((n) => data(n).label === 'SW-A')!).sshCredentialId).toBe('cred-1');
    expect(answer.text).toContain('from crawl run c1: drew 3 devices and 2 links.');
    expect(answer.text).toContain('"SW-B" and what was seen within 1 hop: 3 devices of the run.');
    // No check was added by the drawing.
    expect(s().doc.probes).toEqual([]);
    expect(s().past).toHaveLength(1);
    s().undo();
    expect(s().doc.pages.map((p) => p.name)).toEqual(['Core']);
  });

  it('draws the whole run on the page in front, keeping what is already there', async () => {
    const was = page('Core').nodes.map((n) => [n.id, n.position]);
    const answer = await carryOut(request('draw_discovery', { run: 'c1', runKind: 'crawl' }));
    expect(answer.ok, answer.text).toBe(true);
    expect(labels('Core')).toEqual(['SW-A', 'SW-B', 'SW-C', 'SW-D']);
    expect(cables('Core')).toEqual(['SW-A-SW-B', 'SW-A-SW-D', 'SW-B-SW-C']);
    // The two that were drawn are the same two, where they were.
    expect(page('Core').nodes.filter((n) => ['n1', 'n2'].includes(n.id)).map((n) => [n.id, n.position])).toEqual(was);
    // Asked again, there is nothing left to draw and no step is taken.
    const again = await carryOut(request('draw_discovery', { run: 'c1', runKind: 'crawl' }));
    expect(again.ok).toBe(true);
    expect(again.text).toContain('already shows all of it; nothing was changed.');
    expect(s().past).toHaveLength(1);
    // What the run read carries the run's own time, not the time it was drawn.
    expect(page('Core').nodes.map((n) => data(n).inventory?.collectedAt)).toEqual([1_700_000_000_000, 1_700_000_000_000, 1_700_000_000_000, 1_700_000_000_000]);
  });

  it('draws only what was named, and refuses a name the run does not hold', async () => {
    const answer = await carryOut(request('draw_discovery', { run: 'c1', runKind: 'crawl', only: ['SW-C', '192.0.2.14'], newPage: 'Two' }));
    expect(answer.ok, answer.text).toBe(true);
    expect(labels('Two')).toEqual(['SW-C', 'SW-D']);
    expect(cables('Two')).toEqual([]);
    const before = s().doc;
    const missing = await carryOut(request('draw_discovery', { run: 'c1', runKind: 'crawl', only: ['SW-Z'], newPage: 'None' }));
    expect(missing.ok).toBe(false);
    expect(missing.text).toContain('Run c1 does not hold "SW-Z"');
    expect(s().doc).toBe(before);
  });

  it('says so when the run cannot be read', async () => {
    vi.spyOn(ipc, 'crawlRunResult').mockRejectedValue(new Error('no such run'));
    const answer = await carryOut(request('draw_discovery', { run: 'c9', runKind: 'crawl' }));
    expect(answer).toEqual({ ok: false, text: 'Run c9 could not be read: no such run' });
  });
});
