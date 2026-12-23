import { describe, expect, it } from 'vitest';

import { t } from '../i18n';
import { reconcile } from './reconcile';
import { buildTopology } from './topology';
import type { CrawledDevice } from './ipc';
import type { DeviceNodeData } from '../types/domain';

/** A switch a discovery logged in to and read in full. */
const read = (
  hostname: string,
  address: string,
  serial: string,
  interfaces: [string, string][],
): CrawledDevice =>
  ({
    hostname,
    serial,
    address,
    addresses: interfaces.map(([name, ip]) => ({ ip, interface: name, isManagement: ip === address })),
    probeTarget: address,
    class: 'switch',
    platform: null,
    version: null,
    neighbors: [],
    hops: 0,
    reachedBy: 'ssh',
    attached: [],
  }) as CrawledDevice;

/**
 * A project drawn while the two switches of a redundant pair were taken
 * for one device: one entry under the first switch's name, managed on the
 * first's address, listing the addresses and the serials of both.
 */
const drawnAsOne = (serial: string) => ({
  id: 'pair',
  type: 'device',
  position: { x: 400, y: 300 },
  data: {
    label: 'CORE-A',
    hostname: 'CORE-A',
    deviceType: 'core-switch',
    tags: ['discovered'],
    serial,
    addresses: [
      { id: 'a1', label: 'mgmt0', address: '192.0.2.11', isPrimary: true },
      { id: 'a2', label: 'Vlan10', address: '10.10.10.2', isPrimary: false },
      { id: 'a3', label: 'Vlan10', address: '10.10.10.1', isPrimary: false },
      { id: 'a4', label: 'mgmt0', address: '192.0.2.12', isPrimary: false },
      { id: 'a5', label: 'Vlan10', address: '10.10.10.3', isPrimary: false },
      { id: 'a6', label: 'Out of band', address: '198.51.100.7', isPrimary: false },
    ],
    locked: false,
    maintenance: false,
    showDetails: true,
  } as DeviceNodeData,
});

/** The pair as a discovery now reads it: two switches, each with its own
 *  serial and addresses, and one address (10.10.10.1) both hold. */
const pair = () => ({
  devices: [
    read('CORE-A', '192.0.2.11', 'FAKECHASSA1', [
      ['mgmt0', '192.0.2.11'],
      ['Vlan10', '10.10.10.2'],
      ['Vlan10', '10.10.10.1'],
    ]),
    read('CORE-B', '192.0.2.12', 'FAKECHASSB1', [
      ['mgmt0', '192.0.2.12'],
      ['Vlan10', '10.10.10.3'],
      ['Vlan10', '10.10.10.1'],
    ]),
  ],
  notVisited: [],
});

const addressesOf = (data: Partial<DeviceNodeData> | undefined) => (data?.addresses ?? []).map((a) => a.address);

describe('a redundant pair once drawn as one device, discovered again', () => {
  for (const [what, serial] of [
    ['both serials', 'FAKECHASSA1, FAKECHASSB1'],
    ['the second switch\u2019s serial alone', 'FAKECHASSB1'],
    ['a serial of a part both list', 'FAKEFEX0101'],
  ] as const) {
    it(`gives the second switch an entry of its own (the entry held ${what})`, () => {
      const drawn = drawnAsOne(serial);
      const t = buildTopology(pair(), 'p', { existingNodes: [drawn as never] });

      // The second switch is a device of its own, at its own address.
      expect(t.nodes).toHaveLength(1);
      const second = t.nodes[0]!.data as DeviceNodeData;
      expect(second.label).toBe('CORE-B');
      expect(second.serial).toBe('FAKECHASSB1');
      expect(second.addresses?.find((a) => a.isPrimary)?.address).toBe('192.0.2.12');

      // The entry that stood for both is the first switch now: what this
      // run read on the second switch and not on the first is taken off
      // it. The address both hold stays, and so does one nobody read on
      // either, which somebody typed.
      const patch = t.updated.find((u) => u.id === 'pair')?.data;
      expect(addressesOf(patch)).toEqual(['192.0.2.11', '10.10.10.2', '10.10.10.1', '198.51.100.7']);
      expect(patch?.addresses?.find((a) => a.isPrimary)?.address).toBe('192.0.2.11');
      expect(patch?.serial?.split(', ')).toContain('FAKECHASSA1');
      expect(patch?.serial?.split(', ')).not.toContain('FAKECHASSB1');
    });
  }

  it('leaves an entry its addresses when the device was read in part', () => {
    const src = pair();
    src.devices[0] = { ...src.devices[0]!, incomplete: { reason: 'time-limit', notRead: ['show ip interface brief'] } } as CrawledDevice;
    const t = buildTopology(src, 'p', { existingNodes: [drawnAsOne('FAKECHASSA1') as never] });
    const patch = t.updated.find((u) => u.id === 'pair')?.data;
    // Nothing is taken off on the strength of a reading that was cut short.
    expect(patch?.addresses === undefined || addressesOf(patch).includes('10.10.10.3')).toBe(true);
  });

  it('leaves one device its addresses when another merely holds one of them', () => {
    // Two routers that are, and always were, two entries. A second address
    // typed onto the first is one the second reports as well as its own:
    // the first was not read on it, but the first reported no interface
    // addresses at all, so nothing is known against it.
    const first = {
      ...drawnAsOne('FAKECHASSA1'),
      data: { ...drawnAsOne('FAKECHASSA1').data, addresses: drawnAsOne('FAKECHASSA1').data.addresses!.slice(0, 5) },
    };
    const src = pair();
    src.devices[0] = { ...src.devices[0]!, addresses: [] };
    const t = buildTopology(src, 'p', { existingNodes: [first as never] });
    const patch = t.updated.find((u) => u.id === 'pair')?.data;
    expect(patch?.addresses === undefined || addressesOf(patch).includes('192.0.2.12')).toBe(true);
  });

  it('says in the review which addresses it takes off, and why', () => {
    const drawn = drawnAsOne('FAKECHASSA1, FAKECHASSB1');
    const src = pair();
    const topo = buildTopology(src, 'p', { existingNodes: [drawn as never] });
    const changes = reconcile({ page: { nodes: [drawn as never], edges: [] }, topo, devices: src.devices, inScope: null });
    const change = changes.find((c) => c.id === 'change:pair');
    expect(change?.details).toContain(t('reconcile.addressesTakenOff', { addresses: '192.0.2.12, 10.10.10.3' }));
  });
});

