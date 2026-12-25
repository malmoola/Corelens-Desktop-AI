import { describe, expect, it } from 'vitest';

import type { ProjectDocument, TopoNode } from '../state/store';
import { DEVICE_LABEL, PALETTE_GROUPS } from '../components/icons';
import { GUIDE_STEPS } from './guide';
import { SAMPLES } from './samples';
import { fuzzyScore, search, searchAll, searchIndex } from './search';

const dev = (id: string, data: Record<string, unknown>) =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { deviceType: 'core-switch', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...data } }) as unknown as TopoNode;

const doc = {
  activePageId: 'p1',
  pages: [
    {
      id: 'p1', name: 'Core', canvas: {},
      nodes: [
        dev('a', {
          label: 'CORE-SW1', role: 'Core', mac: '00:00:5e:00:53:01', hostname: 'core-sw1.example.test',
          serial: 'TEST0001AAA', stackMembers: '1 active TEST0001AAA\n2 standby TEST0002BBB',
          addresses: [{ id: '1', label: 'Management', address: '192.0.2.10', isPrimary: true }],
          inventory: {
            collectedAt: 0, ports: [{ port: 'Gi0/9', status: 'connected', mode: 'trunk' }],
            vlans: [{ id: 30, name: 'PRINTERS' }],
            routes: [
              { family: 4, prefix: '192.0.2.0/24', protocol: 'connected', nextHops: [], interface: 'Vlan1' },
              // The device's own address, as a platform lists it beside its subnet.
              { family: 4, prefix: '192.0.2.10/32', protocol: 'connected', nextHops: [], interface: 'Vlan1' },
              { family: 6, prefix: '2001:db8::/64', protocol: 'connected', nextHops: [], interface: 'Vlan1' },
              { family: 6, prefix: '2001:db8::10/128', protocol: 'connected', nextHops: [], interface: 'Vlan1' },
            ],
            spanningTree: [],
          },
        }),
        { id: 'n', type: 'note', position: { x: 0, y: 0 }, data: { title: 'Change window', body: 'Saturday' } } as unknown as TopoNode,
      ],
      edges: [{ id: 'e', source: 'a', target: 'b', data: { sourcePortLabel: 'Gi0/1', targetPortLabel: 'Gi1/0/48' } }],
    },
    { id: 'p2', name: 'Branch', canvas: {}, nodes: [dev('b', { label: 'ACC-SW7' })], edges: [] },
  ],
  probes: [{ id: 'pr', objectId: 'a', name: 'Management', kind: 'icmp', target: '192.0.2.10' }],
} as unknown as ProjectDocument;

