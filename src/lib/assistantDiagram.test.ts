import { describe, expect, it } from 'vitest';
import { planEdit, type EditArgs, type EditPlan } from './assistantDiagram';
import { knownDevices } from './deviceNames';
import { newPage } from './pages';
import type { ProjectDocument, TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData, Probe } from '../types/domain';

// Invented names, documentation-range addresses and MACs.

let made = 0;
const uid = () => `x${++made}`;

const device = (id: string, label: string, deviceType: string, address: string | null, more: Record<string, unknown> = {}): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x: 200 * Number(id.replace(/\D/g, '') || 1), y: 100 },
    width: 76,
    height: 76,
    data: {
      label,
      deviceType,
      tags: [],
      addresses: address ? [{ id: `a-${id}`, label: 'Management', address, isPrimary: true }] : [],
      ...more,
    },
  }) as unknown as TopoNode;

const link = (id: string, source: string, target: string, sourcePortLabel = '', targetPortLabel = ''): TopoEdge =>
  ({ id, source, target, type: 'live', data: { sourcePortLabel, targetPortLabel, label: '', enabled: true, maintenance: false } }) as TopoEdge;

const probe = (id: string, objectId: string, objectKind: 'node' | 'edge' = 'node'): Probe =>
  ({ id, projectId: 'p', objectKind, objectId, name: id, kind: 'icmp', target: '192.0.2.1', intervalSeconds: 60, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2 }) as unknown as Probe;

/** Three switches on the first page, two of them with a saved login. */
function project(): ProjectDocument {
  const core = newPage('Core', 'p1');
  core.nodes = [
    device('n1', 'SW-A', 'access-switch', '192.0.2.11', { sshCredentialId: 'cred-1', hostname: 'sw-a.example.test', groupId: 'g1', rackU: 4, placedBy: 'hand' }),
    device('n2', 'SW-B', 'access-switch', '192.0.2.12', { sshCredentialId: 'cred-1' }),
    device('n3', 'SW-C', 'access-switch', '192.0.2.13', { inventory: { collectedAt: 1 } }),
    device('n4', 'PC-9', 'endpoint', '198.51.100.9'),
  ];
  core.edges = [link('e1', 'n1', 'n2', 'Te1/1/1', 'Te1/1/1'), link('e2', 'n2', 'n3')];
  return { pages: [core], activePageId: 'p1', probes: [probe('pr1', 'n1'), probe('pr2', 'e1', 'edge')] };
}

const done = (plan: EditPlan) => {
  if (!plan.ok) throw new Error(plan.problems.join(' | '));
  return plan;
};
const refused = (plan: EditPlan) => {
  if (plan.ok) throw new Error(`not refused: ${plan.summary}`);
  return plan.problems.join(' | ');
};
const pageOf = (doc: ProjectDocument, name: string) => doc.pages.find((p) => p.name === name)!;
const labels = (nodes: TopoNode[]) => nodes.map((n) => (n.data as DeviceNodeData).label);
const data = (n: TopoNode) => n.data as DeviceNodeData;
const ports = (e: TopoEdge) => [(e.data as LinkData).sourcePortLabel, (e.data as LinkData).targetPortLabel];

/** Seven servers found on three switches, drawn on a new page. */
const SERVERS: EditArgs = {
  newPage: 'Servers',
  place: ['SW-A', 'SW-B', 'SW-C'],
  add: [1, 2, 3, 4, 5, 6, 7].map((i) => ({ name: `SRV-${i}`, kind: 'server', address: `198.51.100.2${i}`, mac: `02:00:5e:00:53:0${i}` })),
  connect: [1, 2, 3, 4, 5, 6, 7].map((i) => ({ a: `SRV-${i}`, aPort: 'eth0', b: ['SW-A', 'SW-B', 'SW-C'][i % 3]!, bPort: `Gi1/0/${i}` })),
};