describe('an address a person typed onto a device, discovered again', () => {
  /** A firewall pair drawn as one device by hand: the active unit's
   *  address as its primary, and the standby unit's typed as a second row. */
  const drawnByHand = (rows: { id: string; label: string; address: string; isPrimary: boolean }[]) => ({
    id: 'fw',
    type: 'device',
    position: { x: 400, y: 300 },
    data: {
      label: 'EDGE-FW',
      deviceType: 'firewall',
      tags: [],
      addresses: rows,
      locked: false,
      maintenance: false,
      showDetails: true,
    } as DeviceNodeData,
  });
  /** Both units read whole, each at its own address. */
  const units = () => ({
    devices: [
      read('FW-A', '192.0.2.1', 'FAKEFWA0001', [
        ['mgmt', '192.0.2.1'],
        ['inside', '10.0.0.1'],
      ]),
      read('FW-B', '192.0.2.2', 'FAKEFWB0001', [
        ['mgmt', '192.0.2.2'],
        ['inside', '10.0.0.2'],
      ]),
    ],
    notVisited: [],
  });
  const primary = { id: 'a1', label: 'Management', address: '192.0.2.1', isPrimary: true };

  it('stays, under the label it was given, though the run read it on another device', () => {
    for (const hostname of [undefined, 'FW-A']) {
      const drawn = drawnByHand([primary, { id: 'a2', label: 'Standby unit', address: '192.0.2.2', isPrimary: false }]);
      if (hostname) drawn.data.hostname = hostname;
      const topo = buildTopology(units(), 'p', { existingNodes: [drawn as never] });
      // The standby unit is read as a device of its own.
      expect(topo.nodes.map((n) => (n.data as DeviceNodeData).label)).toEqual(['FW-B']);
      const patch = topo.updated.find((u) => u.id === 'fw')?.data;
      const rows = patch?.addresses ?? drawn.data.addresses!;
      expect(rows.find((a) => a.address === '192.0.2.2')).toEqual({ id: 'a2', label: 'Standby unit', address: '192.0.2.2', isPrimary: false });
      expect(rows.map((a) => a.address)).toEqual(['192.0.2.1', '192.0.2.2', '10.0.0.1']);
    }
  });

  it('stays under the label a new row starts with, and goes only under one a discovery gives', () => {
    const after = (label: string) => {
      const drawn = drawnByHand([primary, { id: 'a2', label, address: '192.0.2.2', isPrimary: false }]);
      const topo = buildTopology(units(), 'p', { existingNodes: [drawn as never] });
      return addressesOf(topo.updated.find((u) => u.id === 'fw')?.data ?? drawn.data);
    };
    // A row added in the inspector and never renamed.
    expect(after('Management')).toContain('192.0.2.2');
    expect(after('standby')).toContain('192.0.2.2');
    // The labels a discovery writes: the interface the other device has
    // the address on, or its stand-in where the interface was not named.
    expect(after('mgmt')).not.toContain('192.0.2.2');
    expect(after('Interface')).not.toContain('192.0.2.2');
    expect(after('Discovered')).not.toContain('192.0.2.2');
  });

  it('stays, whatever its label, while one of the device\'s checks is aimed at it', () => {
    const drawn = drawnByHand([primary, { id: 'a2', label: 'mgmt', address: '192.0.2.2', isPrimary: false }]);
    const check = (objectId: string, target: string) => ({ objectKind: 'node' as const, objectId, target });
    const kept = (checks: { objectKind: 'node' | 'edge'; objectId: string; target: string }[]) => {
      const topo = buildTopology(units(), 'p', { existingNodes: [drawn as never], checks });
      return addressesOf(topo.updated.find((u) => u.id === 'fw')?.data ?? drawn.data).includes('192.0.2.2');
    };
    expect(kept([])).toBe(false);
    expect(kept([check('fw', '192.0.2.2')])).toBe(true);
    expect(kept([check('fw', '192.0.2.2:443')])).toBe(true);
    expect(kept([check('fw', 'https://192.0.2.2/status')])).toBe(true);
    // A check of another device, or one aimed at another address, keeps nothing.
    expect(kept([check('other', '192.0.2.2')])).toBe(false);
    expect(kept([check('fw', '192.0.2.20')])).toBe(false);
    expect(kept([check('fw', '192.0.2.1')])).toBe(false);
  });
});
