import { describe, expect, it } from 'vitest';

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
});
