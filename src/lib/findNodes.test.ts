import { describe, expect, it } from 'vitest';

import { deviceSerials, findNodes, matchNodes } from './findNodes';
import type { TopoNode } from '../state/store';

const device = (id: string, label: string, over: Record<string, unknown> = {}): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x: 0, y: 0 },
    data: {
      label,
      deviceType: 'generic',
      tags: [],
      addresses: [],
      locked: false,
      maintenance: false,
      showDetails: true,
      ...over,
    },
  }) as TopoNode;

const withAddress = (id: string, label: string, ip: string) =>
  device(id, label, { addresses: [{ id: 'a', label: 'Mgmt', address: ip, isPrimary: true }] });

/** The matches alone, for the checks that do not care how many were cut. */
const found = (nodes: TopoNode[], query: string, limit?: number) => findNodes(nodes, query, limit).matches;

describe('findNodes', () => {
  it('finds a device by part of its name', () => {
    const nodes = [device('1', 'CORE-SW-01'), device('2', 'ACC-SW-14')];
    expect(found(nodes, 'core').map((m) => m.id)).toEqual(['1']);
  });

  it('finds one by address, which is often what is in someone’s head', () => {
    const nodes = [withAddress('1', 'CORE-SW-01', '192.0.2.77')];
    const hits = found(nodes, '2.77');
    expect(hits[0]!.id).toBe('1');
    expect(hits[0]!.matchedOn).toBe('address');
  });

  it('finds one by an address that is not its primary, and says which', () => {
    const nodes = [
      device('1', 'CORE-SW', {
        addresses: [
          { id: 'a', label: 'Loopback0', address: '192.0.2.1', isPrimary: true },
          { id: 'b', label: 'Vlan30', address: '198.51.100.1', isPrimary: false },
        ],
      }),
    ];
    const hit = found(nodes, '198.51.100')[0]!;
    expect(hit).toMatchObject({ id: '1', matchedOn: 'address', detail: '198.51.100.1' });
    // Asked by what both share, the primary is the one shown.
    expect(found(nodes, '.1')[0]).toMatchObject({ matchedOn: 'address', detail: '192.0.2.1' });
  });

  it('finds one by its hostname or by what reverse DNS calls it', () => {
    const nodes = [
      device('1', 'Core switch', { hostname: 'core-sw-01' }),
      device('2', 'Printer', { dnsName: 'prn-2.example.net' }),
    ];
    expect(found(nodes, 'core-sw')[0]).toMatchObject({ id: '1', matchedOn: 'hostname', detail: 'core-sw-01' });
    expect(found(nodes, 'example.net')[0]).toMatchObject({ id: '2', matchedOn: 'hostname', detail: 'prn-2.example.net' });
  });

  it('finds one by its MAC, however the MAC was typed', () => {
    const nodes = [
      device('1', 'Printer', { mac: '00:00:5e:00:53:01' }),
      device('2', 'Switch', { chassisMac: '0000.5e00.53aa' }),
    ];
    expect(found(nodes, '00:00:5e:00:53:01')[0]).toMatchObject({ id: '1', matchedOn: 'mac' });
    expect(found(nodes, '0000.5e00.5301').map((m) => m.id)).toEqual(['1']);
    expect(found(nodes, '00-00-5E-00-53-AA').map((m) => m.id)).toEqual(['2']);
    expect(found(nodes, '5e0053').map((m) => m.id)).toEqual(['1', '2']);
  });

  it('finds one by its serial, and a stack by any member’s', () => {
    const nodes = [
      device('1', 'ACC-SW-14', { serial: 'TEST0001AAA' }),
      device('2', 'STACK-1', { stackKind: 'StackWise', stackMembers: '1 active TEST0002BBB\n2 standby TEST0003CCC' }),
    ];
    expect(found(nodes, 'test0001')[0]).toMatchObject({ id: '1', matchedOn: 'serial', detail: 'TEST0001AAA' });
    expect(found(nodes, '0003ccc')[0]).toMatchObject({ id: '2', matchedOn: 'serial', detail: 'TEST0003CCC' });
    // A member's role is not a serial.
    expect(found(nodes, 'standby')).toEqual([]);
  });

  it('reads a device’s serials: its own, then each member’s', () => {
    expect(deviceSerials({ serial: ' TEST0001AAA ', stackMembers: '1 active TEST0002BBB\n2 standby\n3 member TEST0001AAA' }))
      .toEqual(['TEST0001AAA', 'TEST0002BBB']);
    expect(deviceSerials({})).toEqual([]);
  });

  it('puts an exact name first', () => {
    // Typing a full hostname means that device, not the six that contain it.
    const nodes = [device('1', 'SW-1-EXTRA'), device('2', 'SW-1'), device('3', 'OLD-SW-1-B')];
    expect(found(nodes, 'sw-1')[0]!.id).toBe('2');
  });

  it('prefers a prefix over a match buried in the middle', () => {
    const nodes = [device('1', 'OLD-CORE-SW'), device('2', 'CORE-SW-02')];
    expect(found(nodes, 'core')[0]!.id).toBe('2');
  });

  it('matches a model or a tag when the name says nothing', () => {
    const nodes = [
      device('1', 'Unnamed', { model: 'WS-C2960CX-8PC-L' }),
      device('2', 'Other', { tags: ['site-b', 'edge'] }),
    ];
    expect(found(nodes, '2960')[0]!.matchedOn).toBe('model');
    expect(found(nodes, 'site-b')[0]!.matchedOn).toBe('tag');
  });

  it('searches notes, and says which line matched', () => {
    const note = {
      id: 'n',
      type: 'note',
      position: { x: 0, y: 0 },
      data: { title: 'Rollback', body: 'step one\nrestore the core config\nstep three' },
    } as unknown as TopoNode;
    const hit = found([note], 'restore')[0]!;
    expect(hit.matchedOn).toBe('note');
    expect(hit.detail).toBe('restore the core config');
  });

  it('returns nothing for an empty query rather than everything', () => {
    // A search box that shows the whole diagram the moment it is focused is
    // noise, not a result.
    expect(findNodes([device('1', 'CORE-SW')], '')).toEqual({ matches: [], more: 0 });
    expect(findNodes([device('1', 'CORE-SW')], '   ')).toEqual({ matches: [], more: 0 });
  });

  it('ignores case', () => {
    expect(found([device('1', 'Core-SW')], 'CORE')).toHaveLength(1);
  });

  it('caps how many it returns, and says how many it left out', () => {
    const many = Array.from({ length: 50 }, (_, i) => device(String(i), `SW-${i}`));
    const { matches, more } = findNodes(many, 'sw', 5);
    expect(matches).toHaveLength(5);
    expect(more).toBe(45);
    expect(findNodes(many.slice(0, 5), 'sw', 5).more).toBe(0);
  });

  it('ranks before it cuts, so an exact name late on the page is still first', () => {
    // Thirty names that contain the text come before the one that is the text.
    const nodes = [
      ...Array.from({ length: 30 }, (_, i) => device(`m${i}`, `OLD-SW-1-${i}`)),
      device('exact', 'SW-1'),
      device('prefix', 'SW-1-B'),
    ];
    const { matches, more } = findNodes(nodes, 'sw-1');
    expect(matches).toHaveLength(20);
    expect(matches[0]!.id).toBe('exact');
    expect(matches[1]!.id).toBe('prefix');
    expect(more).toBe(12);
  });

  it('gives every match, ranked, when nothing cuts the list', () => {
    const many = Array.from({ length: 250 }, (_, i) => device(String(i), `SW-${i}`));
    expect(matchNodes(many, 'sw')).toHaveLength(250);
    expect(matchNodes(many, '')).toEqual([]);
  });
});
