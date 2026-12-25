import { describe, expect, it } from 'vitest';

import type { TopoNode } from '../state/store';
import { connectOffers, RECENT_KEPT, recentFromSetting, recentToSetting, withRecent } from './connectAddresses';

const device = (id: string, label: string, address?: string): TopoNode =>
  ({
    id, type: 'device', position: { x: 0, y: 0 },
    data: { label, addresses: address ? [{ id: `${id}-a`, label: 'Management', address, isPrimary: true }] : [] },
  }) as unknown as TopoNode;

describe('the addresses the Connect form opened before', () => {
  it('puts the newest first, each once', () => {
    expect(withRecent(['192.0.2.1', '192.0.2.2'], '192.0.2.2')).toEqual(['192.0.2.2', '192.0.2.1']);
    expect(withRecent([], 'edge-sw.example.test')).toEqual(['edge-sw.example.test']);
  });

  it(`keeps at most ${RECENT_KEPT}, letting the oldest go`, () => {
    let list: string[] = [];
    for (let i = 1; i <= RECENT_KEPT + 5; i += 1) list = withRecent(list, `192.0.2.${i}`);
    expect(list).toHaveLength(RECENT_KEPT);
    expect(list[0]).toBe(`192.0.2.${RECENT_KEPT + 5}`);
    expect(list).not.toContain('192.0.2.1');
  });

  it('adds nothing the form would not dial: no user name, no port, no list', () => {
    expect(withRecent([], 'fake-user@192.0.2.1')).toEqual([]);
    expect(withRecent([], '192.0.2.1 192.0.2.2')).toEqual([]);
    expect(withRecent([], 'ssh://192.0.2.1')).toEqual([]);
    expect(withRecent([], '')).toEqual([]);
  });

  it('comes back from its setting as it was left, and drops anything that is not an address', () => {
    expect(recentFromSetting(recentToSetting(['192.0.2.1', '2001:db8::1']))).toEqual(['192.0.2.1', '2001:db8::1']);
    expect(recentFromSetting('["192.0.2.1","fake-user@192.0.2.2",{"password":"not-a-real-password"},"192.0.2.1",7]')).toEqual(['192.0.2.1']);
    expect(recentFromSetting('not json')).toEqual([]);
    expect(recentFromSetting(undefined)).toEqual([]);
    expect(recentToSetting([])).toBeNull();
  });
});

describe('what the address field offers', () => {
  it("offers the project's devices by name, then the earlier addresses no device has", () => {
    const nodes = [device('n1', 'LAB-SW-02', '192.0.2.12'), device('n2', 'LAB-CORE-01', '192.0.2.1'), device('n3', 'NO-ADDRESS')];
    expect(connectOffers(nodes, ['198.51.100.7', '192.0.2.12'], 'Connected to before')).toEqual([
      { address: '192.0.2.1', label: 'LAB-CORE-01' },
      { address: '192.0.2.12', label: 'LAB-SW-02' },
      { address: '198.51.100.7', label: 'Connected to before' },
    ]);
  });

  it('leaves out notes and an address the form would not dial', () => {
    const note = { id: 'x', type: 'note', position: { x: 0, y: 0 }, data: { text: '192.0.2.9' } } as unknown as TopoNode;
    expect(connectOffers([note, device('n1', 'ODD', 'not an address')], [], 'Connected to before')).toEqual([]);
  });
});