describe('searching a project', () => {
  const index = searchIndex(doc, [{ type: 'firewall', label: 'Firewall' }]);

  it('indexes devices on every page and what is known about them', () => {
    const kinds = new Set(index.map((i) => i.kind));
    expect([...kinds].sort()).toEqual(['address', 'device', 'hostname', 'mac', 'note', 'port', 'probe', 'serial', 'shape', 'subnet', 'vlan']);
    expect(index.find((i) => i.text === 'ACC-SW7')).toMatchObject({ pageId: 'p2', detail: ' · Branch' });
    expect(index.filter((i) => i.kind === 'port').map((i) => i.text)).toEqual(['CORE-SW1 Gi0/9', 'CORE-SW1 Gi0/1', 'ACC-SW7 Gi1/0/48']);
  });

  it('lists the subnets a device is on, and not its own address as one', () => {
    expect(index.filter((i) => i.kind === 'subnet').map((i) => i.text)).toEqual(['192.0.2.0/24', '2001:db8::/64']);
    expect(search(index, '192.0.2.10').filter((i) => i.kind !== 'probe').map((i) => i.kind)).toEqual(['address']);
  });

  it('finds by initials, fragments of an address and a MAC without its punctuation', () => {
    expect(search(index, 'csw1')[0]!.text).toBe('CORE-SW1');
    expect(search(index, 'acc sw7')[0]!.text).toBe('ACC-SW7');
    expect(search(index, '0.2.10')[0]).toMatchObject({ kind: 'address', text: '192.0.2.10' });
    expect(search(index, '5e0053')[0]).toMatchObject({ kind: 'mac', nodeId: 'a' });
    expect(search(index, 'printers')[0]).toMatchObject({ kind: 'vlan', text: 'VLAN 30 PRINTERS' });
    expect(search(index, '192.0.2.0/24')[0]).toMatchObject({ kind: 'subnet' });
    expect(search(index, 'fire')[0]).toMatchObject({ kind: 'shape', shape: 'firewall' });
    expect(search(index, 'zzz')).toEqual([]);
  });

  it('finds a device by the model and the role shown beside its name, after what is called so', () => {
    const models = searchIndex({ ...doc, pages: [{ ...doc.pages[0]!, nodes: [
      dev('m1', { label: 'ACC-2', role: 'Access', model: 'C9200-48P' }), dev('m2', { label: 'ACC-1', role: 'Access', model: 'C9200-24T' }),
      dev('m3', { label: 'C9200-SPARE', model: 'C1000-8T' }), dev('m4', { label: 'EDGE', model: 'C8300' }),
    ], edges: [] }], probes: [] } as unknown as ProjectDocument);
    const names = (q: string) => search(models, q).map((x) => x.text);
    expect(names('C9200')).toEqual(['C9200-SPARE', 'ACC-1', 'ACC-2']);
    expect(names('c920048')).toEqual(['ACC-2']);
    expect(names('access')).toEqual(['ACC-1', 'ACC-2']);
    // Its letters scattered over a model are no match.
    expect(names('cp')).not.toContain('ACC-2');
  });

  it('finds a device by its serial, and a stack by a member’s', () => {
    expect(index.filter((i) => i.kind === 'serial').map((i) => i.text)).toEqual(['TEST0001AAA', 'TEST0002BBB']);
    expect(search(index, 'TEST0001AAA')[0]).toMatchObject({ kind: 'serial', nodeId: 'a', pageId: 'p1' });
    expect(search(index, 'test0002')[0]).toMatchObject({ kind: 'serial', text: 'TEST0002BBB', nodeId: 'a' });
    expect(search(index, 'kind:serial').map((i) => i.text)).toEqual(['TEST0001AAA', 'TEST0002BBB']);
  });

  it('ranks an exact name above a prefix above a fragment above scattered letters', () => {
    const scores = ([['core-sw1', 'core-sw1'], ['core', 'core-sw1'], ['e-sw', 'core-sw1'], ['cw', 'core-sw1']] as const).map(([q, t]) => fuzzyScore(q, t));
    expect(scores[0]).toBeGreaterThan(scores[1]!);
    expect(scores[1]).toBeGreaterThan(scores[2]!);
    expect(scores[2]).toBeGreaterThan(scores[3]!);
    expect(fuzzyScore('xy', 'core')).toBeNull();
  });
});

