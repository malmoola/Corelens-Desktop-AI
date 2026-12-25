/**
 * A device's neighbours against the project, and onto the page.
 *
 * Every name, address, serial and MAC here is invented.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { t } from '../i18n';
import { neighbourRows, planNeighbours, spotsAround, withKnownBundles } from './deviceNeighbours';
import { ipc, type DeviceNeighbours, type Neighbor } from './ipc';
import { emptyDocument, useStore, type ProjectDocument, type TopoEdge, type TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

const device = (id: string, label: string, x: number, y: number, address = '', over: Record<string, unknown> = {}) =>
  ({
    id, type: 'device', position: { x, y }, width: 176, height: 96,
    data: { label, deviceType: 'access-switch', tags: [], addresses: address ? [{ id: `${id}-a`, label: 'Mgmt', address, isPrimary: true }] : [], locked: false, maintenance: false, showDetails: true, ...over },
  }) as unknown as TopoNode;

const link = (id: string, source: string, target: string, sourcePortLabel = '', targetPortLabel = '') =>
  ({ id, source, target, type: 'live', data: { sourcePortLabel, targetPortLabel, label: '', enabled: true, maintenance: false, healthRule: { type: 'both-endpoints' } } }) as unknown as TopoEdge;

const heard = (name: string, local: string, remote: string, address = '', over: Partial<Neighbor> = {}): Neighbor => ({
  deviceId: name, shortName: name, addresses: address ? [{ ip: address, interface: null, isManagement: true }] : [],
  localInterface: local, remoteInterface: remote, platform: 'EX-2400', serial: null, capabilities: ['Switch'], version: null,
  class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null, ...over,
});

const reading = (neighbors: Neighbor[], portChannels: DeviceNeighbours['portChannels'] = []) => ({ neighbors, portChannels });

/** A core switch with one access switch drawn and linked, a second page holding a firewall. */
function project(): ProjectDocument {
  const doc = emptyDocument();
  const first = doc.pages[0]!;
  return {
    ...doc,
    pages: [
      {
        ...first,
        nodes: [device('core', 'CORE-A', 400, 300, '192.0.2.1'), device('acc1', 'ACC-1', 400, 620, '192.0.2.11')] as never,
        edges: [link('e1', 'core', 'acc1', 'Gi1/0/1', 'Gi0/48')] as never,
      },
      {
        ...first, id: 'page-2', name: 'Edge',
        nodes: [device('fw', 'EDGE-FW', 0, 0, '192.0.2.254', { deviceType: 'firewall', sshCredentialId: 'cred-fw', groupId: 'g1', rackU: 12, vendor: 'Contoso' })] as never,
        edges: [],
      },
    ],
  };
}

const said = [
  heard('ACC-1.example.test', 'GigabitEthernet1/0/1', 'GigabitEthernet0/48', '192.0.2.11'),
  heard('acc-1', 'GigabitEthernet1/0/2', 'GigabitEthernet0/47', '192.0.2.11', { discoveredBy: 'lldp' }),
  heard('ACC-2', 'GigabitEthernet1/0/10', 'GigabitEthernet0/48', '192.0.2.12'),
  heard('edge-fw-renamed', 'TenGigabitEthernet1/1/1', 'port1', '192.0.2.254', { class: 'firewall', platform: 'FW-60' }),
  // Not something CDP or LLDP said.
  heard('ROUTED-PEER', 'Vlan900', 'Vlan900', '192.0.2.200', { discoveredBy: 'subnet' }),
  // The same cable again, as the other protocol's table has it.
  heard('ACC-2', 'Gi1/0/10', 'Gi0/48', '192.0.2.12', { discoveredBy: 'lldp' }),
];

