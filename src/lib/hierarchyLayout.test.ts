import { describe, expect, it } from 'vitest';

import type { DeviceType } from '../types/domain';
import { tiersFor, type HierarchyEdge, type HierarchyNode } from './hierarchyLayout';

const node = (id: string, deviceType: DeviceType): HierarchyNode => ({ id, deviceType });
const edge = (source: string, target: string) => ({ source, target });

describe('tiersFor', () => {
  it('puts the internet above the edge, and the edge above the core', () => {
    const nodes = [node('net', 'internet'), node('fw', 'firewall'), node('core', 'core-switch'),
      node('acc', 'access-switch')];
    const t = tiersFor(nodes, [edge('net', 'fw'), edge('fw', 'core'), edge('core', 'acc')]);
    expect(t.get('net')).toBeLessThan(t.get('fw')!);
    expect(t.get('fw')).toBeLessThan(t.get('core')!);
    expect(t.get('core')).toBeLessThan(t.get('acc')!);
  });

  it('reads a device the type does not describe from what it plugs into', () => {
    // An imported shape, or anything left `generic`. The cabling is the only
    // thing that says where it belongs.
    const nodes = [node('core', 'core-switch'), node('mystery', 'generic')];
    const t = tiersFor(nodes, [edge('core', 'mystery')]);
    expect(t.get('mystery')).toBeGreaterThan(t.get('core')!);
  });

  it('resolves a chain of devices that none of the types describe', () => {
    const nodes = [node('core', 'core-switch'), node('a', 'generic'), node('b', 'generic')];
    const t = tiersFor(nodes, [edge('core', 'a'), edge('a', 'b')]);
    expect(t.get('a')).toBeGreaterThan(t.get('core')!);
    expect(t.get('b')).toBeGreaterThan(t.get('a')!);
  });

  it('sends an isolated unknown to the bottom rather than into the middle', () => {
    const nodes = [node('net', 'internet'), node('core', 'core-switch'), node('orphan', 'generic')];
    const t = tiersFor(nodes, [edge('net', 'core')]);
    expect(t.get('orphan')).toBeGreaterThan(t.get('core')!);
  });

  it('closes the gap a missing layer would leave', () => {
    // Internet straight to access switches, no firewall and no core. The
    // access switches belong directly under the internet, not four bands down
    // with empty space where the missing kit would have gone.
    const nodes = [node('net', 'internet'), node('a1', 'access-switch'), node('a2', 'access-switch')];
    const t = tiersFor(nodes, [edge('net', 'a1'), edge('net', 'a2')]);
    expect([...new Set(t.values())].sort()).toEqual([0, 1]);
  });
});

describe('a proven direction outranks the glyph', () => {
  const edgeWith = (source: string, target: string, direction: HierarchyEdge['direction']) => ({
    source,
    target,
    direction,
  });

  it('puts the way out above the device that forwards to it', () => {
    // Nothing here is typed: both are plain shapes, which is what a swept
    // host or an imported box actually is. The only evidence is that `acc`
    // sends traffic it has no other route for to `core`.
    const nodes = [node('acc', 'generic'), node('core', 'generic')];
    const tiers = tiersFor(nodes, [edgeWith('acc', 'core', 'forward')]);
    expect(tiers.get('core')!).toBeLessThan(tiers.get('acc')!);
  });

  it('reads a reverse direction the other way round', () => {
    const nodes = [node('a', 'generic'), node('b', 'generic')];
    const tiers = tiersFor(nodes, [edgeWith('a', 'b', 'reverse')]);
    expect(tiers.get('a')!).toBeLessThan(tiers.get('b')!);
  });

  it('beats the glyph where the two disagree', () => {
    // The heart of it. By type alone a core switch sits above an access
    // switch. But this "access switch" is the one the core forwards through
    // to reach the world — mislabelled, or a small site where the access
    // switch is the edge. The device's own routing is evidence; the glyph is
    // a guess, so the evidence wins.
    const nodes = [node('core', 'core-switch'), node('acc', 'access-switch')];
    const byTypeOnly = tiersFor(nodes, [{ source: 'core', target: 'acc' }]);
    expect(byTypeOnly.get('core')!).toBeLessThan(byTypeOnly.get('acc')!);

    const byEvidence = tiersFor(nodes, [edgeWith('core', 'acc', 'forward')]);
    expect(byEvidence.get('acc')!).toBeLessThan(byEvidence.get('core')!);
  });

  it('leaves an undirected link deciding nothing', () => {
    // Only a crawl that read a default route sets a direction. Everything
    // else must fall through to the rules that were already there.
    const nodes = [node('fw', 'firewall'), node('acc', 'access-switch')];
    const plain = tiersFor(nodes, [{ source: 'fw', target: 'acc' }]);
    const none = tiersFor(nodes, [edgeWith('fw', 'acc', 'none')]);
    const both = tiersFor(nodes, [edgeWith('fw', 'acc', 'both')]);
    expect(none).toEqual(plain);
    expect(both).toEqual(plain);
  });

  it('orders a whole path from the access layer out to the edge', () => {
    // host -> access -> distribution -> core -> firewall, each proven by its
    // own default route. This is the picture the layout exists to draw.
    const nodes = ['host', 'acc', 'dist', 'core', 'fw'].map((id) => node(id, 'generic'));
    const tiers = tiersFor(nodes, [
      edgeWith('host', 'acc', 'forward'),
      edgeWith('acc', 'dist', 'forward'),
      edgeWith('dist', 'core', 'forward'),
      edgeWith('core', 'fw', 'forward'),
    ]);
    const order = ['fw', 'core', 'dist', 'acc', 'host'].map((id) => tiers.get(id)!);
    expect(order).toEqual([...order].sort((a, b) => a - b));
    expect(new Set(order).size).toBe(5);
  });

  it('cannot be spun by directions that contradict each other', () => {
    // A ring of default routes is not something real hardware produces, and
    // it must not hang the layout if it ever arrives.
    const nodes = ['a', 'b', 'c'].map((id) => node(id, 'generic'));
    const tiers = tiersFor(nodes, [
      edgeWith('a', 'b', 'forward'),
      edgeWith('b', 'c', 'forward'),
      edgeWith('c', 'a', 'forward'),
    ]);
    expect(tiers.size).toBe(3);
    for (const t of tiers.values()) expect(Number.isFinite(t)).toBe(true);
  });

  it('ignores a direction pointing at something not on the page', () => {
    const nodes = [node('a', 'generic')];
    const tiers = tiersFor(nodes, [edgeWith('a', 'gone', 'forward')]);
    expect(tiers.get('a')).toBe(0);
  });
});