describe('a page drawn from one call', () => {
  it('holds the project\'s own switches, the servers added and each link with its port at both ends', () => {
    const before = project();
    const plan = done(planEdit(before, SERVERS, { 'SW-A': 'n1', 'SW-B': 'n2', 'SW-C': 'n3' }, uid));
    expect(plan.newPage).toBe(true);
    expect(plan.counts).toEqual({ placed: 3, added: 7, links: 7, removed: 0 });
    expect(plan.doc.activePageId).toBe(plan.pageId);
    const page = pageOf(plan.doc, 'Servers');
    expect(page.nodes).toHaveLength(10);
    expect(page.edges).toHaveLength(7);

    // The switches are the project's devices drawn again, not look-alikes:
    // every field of the original, under an id of their own.
    const swA = page.nodes.find((n) => data(n).label === 'SW-A')!;
    expect(swA.id).not.toBe('n1');
    expect(data(swA)).toMatchObject({ sshCredentialId: 'cred-1', hostname: 'sw-a.example.test', deviceType: 'access-switch' });
    expect(data(swA).addresses[0]!.address).toBe('192.0.2.11');
    expect(data(swA)).not.toHaveProperty('groupId');
    expect(data(swA)).not.toHaveProperty('rackU');
    // ... and to everything that asks by name they are one device on two pages.
    const sw = knownDevices(plan.doc).find((d) => d.drawings.some((x) => x.node.id === 'n1'))!;
    expect(sw.drawings.map((x) => x.pageName)).toEqual(['Core', 'Servers']);
    expect(knownDevices(plan.doc)).toHaveLength(4 + 7);

    const srv = page.nodes.find((n) => data(n).label === 'SRV-4')!;
    expect(data(srv)).toMatchObject({ deviceType: 'server', mac: '02:00:5e:00:53:04', discoveredVia: 'Assistant', switchPort: 'SW-B Gi1/0/4' });
    expect(data(srv).addresses).toMatchObject([{ address: '198.51.100.24', isPrimary: true }]);
    const cable = page.edges.find((e) => e.source === srv.id)!;
    expect(ports(cable)).toEqual(['eth0', 'Gi1/0/4']);
    expect(data(page.nodes.find((n) => n.id === cable.target)!).label).toBe('SW-B');
    expect((cable.data as LinkData).pathType).toBe('bezier');

    // Laid out: a switch above the servers on it, nothing on top of anything.
    expect(srv.position.y).toBeGreaterThan(page.nodes.find((n) => n.id === cable.target)!.position.y);
    const at = new Set(page.nodes.map((n) => `${n.position.x},${n.position.y}`));
    expect(at.size).toBe(10);

    // The page that was there is the same object: the canvas redraws nothing of it.
    expect(plan.doc.pages[0]).toBe(before.pages[0]);
    expect(plan.doc.probes).toBe(before.probes);
    expect(plan.summary).toContain('Page "Servers" (new, now in front): placed 3 devices of the project, added 7, drew 7 links, removed 0.');
    expect(plan.summary).toContain('Undo in Corelens takes all of it back as one step.');
  });

  it('gives a locked device a place of its own on the new page, free to move, and leaves the original locked', () => {
    const before = project();
    before.pages[0]!.nodes = before.pages[0]!.nodes.map((n) => (n.id === 'n1' || n.id === 'n2' ? ({ ...n, data: { ...n.data, locked: true } } as TopoNode) : n));
    const plan = done(planEdit(before, { newPage: 'Locked', place: ['SW-A', 'SW-B', 'SW-C'], add: [{ name: 'SRV-1', kind: 'server', address: '198.51.100.21' }], connect: [{ a: 'SRV-1', b: 'SW-A', bPort: 'Gi1/0/1' }] }, {}, uid));
    const page = pageOf(plan.doc, 'Locked');
    expect(page.nodes).toHaveLength(4);
    for (const n of page.nodes) {
      expect(data(n).locked, data(n).label).toBeFalsy();
      expect(n.position, data(n).label).not.toEqual({ x: 0, y: 0 });
      for (const other of page.nodes) {
        if (other.id === n.id) continue;
        const apart = Math.abs(n.position.x - other.position.x) >= 76 || Math.abs(n.position.y - other.position.y) >= 76;
        expect(apart, `${data(n).label} over ${data(other).label}`).toBe(true);
      }
    }
    // The originals are as they were.
    const core = pageOf(plan.doc, 'Core');
    expect(core.nodes.filter((n) => data(n).locked).map((n) => n.id)).toEqual(['n1', 'n2']);
    expect(core.nodes).toEqual(before.pages[0]!.nodes);
  });

  it('gives a new page a free name when the one asked for is taken', () => {
    const plan = done(planEdit(project(), { newPage: 'Core', place: ['SW-A'] }, {}, uid));
    expect(plan.pageName).not.toBe('Core');
    expect(plan.doc.pages.map((p) => p.name)).toEqual(['Core', plan.pageName]);
  });

  it('changes nothing when one name is wrong, and says which', () => {
    const before = project();
    const why = refused(planEdit(before, { ...SERVERS, place: ['SW-A', 'SW-Z', 'SW-C'] }, {}, uid));
    expect(why).toContain('Not devices of this project: "SW-Z" (closest: SW-A, SW-B, SW-C)');
    // A device named for adding is told to be placed.
    expect(refused(planEdit(before, { newPage: 'x', add: [{ name: 'SW-A' }] }, {}, uid))).toContain('"SW-A" is already a device of this project');
    expect(refused(planEdit(before, { newPage: 'x', add: [{ name: 'Other', address: '192.0.2.12' }] }, {}, uid))).toContain('the project already has 192.0.2.12 as "SW-B"');
    expect(refused(planEdit(before, { newPage: 'x', add: [{ name: 'Other', address: 'not-an-address' }] }, {}, uid))).toContain('is not an IP address');
    expect(refused(planEdit(before, { diagramPage: 'Attic', place: ['SW-A'] }, {}, uid))).toContain('no page called "Attic". Its pages: "Core"');
  });

  it('takes the name the other tools resolved, where the page would not know it', () => {
    // A hostname only discovery knows: the backend says which drawing it is.
    const plan = done(planEdit(project(), { newPage: 'One', place: ['access-a'] }, { 'access-a': 'n1' }, uid));
    expect(labels(pageOf(plan.doc, 'One').nodes)).toEqual(['SW-A']);
  });
});