describe('a device\'s neighbours, listed against the project', () => {
  it('says where the project already has each one, one row a cable', () => {
    const doc = project();
    const rows = neighbourRows(doc, doc.pages[0]!.id, 'core', reading(said));
    expect(rows.map((r) => [r.localPort, r.name, r.remotePort, r.address, r.protocol, r.place, r.linked])).toEqual([
      ['GigabitEthernet1/0/1', 'ACC-1.example.test', 'GigabitEthernet0/48', '192.0.2.11', 'cdp', 'thisPage', true],
      ['GigabitEthernet1/0/2', 'acc-1', 'GigabitEthernet0/47', '192.0.2.11', 'lldp', 'thisPage', false],
      ['GigabitEthernet1/0/10', 'ACC-2', 'GigabitEthernet0/48', '192.0.2.12', 'cdp', 'nowhere', false],
      ['TenGigabitEthernet1/1/1', 'edge-fw-renamed', 'port1', '192.0.2.254', 'cdp', 'otherPage', false],
    ]);
    // Shown as the device it is, under the name it is drawn by.
    expect(rows[0]).toMatchObject({ nodeId: 'acc1', drawnAs: 'ACC-1' });
    expect(rows[3]).toMatchObject({ nodeId: 'fw', drawnAs: 'EDGE-FW', pageName: 'Edge' });
    expect(rows[2]!.nodeId).toBeUndefined();
    expect(new Set(rows.map((r) => r.key)).size).toBe(rows.length);
  });

  it('knows a cable drawn from the other end, and one drawn as its bundle', () => {
    const doc = project();
    const pageId = doc.pages[0]!.id;
    doc.pages[0]!.edges = [link('e1', 'acc1', 'core', 'Gi0/48', 'Gi1/0/1'), link('e2', 'core', 'acc1', 'Po7', 'Po1')] as never;
    const rows = neighbourRows(doc, pageId, 'core', reading(
      [said[0]!, heard('ACC-1', 'Gi1/0/5', 'Gi0/45', '192.0.2.11'), heard('ACC-1', 'Gi1/0/6', 'Gi0/46', '192.0.2.11'), heard('ACC-1', 'Gi1/0/9', 'Gi0/40', '192.0.2.11')],
      [{ name: 'Po7', protocol: 'LACP', members: ['Gi1/0/5', 'Gi1/0/6'] }],
    ));
    expect(rows.map((r) => [r.localPort, r.linked])).toEqual([
      ['GigabitEthernet1/0/1', true],
      ['Gi1/0/5', true],
      ['Gi1/0/6', true],
      ['Gi1/0/9', false],
    ]);
  });

  it('is empty for a page or a reading that holds nothing', () => {
    const doc = project();
    expect(neighbourRows(doc, 'no-such-page', 'core', reading(said))).toEqual([]);
    expect(neighbourRows(doc, doc.pages[0]!.id, 'core', reading([]))).toEqual([]);
  });
});