describe('what comes first', () => {
  const page = (nodes: TopoNode[]) => ({ activePageId: 'p', pages: [{ id: 'p', name: 'Page 1', canvas: {}, nodes, edges: [] }], probes: [] }) as unknown as ProjectDocument;
  const shapes = [{ type: 'access-switch', label: 'Access switch' }, { type: 'core-switch', label: 'Core switch' }, { type: 'router', label: 'Router' }];

  it('is a device that matches, before a shape to add of the very words typed', () => {
    const index = searchIndex(page([dev('a', { label: 'Access switch 1' })]), shapes);
    for (const typed of ['acc sw', 'access switch', 'Access switch']) {
      expect(search(index, typed)[0], typed).toMatchObject({ kind: 'device', text: 'Access switch 1' });
      expect(search(index, typed).at(-1), typed).toMatchObject({ kind: 'shape', shape: 'access-switch' });
    }
  });

  it('is the device the guided sample’s own step says to look for', () => {
    const step = GUIDE_STEPS.find((g) => g.id === 'search')!;
    const typed = /type "([^"]+)"/.exec(step.detail)![1]!;
    const sample = SAMPLES.find((s) => /Guided tour/.test(s.name))!.build();
    const every = [...new Set(PALETTE_GROUPS.flatMap((g) => g.items))].map((type) => ({ type, label: DEVICE_LABEL[type] }));
    expect(search(searchIndex(sample, every), typed)[0]).toMatchObject({ kind: 'device', text: 'Access switch 1' });
  });

  it('is every name that holds the typed text, before one that only holds its letters', () => {
    const name = (site: string, n: number) => `XQ-S04-BLDG03-${site}-IDF3-IDF-A${n}-ACCESS-SWITCH`;
    const index = searchIndex(page([
      dev('far', { label: `${name('FLOOR01', 1)}-05` }),
      ...[1, 2, 3].map((n) => dev(`near${n}`, { label: name('FLOOR05', n) })),
    ]), shapes);
    const found = search(index, 'S04-BLDG03-FLOOR05').map((i) => i.nodeId);
    expect(found.slice(0, 3).sort()).toEqual(['near1', 'near2', 'near3']);
    expect(found.indexOf('far')).toBe(3);
  });

  it('is a shape whose name was typed, before a drawn name that only has its letters', () => {
    const more = [...shapes, { type: 'ups', label: 'UPS' }, { type: 'cloud', label: 'Cloud' }, { type: 'pdu', label: 'PDU' }];
    const index = searchIndex(page(['UPLINK-SW1', 'CLT-OUTDOOR-1', 'P1-DC-UPLINK'].map((label) => dev(label, { label }))), more);
    for (const [typed, near] of [['ups', 'UPLINK-SW1'], ['cloud', 'CLT-OUTDOOR-1'], ['pdu', 'P1-DC-UPLINK']] as const) {
      const found = search(index, typed);
      expect(found[0], typed).toMatchObject({ kind: 'shape', shape: typed });
      expect(found.map((i) => i.text), typed).toContain(near);
    }
    // With a drawn name that holds it, that one is first.
    expect(search([...index, ...searchIndex(page([dev('u', { label: 'DC1-UPS-A' })]))], 'ups').slice(0, 2).map((i) => i.text)).toEqual(['DC1-UPS-A', 'UPS']);
  });

  it('scores the letters of a long text below the text itself, however many run on', () => {
    const long = 'abcdefghijklmnopqrstuvwxyz0123456789';
    // All but the last letter in one run, which used to outscore everything.
    const scattered = fuzzyScore(long, `${long.slice(0, -1)} zz 9`)!;
    expect(scattered).toBeLessThan(fuzzyScore(long, `${'x'.repeat(200)}${long}`)!);
    expect(fuzzyScore(long, `${'x'.repeat(200)}${long}`)!).toBeLessThan(fuzzyScore(long, `${long}${'x'.repeat(200)}`)!);
    expect(fuzzyScore(long, `${long}${'x'.repeat(200)}`)!).toBeLessThan(fuzzyScore(long, long)!);
  });

  it('is every device whose name holds it before the checks and ports called by those names, and says how many there are', () => {
    // Names of several lengths: a check on the shortest scores over the
    // longest device.
    const names = Array.from({ length: 28 }, (_, i) => `XQ-HQ-FLOOR05-${i % 2 ? 'ACCESS-SWITCH-STACK' : 'AP'}-${i}`);
    const floor = page(names.map((label, i) => dev(`f${i}`, { label })));
    const index = searchIndex({ ...floor, probes: names.map((_, i) => ({ id: `p${i}`, objectId: `f${i}`, name: 'TCP', kind: 'tcp', target: '192.0.2.1' })) } as never, shapes);
    const { items, total } = searchAll(index, 'FLOOR05');
    expect(items.slice(0, 28).every((i) => i.kind === 'device')).toBe(true);
    expect(items).toHaveLength(40);
    expect(total).toBe(56);
    // The one typed whole is first, whatever it is.
    expect(search(index, `${names[0]} — TCP`)[0]).toMatchObject({ kind: 'probe' });
  });

  it('still offers the shape at the end of a list too long to show', () => {
    const index = searchIndex(page(Array.from({ length: 90 }, (_, i) => dev(`r${i}`, { label: `Router ${i}` }))), shapes);
    const found = search(index, 'router');
    expect(found).toHaveLength(40);
    expect(found[0]!.kind).toBe('device');
    expect(found.at(-1)).toMatchObject({ kind: 'shape', shape: 'router' });
  });
});