describe('ranking unknowns by hops', () => {
  it('ranks a group the types say nothing about from its middle', () => {
    // A crawl that could only call everything a switch: a hub with two
    // spokes, one of which has a spoke of its own. The hub is fewest hops
    // from everything and goes at the top; each hop is a tier down.
    const nodes = [node('hub', 'generic'), node('s1', 'generic'), node('s2', 'generic'), node('leaf', 'generic')];
    const t = tiersFor(nodes, [edge('s1', 'hub'), edge('hub', 's2'), edge('s2', 'leaf')]);
    expect(t.get('hub')).toBe(0);
    expect(t.get('s1')).toBe(1);
    expect(t.get('s2')).toBe(1);
    expect(t.get('leaf')).toBe(2);
  });

  it('keeps such a group below every typed tier', () => {
    const nodes = [node('net', 'internet'), node('core', 'core-switch'), node('x', 'generic'), node('y', 'generic')];
    const t = tiersFor(nodes, [edge('net', 'core'), edge('x', 'y')]);
    expect(Math.min(t.get('x')!, t.get('y')!)).toBeGreaterThan(t.get('core')!);
    expect(t.get('x')).not.toBe(t.get('y'));
  });
});

describe('unknowns among devices whose part is known', () => {
  it('goes down both ways round a ring alike, in whatever order the page lists it', () => {
    const ring = [1, 2, 3, 4, 5, 6, 7, 8];
    const edges = [edge('fw', 'sw1'), ...ring.map((i) => edge(`sw${i}`, `sw${(i % 8) + 1}`))];
    for (const order of [ring, [...ring].reverse(), [4, 7, 1, 8, 2, 6, 3, 5]]) {
      const t = tiersFor([...order.map((i) => node(`sw${i}`, 'generic')), node('fw', 'firewall')], edges);
      expect(ring.map((i) => t.get(`sw${i}`)! - t.get('fw')!), order.join(' ')).toEqual([1, 2, 3, 4, 5, 4, 3, 2]);
    }
  });

  it('hangs a switch from what is over it and not from the hosts plugged into it', () => {
    const t = tiersFor([node('pc1', 'endpoint'), node('pc2', 'endpoint'), node('sw2', 'generic'), node('sw1', 'generic'), node('fw', 'firewall')], [edge('fw', 'sw1'), edge('sw1', 'sw2'), edge('sw1', 'pc1'), edge('sw2', 'pc2')]);
    expect(t.get('sw1')! - t.get('fw')!).toBe(1);
    expect(t.get('sw2')! - t.get('sw1')!).toBe(1);
    expect(t.get('pc2')!).toBeGreaterThan(t.get('sw2')!);
  });
});