describe('an edit of a page that is there', () => {
  const withServers = () => done(planEdit(project(), SERVERS, {}, uid)).doc;

  it('places a device once, and a second call for it changes nothing', () => {
    const doc = withServers();
    const again = done(planEdit(doc, { diagramPage: 'Servers', place: ['SW-A', '192.0.2.12'] }, {}, uid));
    expect(again.counts.placed).toBe(0);
    expect(pageOf(again.doc, 'Servers').nodes).toHaveLength(10);
    expect(again.summary).toContain('Already on the page: SW-A, SW-B.');
    // Nothing to write, so no step that Undo would take back to no effect.
    expect(again.changed).toBe(false);
    expect(again.doc).toBe(doc);
  });

  it('draws a link once, and gives ports to one drawn without them', () => {
    const doc = project();
    const same = done(planEdit(doc, { connect: [{ a: 'SW-B', aPort: 'te1/1/1', b: 'SW-A', bPort: 'Te1/1/1' }] }, {}, uid));
    expect(same.counts.links).toBe(0);
    expect(same.changed).toBe(false);
    expect(same.doc.pages[0]!.edges).toHaveLength(2);
    expect(same.summary).toContain('1 link was already drawn.');

    // e2 runs SW-B to SW-C with no ports; named from the other end, each
    // port lands at its own end.
    const ported = done(planEdit(doc, { connect: [{ a: 'SW-C', aPort: 'Gi1/0/48', b: 'SW-B', bPort: 'Gi1/0/47' }] }, {}, uid));
    const e2 = ported.doc.pages[0]!.edges.find((e) => e.id === 'e2')!;
    expect(ports(e2)).toEqual(['Gi1/0/47', 'Gi1/0/48']);
    expect(ported.doc.pages[0]!.edges).toHaveLength(2);

    // A second cable between the same two, on other ports, is another link.
    const second = done(planEdit(doc, { connect: [{ a: 'SW-A', aPort: 'Te1/1/2', b: 'SW-B', bPort: 'Te1/1/2' }] }, {}, uid));
    expect(second.counts.links).toBe(1);
    expect(second.doc.pages[0]!.edges).toHaveLength(3);
    expect(refused(planEdit(doc, { connect: [{ a: 'SW-A', b: '192.0.2.11' }] }, {}, uid))).toContain('both names mean the same device');
  });

  it('adds beside what is there without moving it', () => {
    const doc = project();
    const plan = done(planEdit(doc, { add: [{ name: 'SRV-9', kind: 'server' }], connect: [{ a: 'SRV-9', aPort: 'eth0', b: 'SW-C', bPort: 'Gi1/0/9' }] }, {}, uid));
    const page = plan.doc.pages[0]!;
    for (const was of doc.pages[0]!.nodes) expect(page.nodes.find((n) => n.id === was.id)).toBe(was);
    const srv = page.nodes.find((n) => data(n).label === 'SRV-9')!;
    const swC = page.nodes.find((n) => n.id === 'n3')!;
    expect(srv.position.y).toBeGreaterThan(swC.position.y + 76);
    expect(plan.summary).toContain('nothing else moved');
  });

  it('keeps only what is named on a page the assistant made, with one call', () => {
    const doc = withServers();
    const plan = done(planEdit(doc, { diagramPage: 'Servers', keepOnly: ['SW-A', 'SRV-3', 'SRV-6'] }, {}, uid));
    const page = pageOf(plan.doc, 'Servers');
    expect(labels(page.nodes).sort()).toEqual(['SRV-3', 'SRV-6', 'SW-A']);
    expect(page.edges).toHaveLength(2);
    expect(plan.counts.removed).toBe(7);
    // The switches taken off are still devices of the project, on their own page.
    expect(labels(plan.doc.pages[0]!.nodes)).toEqual(['SW-A', 'SW-B', 'SW-C', 'PC-9']);
    expect(plan.doc.pages[0]).toBe(doc.pages[0]);
  });

  it('does not delete a device from the project by taking it off its only page', () => {
    const doc = project();
    const why = refused(planEdit(doc, { keepOnly: ['SW-C'] }, {}, uid));
    expect(why).toContain('"SW-A", "SW-B" are drawn only on page "Core" and hold a saved login, a check or what discovery read');
    expect(why).toContain('even_if_last');
    // What holds nothing of the kind goes without being asked twice.
    const plain = done(planEdit(doc, { remove: ['PC-9'] }, {}, uid));
    expect(labels(plain.doc.pages[0]!.nodes)).toEqual(['SW-A', 'SW-B', 'SW-C']);
    // Asked to delete, it goes, with its links and the checks on both.
    const gone = done(planEdit(doc, { remove: ['SW-A'], evenIfLast: true }, {}, uid));
    expect(labels(gone.doc.pages[0]!.nodes)).toEqual(['SW-B', 'SW-C', 'PC-9']);
    expect(gone.doc.pages[0]!.edges.map((e) => e.id)).toEqual(['e2']);
    expect(gone.doc.probes).toEqual([]);
    expect(refused(planEdit(doc, { remove: ['SRV-1'] }, {}, uid))).toContain('Not devices of this project: "SRV-1"');
  });

  it('does not delete what the engineer\'s own Delete keeps, or what holds more than a login', () => {
    // One page: a core, a device read over SNMP only, a locked one, one
    // with the engineer's notes, comments and an attachment, one whose only
    // check is on its link, and one that holds nothing.
    const core = newPage('Core', 'p1');
    core.nodes = [
      device('n1', 'CORE-1', 'core-switch', '192.0.2.1', { sshCredentialId: 'cred-1' }),
      device('n2', 'UPS-1', 'generic', '192.0.2.2', { snmpCredentialId: 'snmp-1' }),
      device('n3', 'FW-LOCKED', 'firewall', '192.0.2.3', { locked: true }),
      device('n4', 'OLD-RTR', 'router', '192.0.2.4', { notes: 'Decommission after the move.' }),
      device('n5', 'PBX', 'generic', '192.0.2.5', { comments: [{ id: 'c1' }] }),
      device('n6', 'NAS', 'server', '192.0.2.6', { attachments: [{ id: 'a1', label: 'manual', path: 'manual.pdf' }] }),
      device('n7', 'AP-7', 'access-point', '192.0.2.7'),
      device('n8', 'PC-8', 'endpoint', '192.0.2.8'),
    ];
    core.edges = [link('e1', 'n1', 'n7', 'Gi1/0/7', 'eth0')];
    const doc: ProjectDocument = { pages: [core], activePageId: 'p1', probes: [probe('pr1', 'e1', 'edge')] };

    const why = refused(planEdit(doc, { keepOnly: ['CORE-1'] }, {}, uid));
    // Each is caught: the SNMP login, the notes, the comments, the
    // attachment and the check on the link.
    expect(why).toContain('"UPS-1", "OLD-RTR", "PBX", "NAS", "AP-7" are drawn only on page "Core"');
    expect(why).toContain('even_if_last');
    // Every device that would leave the project is named, not only those.
    expect(why).toContain('This call would also delete "PC-8" from the project');
    expect(why).not.toContain('FW-LOCKED');

    // Asked to delete: everything goes but the locked device, and the
    // answer says what left the project and what stayed.
    const plan = done(planEdit(doc, { keepOnly: ['CORE-1'], evenIfLast: true }, {}, uid));
    expect(labels(plan.doc.pages[0]!.nodes)).toEqual(['CORE-1', 'FW-LOCKED']);
    expect(plan.counts.removed).toBe(6);
    expect(plan.summary).toContain('removed 6.');
    expect(plan.summary).toContain('6 devices left the project, not only the page: "UPS-1", "OLD-RTR", "PBX", "NAS", "AP-7", "PC-8".');
    expect(plan.summary).toContain('1 check on what went was removed with it.');
    expect(plan.summary).toContain('Locked, so left in place: "FW-LOCKED".');
    expect(plan.doc.probes).toEqual([]);

    // Named outright, a locked device still stays, and nothing changes.
    const kept = done(planEdit(doc, { remove: ['FW-LOCKED'], evenIfLast: true }, {}, uid));
    expect(kept.changed).toBe(false);
    expect(kept.doc).toBe(doc);
    expect(kept.summary).toContain('Locked, so left in place: "FW-LOCKED".');

    // A device that only left the page is not said to have left the project.
    const two = withServers();
    const off = done(planEdit(two, { diagramPage: 'Servers', remove: ['SW-B'] }, {}, uid));
    expect(off.summary).not.toContain('left the project');
  });

  it('keeps a device\'s checks when one of its two drawings is taken off', () => {
    const doc = withServers();
    // Taking SW-A off the page it was first drawn on leaves it on Servers.
    const plan = done(planEdit(doc, { diagramPage: 'Core', remove: ['SW-A'] }, {}, uid));
    const left = pageOf(plan.doc, 'Servers').nodes.find((n) => data(n).label === 'SW-A')!;
    expect(plan.doc.probes.map((p) => [p.id, p.objectId])).toEqual([['pr1', left.id]]);
    expect(refused(planEdit(doc, { diagramPage: 'Servers', remove: ['PC-9'] }, {}, uid))).toContain('Not on page "Servers": "PC-9"');
  });

  it('renames the page, and refuses a name another page has', () => {
    const doc = withServers();
    const plan = done(planEdit(doc, { diagramPage: 'Servers', renameTo: 'Server ports' }, {}, uid));
    expect(plan.doc.pages.map((p) => p.name)).toEqual(['Core', 'Server ports']);
    expect(refused(planEdit(doc, { diagramPage: 'Servers', renameTo: 'core' }, {}, uid))).toContain('Another page is already called "core"');
  });

  it('lays out a locked device it has just placed, and leaves one that was locked there', () => {
    const doc = withServers();
    doc.pages[0]!.nodes = doc.pages[0]!.nodes.map((n) => (n.id === 'n4' ? ({ ...n, data: { ...n.data, locked: true } } as TopoNode) : n));
    const servers = pageOf(doc, 'Servers');
    const kept = servers.nodes.find((n) => data(n).label === 'SW-B')!;
    servers.nodes = servers.nodes.map((n) => (n.id === kept.id ? ({ ...n, data: { ...n.data, locked: true } } as TopoNode) : n));
    const plan = done(planEdit(doc, { diagramPage: 'Servers', place: ['PC-9'], arrange: 'layers' }, {}, uid));
    const page = pageOf(plan.doc, 'Servers');
    const pc = page.nodes.find((n) => data(n).label === 'PC-9')!;
    expect(data(pc).locked).toBeFalsy();
    expect(pc.position).not.toEqual({ x: 0, y: 0 });
    const still = page.nodes.find((n) => n.id === kept.id)!;
    expect(data(still).locked).toBe(true);
    expect(still.position).toEqual(kept.position);
  });

  it('lays the whole page out when asked, leaving what was placed by hand', () => {
    const doc = project();
    const plan = done(planEdit(doc, { arrange: 'layers' }, {}, uid));
    const page = plan.doc.pages[0]!;
    expect(page.nodes.find((n) => n.id === 'n1')!.position).toEqual(doc.pages[0]!.nodes[0]!.position);
    expect(page.nodes.filter((n, i) => n.position.x !== doc.pages[0]!.nodes[i]!.position.x || n.position.y !== doc.pages[0]!.nodes[i]!.position.y).length).toBeGreaterThan(0);
    expect(plan.summary).toMatch(/Arranged in \d+ layers?\./);
  });
});