describe('the ticked neighbours onto the page', () => {
  const plan = (doc: ProjectDocument, keys: string[] | 'all', from = reading(said), nodeId = 'core') => {
    const pageId = doc.pages[0]!.id;
    const rows = neighbourRows(doc, pageId, nodeId, from);
    const ticked = new Set(keys === 'all' ? rows.map((r) => r.key) : keys);
    return { rows, ...planNeighbours({ doc, pageId, nodeId, reading: from, ticked, projectId: 'p1' }) };
  };
  const nodesOf = (p: { changes: { addNodes?: TopoNode[] }[] }) => p.changes.flatMap((c) => c.addNodes ?? []);
  const edgesOf = (p: { changes: { addEdges?: TopoEdge[] }[] }) => p.changes.flatMap((c) => c.addEdges ?? []);
  const ports = (e: TopoEdge, from: string) => {
    const d = e.data as LinkData;
    return e.source === from ? [d.sourcePortLabel, d.targetPortLabel] : [d.targetPortLabel, d.sourcePortLabel];
  };

  it('adds a device the project does not hold, linked with the port at each end', () => {
    const doc = project();
    const p = plan(doc, ['Gi1/0/10|acc-2|Gi0/48']);
    expect(p.devices).toBe(1);
    expect(p.links).toBe(1);
    const [added] = nodesOf(p);
    const d = added!.data as DeviceNodeData;
    expect(d.label).toBe('ACC-2');
    expect(d.addresses?.[0]?.address).toBe('192.0.2.12');
    expect(d.model).toBe('EX-2400');
    const [cable] = edgesOf(p);
    expect([cable!.source, cable!.target].sort()).toEqual([added!.id, 'core'].sort());
    expect(ports(cable!, 'core')).toEqual(['Gi1/0/10', 'Gi0/48']);
    // Additions only: nothing drawn is patched or removed.
    expect(p.changes.every((c) => c.kind === 'added' && !c.patch && !c.removeNodeIds && !c.removeEdgeIds)).toBe(true);
  });

  it('draws a link, not a second device, to a neighbour already on the page', () => {
    const doc = project();
    const p = plan(doc, ['Gi1/0/2|acc-1|Gi0/47']);
    expect(p.devices).toBe(0);
    expect(p.links).toBe(1);
    const [cable] = edgesOf(p);
    expect([cable!.source, cable!.target].sort()).toEqual(['acc1', 'core']);
    expect(ports(cable!, 'core')).toEqual(['Gi1/0/2', 'Gi0/47']);
  });

  it('leaves out a cable that is already a link, and a row that is not ticked', () => {
    const doc = project();
    expect(plan(doc, ['Gi1/0/1|acc-1.example.test|Gi0/48'])).toMatchObject({ changes: [], devices: 0, links: 0 });
    expect(plan(doc, [])).toMatchObject({ changes: [], devices: 0, links: 0 });
  });

  it('draws a device held on another page as that device, not as the report of it', () => {
    const doc = project();
    const p = plan(doc, ['Te1/1/1|edge-fw-renamed|port1']);
    expect(p.devices).toBe(1);
    const [added] = nodesOf(p);
    const d = added!.data as DeviceNodeData & Record<string, unknown>;
    // The project's own name, glyph, address and login for it.
    expect(d.label).toBe('EDGE-FW');
    expect(d.deviceType).toBe('firewall');
    expect(d.sshCredentialId).toBe('cred-fw');
    expect(d.vendor).toBe('Contoso');
    expect(d.addresses?.[0]?.address).toBe('192.0.2.254');
    // A drawing of its own: a new id, and no place in the other page's group or rack.
    expect(added!.id).not.toBe('fw');
    expect(d.groupId).toBeUndefined();
    expect(d.rackU).toBeUndefined();
    expect(ports(edgesOf(p)[0]!, 'core')).toEqual(['Te1/1/1', 'port1']);
    // The other page is not touched.
    expect(doc.pages[1]!.nodes).toHaveLength(1);
  });

  it('draws a device locked on another page free to move here, and leaves that one locked', () => {
    const doc = project();
    doc.pages[1]!.nodes = (doc.pages[1]!.nodes as TopoNode[]).map((n) => ({ ...n, data: { ...n.data, locked: true } })) as never;
    const p = plan(doc, ['Te1/1/1|edge-fw-renamed|port1']);
    const [added] = nodesOf(p);
    expect((added!.data as DeviceNodeData).label).toBe('EDGE-FW');
    expect((added!.data as DeviceNodeData).locked).toBeFalsy();
    expect((doc.pages[1]!.nodes[0]!.data as DeviceNodeData).locked).toBe(true);
  });

  it('places what it adds round the device, clear of everything drawn', () => {
    const doc = project();
    const many = Array.from({ length: 14 }, (_, i) => heard(`LEAF-${i + 1}`, `Gi1/0/${20 + i}`, 'Gi0/1', `198.51.100.${i + 1}`));
    const p = plan(doc, 'all', reading(many));
    const added = nodesOf(p);
    expect(added).toHaveLength(14);
    const core = doc.pages[0]!.nodes.find((n) => n.id === 'core')!;
    const centre = { x: core.position.x + 88, y: core.position.y + 48 };
    const all = [...(doc.pages[0]!.nodes as TopoNode[]), ...added];
    for (const n of added) {
      // Stored at the size the page draws it: here, a symbol.
      expect([n.width, n.height]).toEqual([76, 76]);
      const far = Math.hypot(n.position.x + 38 - centre.x, n.position.y + 38 - centre.y);
      // Within the second ring, and never on the device.
      expect(far).toBeGreaterThan(200);
      expect(far).toBeLessThan(900);
      for (const other of all) {
        if (other.id === n.id) continue;
        // Each in its own box, with clear space round it.
        const w = other.width ?? 176;
        const h = other.height ?? 96;
        const apartX = other.position.x - n.position.x >= 76 + 40 || n.position.x - other.position.x >= w + 40;
        const apartY = other.position.y - n.position.y >= 76 + 40 || n.position.y - other.position.y >= h + 40;
        expect(apartX || apartY, `${(n.data as DeviceNodeData).label} over ${(other.data as DeviceNodeData).label}`).toBe(true);
      }
    }
    // The first one goes where a person would put it: straight below, past
    // the access switch already there.
    expect(added[0]!.position.x).toBeGreaterThan(core.position.x - 400);
  });

  it('links to the device asked, not to another drawn under the same name', () => {
    const doc = project();
    doc.pages[0]!.nodes = [device('twin', 'CORE-A', 1200, 300), ...(doc.pages[0]!.nodes as TopoNode[]), device('twin2', 'CORE-A', 1500, 300)] as never;
    const p = plan(doc, ['Gi1/0/10|acc-2|Gi0/48']);
    const [cable] = edgesOf(p);
    expect([cable!.source, cable!.target]).toContain('core');
    expect([cable!.source, cable!.target]).not.toContain('twin');
    expect([cable!.source, cable!.target]).not.toContain('twin2');
  });

  it('links to a neighbour on the page that shares an address or a MAC with the device asked, and draws no second one', () => {
    const rows2 = (id: string, list: string[]) => list.map((address, i) => ({ id: `${id}-a${i}`, label: 'Mgmt', address, isPrimary: i === 0 }));
    const onto = (nodes: TopoNode[], from: ReturnType<typeof reading>) => {
      const base = emptyDocument();
      const doc: ProjectDocument = { ...base, pages: [{ ...base.pages[0]!, nodes: nodes as never, edges: [] }] };
      return plan(doc, 'all', from, 'a');
    };
    // A redundant pair: each lists its own address and the gateway address they share.
    const pairA = device('a', 'CORE-1', 0, 0, '', { addresses: rows2('a', ['192.0.2.1', '192.0.2.254']) });
    const pairB = device('b', 'CORE-2', 400, 0, '', { addresses: rows2('b', ['192.0.2.2', '192.0.2.254']) });
    const cases: [string, TopoNode[], ReturnType<typeof reading>][] = [
      ['a shared address', [pairA, pairB], reading([heard('CORE-2', 'Ethernet1/1', 'Ethernet1/1', '192.0.2.2')])],
      ['a shared address, the device asked second on the page', [pairB, pairA], reading([heard('CORE-2', 'Ethernet1/1', 'Ethernet1/1', '192.0.2.2')])],
      ['the neighbour heard at the shared address', [pairA, pairB], reading([heard('CORE-2', 'Ethernet1/1', 'Ethernet1/1', '192.0.2.254')])],
      [
        'a shared MAC',
        [device('a', 'FW-1', 0, 0, '192.0.2.1', { mac: '00:00:5e:00:53:01' }), device('b', 'FW-2', 400, 0, '192.0.2.2', { mac: '00:00:5e:00:53:01' })],
        reading([heard('FW-2', 'port1', 'port1', '192.0.2.2')]),
      ],
    ];
    for (const [what, nodes, from] of cases) {
      const p = onto(nodes, from);
      expect(p.rows.map((r) => [r.place, r.nodeId]), what).toEqual([['thisPage', 'b']]);
      expect([p.devices, p.links], what).toEqual([0, 1]);
      const [cable] = edgesOf(p);
      expect([cable!.source, cable!.target].sort(), what).toEqual(['a', 'b']);
    }
  });

  it('draws two cables of one bundle as the one link a crawl draws', () => {
    const doc = project();
    const bundled = reading(
      [heard('DIST-9', 'Gi1/0/30', 'Gi1/0/1', '192.0.2.30'), heard('DIST-9', 'Gi1/0/31', 'Gi1/0/2', '192.0.2.30')],
      [{ name: 'Po30', protocol: 'LACP', members: ['Gi1/0/30', 'Gi1/0/31'] }],
    );
    const p = plan(doc, 'all', bundled);
    expect(p.devices).toBe(1);
    expect(p.links).toBe(1);
    expect(ports(edgesOf(p)[0]!, 'core')[0]).toBe('Po30');
    // Without the bundle, each cable is a link of its own.
    const apart = plan(doc, 'all', reading(bundled.neighbors));
    expect(apart.links).toBe(2);
    expect(edgesOf(apart).map((e) => ports(e, 'core')).sort()).toEqual([['Gi1/0/30', 'Gi1/0/1'], ['Gi1/0/31', 'Gi1/0/2']]);
  });

  it('plans nothing for a node that is not a device on that page', () => {
    const doc = project();
    expect(plan(doc, 'all', reading(said), 'fw').changes).toEqual([]);
  });
});

