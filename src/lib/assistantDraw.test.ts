/**
 * A discovery run drawn on a page at the assistant's asking.
 *
 * Every name and address here is invented.
 */
import { describe, expect, it } from 'vitest';

import { planDraw } from './assistantDraw';
import type { CrawledDevice } from './ipc';
import { newPage } from './pages';
import type { ProjectDocument, TopoNode } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

let made = 0;
const uid = () => `d${++made}`;

const drawn = (id: string, label: string, address: string, x: number, more: Record<string, unknown> = {}): TopoNode =>
  ({
    id, type: 'device', position: { x, y: 100 }, width: 76, height: 76,
    data: { label, deviceType: 'core-switch', tags: [], addresses: [{ id: `a-${id}`, label: 'Management', address, isPrimary: true }], ...more },
  }) as unknown as TopoNode;

const read = (hostname: string, address: string, neighbour?: { name: string; address: string }): CrawledDevice => ({
  hostname, address, addresses: [], probeTarget: address, class: 'switch', platform: null, serial: null, version: null,
  neighbors: neighbour
    ? [{
        deviceId: neighbour.name, shortName: neighbour.name, addresses: [{ ip: neighbour.address, interface: null, isManagement: true }],
        localInterface: 'Ethernet1/1', remoteInterface: 'Ethernet1/1', platform: null, serial: null, capabilities: ['Switch'], version: null,
        class: 'switch', discoveredBy: 'cdp', chassisId: null, vendor: null,
      }]
    : [],
  hops: 0, reachedBy: 'ssh', attached: [], portChannels: [],
});

const data = (n: TopoNode) => n.data as DeviceNodeData;

describe('a run drawn on a new page', () => {
  it('lays out a device the project holds locked on another page, free to move, and leaves that one locked', () => {
    const core = newPage('Core', 'p1');
    core.nodes = [drawn('n1', 'CORE-1', '192.0.2.1', 100, { locked: true, sshCredentialId: 'cred-1' }), drawn('n2', 'CORE-2', '192.0.2.2', 500, { locked: true })];
    const doc: ProjectDocument = { pages: [core], activePageId: 'p1', probes: [] };
    const source = { devices: [read('CORE-1', '192.0.2.1', { name: 'CORE-2', address: '192.0.2.2' }), read('CORE-2', '192.0.2.2', { name: 'CORE-1', address: '192.0.2.1' }), read('ACC-1', '192.0.2.11', { name: 'CORE-1', address: '192.0.2.1' })], notVisited: [] };
    const plan = planDraw(doc, source, { run: 'r1', runKind: 'crawl', newPage: 'Run' }, {}, 'p', uid);
    if (!plan.ok) throw new Error(plan.problems.join(' | '));
    const page = plan.doc.pages.find((p) => p.name === 'Run')!;
    expect(page.nodes.map((n) => data(n).label).sort()).toEqual(['ACC-1', 'CORE-1', 'CORE-2']);
    // The project's own device, with its login, in a drawing of its own.
    const one = page.nodes.find((n) => data(n).label === 'CORE-1')!;
    expect(data(one).sshCredentialId).toBe('cred-1');
    for (const n of page.nodes) {
      expect(data(n).locked, data(n).label).toBeFalsy();
      expect(data(n).placedBy, data(n).label).toBe('layout');
    }
    // The pair shares a tier, as a page laid out whole has it.
    const two = page.nodes.find((n) => data(n).label === 'CORE-2')!;
    expect(one.position.y).toBe(two.position.y);
    expect(plan.doc.pages[0]!.nodes).toEqual(core.nodes);
  });
});