describe('a neighbour the project holds on a page drawn the other way', () => {
  it('is stored at the size this page draws its devices, and at its own where both pages draw them alike', () => {
    for (const [here, there, size] of [['glyph', 'card', [76, 76]], ['card', 'glyph', [176, 96]], ['card', 'card', [200, 120]]] as const) {
      const doc = project();
      doc.pages.forEach((p, i) => {
        p.canvas = { ...p.canvas, nodeStyle: i ? there : here };
      });
      const other = doc.pages[1]!.nodes as TopoNode[];
      doc.pages[1]!.nodes = other.map((n) => ({ ...n, ...(there === 'glyph' ? { width: 76, height: 76 } : { width: 200, height: 120 }) })) as never;
      const rows = neighbourRows(doc, doc.pages[0]!.id, 'core', reading(said));
      const plan = planNeighbours({ doc, pageId: doc.pages[0]!.id, nodeId: 'core', reading: reading(said), ticked: new Set(rows.map((r) => r.key)), projectId: 'p' });
      const fw = plan.changes.flatMap((c) => c.addNodes ?? []).find((n) => (n.data as DeviceNodeData).label === 'EDGE-FW')!;
      expect([fw.width, fw.height], `${here} page, held on a ${there} page`).toEqual(size);
    }
  });
});

describe('a reading taken from the device now', () => {
  const po = { name: 'Po30', protocol: 'LACP', members: ['Gi1/0/30', 'Gi1/0/31'] };
  const gone = { name: 'Po9', protocol: 'LACP', members: ['Gi1/0/40'] };
  const live = reading([heard('DIST-9', 'GigabitEthernet1/0/30', 'Gi1/0/1'), heard('DIST-9', 'GigabitEthernet1/0/31', 'Gi1/0/2')]);

  it('keeps the bundles the newest run knew for the ports it still hears a neighbour on', () => {
    expect(withKnownBundles(live, reading([], [po, gone])).portChannels).toEqual([po]);
    // So a bundle's link already drawn is known for both of its cables.
    const doc = project();
    doc.pages[0]!.nodes = [...(doc.pages[0]!.nodes as TopoNode[]), device('dist9', 'DIST-9', 900, 300)] as never;
    doc.pages[0]!.edges = [link('b1', 'core', 'dist9', 'Po30', 'Po1')] as never;
    const pageId = doc.pages[0]!.id;
    expect(neighbourRows(doc, pageId, 'core', live).map((r) => r.linked)).toEqual([false, false]);
    expect(neighbourRows(doc, pageId, 'core', withKnownBundles(live, reading([], [po]))).map((r) => r.linked)).toEqual([true, true]);
  });

  it('is left as it is with bundles of its own, or with no earlier reading', () => {
    const own = reading(live.neighbors, [{ name: 'Po31', protocol: 'LACP', members: ['Gi1/0/30'] }]);
    expect(withKnownBundles(own, reading([], [po]))).toBe(own);
    expect(withKnownBundles(live, null)).toBe(live);
    expect(withKnownBundles(live, reading([], [gone]))).toBe(live);
  });
});

describe('spots round a device', () => {
  it('start straight below it and never land on what is there', () => {
    const centre = device('c', 'C', 0, 0);
    const below = { x: -100, y: 200, w: 400, h: 200 };
    const free = spotsAround(centre, [], 3, { w: 176, h: 96 });
    expect(free[0]).toEqual({ x: 0, y: 280 });
    const blocked = spotsAround(centre, [below], 3, { w: 176, h: 96 });
    expect(blocked).toHaveLength(3);
    for (const s of blocked) expect(s.x + 176 + 40 <= below.x || s.x >= below.x + below.w + 40 || s.y + 96 + 40 <= below.y || s.y >= below.y + below.h + 40).toBe(true);
  });
});

describe('adding the neighbours in the store', () => {
  const meta = { id: 'p-neigh', name: 'Site', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 1, updatedAt: 1, archived: false };
  const s = () => useStore.getState();
  const planned = () => {
    const doc = s().doc;
    const pageId = doc.pages[0]!.id;
    const from = reading(said);
    const ticked = new Set(neighbourRows(doc, pageId, 'core', from).map((r) => r.key));
    return planNeighbours({ doc, pageId, nodeId: 'core', reading: from, ticked, projectId: meta.id });
  };

  beforeEach(() => {
    vi.spyOn(ipc, 'saveProject').mockResolvedValue(null);
    vi.spyOn(ipc, 'listProjects').mockResolvedValue([]);
    vi.spyOn(ipc, 'listProjectFolders').mockResolvedValue({ folders: [], placement: {} });
    useStore.setState({ viewOnly: false, meta, doc: project(), dirty: false, past: [], future: [], statusMessage: null });
  });
  afterEach(() => {
    useStore.setState({ viewOnly: false, meta: null, dirty: false, past: [], future: [] });
    vi.restoreAllMocks();
  });

  it('is one undo step for every device and link', () => {
    const before = s().doc.pages[0]!;
    const p = planned();
    expect([p.devices, p.links]).toEqual([2, 3]);
    s().applyCrawlChanges(p.changes, t('neighbours.undo'));
    const after = s().doc.pages[0]!;
    expect(after.nodes).toHaveLength(before.nodes.length + 2);
    expect(after.edges).toHaveLength(before.edges.length + 3);
    // What was drawn is where it was, as it was.
    for (const n of before.nodes) expect(after.nodes.find((x) => x.id === n.id)).toEqual(n);
    // No check was added for anything.
    expect(s().doc.probes).toEqual([]);
    expect(s().past).toHaveLength(1);
    s().undo();
    expect(s().doc.pages[0]!.nodes).toEqual(before.nodes);
    expect(s().doc.pages[0]!.edges).toEqual(before.edges);
    // Asked again once they are drawn, there is nothing left to add.
    s().redo();
    expect(planned()).toMatchObject({ devices: 0, links: 0 });
  });

  it('is written to the page the neighbours were asked on, whichever page is in front by then', () => {
    const pageId = s().doc.pages[0]!.id;
    const from = reading([heard('ACC-2', 'GigabitEthernet1/0/10', 'GigabitEthernet0/48', '192.0.2.12')]);
    const before = s().doc;
    // While the list is open, something else brings the other page in front.
    s().setActivePage('page-2');
    expect(s().doc.activePageId).toBe('page-2');
    const ticked = new Set(neighbourRows(s().doc, pageId, 'core', from).map((r) => r.key));
    const p = planNeighbours({ doc: s().doc, pageId, nodeId: 'core', reading: from, ticked, projectId: meta.id });
    expect([p.devices, p.links]).toEqual([1, 1]);
    const written = s().applyCrawlChanges(p.changes, t('neighbours.undo'), pageId);
    // What was written is what is reported: one device and its link.
    expect([written.added.length, written.links]).toEqual([1, 1]);
    const [asked, other] = s().doc.pages;
    expect(asked!.nodes).toHaveLength(before.pages[0]!.nodes.length + 1);
    expect(asked!.edges).toHaveLength(before.pages[0]!.edges.length + 1);
    const cable = asked!.edges[asked!.edges.length - 1]!;
    expect([cable.source, cable.target]).toContain('core');
    expect(other!.nodes).toEqual(before.pages[1]!.nodes);
    expect(other!.edges).toEqual(before.pages[1]!.edges);
    // One undo step takes it back from the page it went to.
    s().undo();
    expect(s().doc.pages[0]!.nodes).toEqual(before.pages[0]!.nodes);
  });

  it('is refused in view only, and the page says why', async () => {
    const p = planned();
    await s().setViewOnly(true);
    const doc = s().doc;
    s().applyCrawlChanges(p.changes, t('neighbours.undo'));
    expect(s().doc).toBe(doc);
    expect(s().past).toHaveLength(0);
    expect(s().statusMessage).toBe(t('licence.viewOnly.refused'));
  });
});
