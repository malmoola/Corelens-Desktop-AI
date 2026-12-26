/**
 * What a layout reads out of a network before it places anything: who
 * stands over whom, who is a pair, and who stands beside whom.
 */
import { describe, expect, it } from 'vitest';

import { scopeTiers, structureOf, type UnitDevice, type UnitLink } from './layoutUnits';
import type { DeviceType } from '../types/domain';

const dev = (id: string, deviceType: DeviceType, pair?: string): UnitDevice => ({ id, name: id.toUpperCase(), deviceType, pair });
const link = (source: string, target: string): UnitLink => ({ source, target });
const names = (members: readonly string[]) => [...members].sort().join('+');

describe('the layer a device stands on', () => {
  it('puts a firewall between the way out and the router behind it above that router', () => {
    const devices = [dev('internet', 'internet'), dev('fw', 'firewall'), dev('rtr', 'router'), dev('core', 'core-switch')];
    const links = [link('internet', 'fw'), link('fw', 'rtr'), link('rtr', 'core')];
    const tier = scopeTiers(devices, links);
    expect(tier.get('fw')!).toBeLessThan(tier.get('rtr')!);
    expect(tier.get('internet')!).toBeLessThan(tier.get('fw')!);
    const s = structureOf(devices, links);
    expect(s.unitOf.get('rtr')!.parent).toBe(s.unitOf.get('fw'));
  });

  it('leaves a firewall behind a router that has the way out itself under that router', () => {
    const devices = [dev('internet', 'internet'), dev('rtr', 'router'), dev('fw', 'firewall'), dev('core', 'core-switch')];
    const links = [link('internet', 'rtr'), link('rtr', 'fw'), link('fw', 'core')];
    const tier = scopeTiers(devices, links);
    expect(tier.get('rtr')!).toBeLessThan(tier.get('fw')!);
  });

  it('puts two linked switches with nearly every neighbour in common level, whatever part each was given, and no core level with what it feeds', () => {
    const dists = ['dist-1', 'dist-2', 'dist-3', 'dist-4'];
    // The cores of a site read from another one: a distribution switch and
    // an access switch, by what a discovery could tell.
    const far = [dev('core-1', 'distribution-switch'), dev('core-2', 'access-switch'), ...dists.map((d) => dev(d, 'distribution-switch'))];
    const mesh = [link('core-1', 'core-2'), ...dists.flatMap((d) => [link('core-1', d), link('core-2', d)])];
    const tier = scopeTiers(far, mesh);
    expect(tier.get('core-2')).toBe(tier.get('core-1'));
    // Two cores and two distribution switches, each cabled to every other:
    // alike in their cabling, and still two layers.
    const small = [dev('core-1', 'core-switch'), dev('core-2', 'core-switch'), dev('dist-1', 'distribution-switch'), dev('dist-2', 'distribution-switch'), dev('acc-1', 'access-switch'), dev('acc-2', 'access-switch')];
    const links = [link('core-1', 'core-2'), link('dist-1', 'dist-2'), ...['core-1', 'core-2'].flatMap((c) => [link(c, 'dist-1'), link(c, 'dist-2')]), ...['acc-1', 'acc-2'].flatMap((a) => [link('dist-1', a), link('dist-2', a)])];
    const two = scopeTiers(small, links);
    expect(two.get('core-1')!).toBeLessThan(two.get('dist-1')!);
    expect(two.get('dist-1')!).toBeLessThan(two.get('acc-1')!);
  });
});

describe('who stands over whom', () => {
  it('puts the spines of a fabric over every leaf, a leaf pair cabled to its twin included', () => {
    const devices = [
      dev('spine-1', 'core-switch'), dev('spine-2', 'core-switch'),
      dev('leaf-1a', 'core-switch'), dev('leaf-1b', 'core-switch'), dev('leaf-2a', 'core-switch'), dev('leaf-2b', 'core-switch'),
      dev('srv-1', 'server'), dev('srv-2', 'server'),
    ];
    const links = [
      ...['leaf-1a', 'leaf-1b', 'leaf-2a', 'leaf-2b'].flatMap((l) => [link('spine-1', l), link('spine-2', l)]),
      link('leaf-1a', 'leaf-1b'), link('leaf-2a', 'leaf-2b'),
      link('leaf-1a', 'srv-1'), link('leaf-1b', 'srv-1'), link('leaf-2a', 'srv-2'), link('leaf-2b', 'srv-2'),
    ];
    const s = structureOf(devices, links);
    const spines = s.unitOf.get('spine-1')!;
    expect(names(spines.members)).toBe('spine-1+spine-2');
    for (const leaf of ['leaf-1a', 'leaf-1b', 'leaf-2a', 'leaf-2b']) {
      expect(s.unitOf.get(leaf)!.rank, leaf).toBeGreaterThan(spines.rank);
      expect(s.unitOf.get(leaf)!.parent, leaf).toBe(spines);
    }
    expect(names(s.unitOf.get('leaf-1a')!.members)).toBe('leaf-1a+leaf-1b');
  });

  it('makes one unit of two devices of one kind that feed the very same devices below', () => {
    const devices = [dev('core', 'core-switch'), dev('dist-a', 'distribution-switch'), dev('dist-b', 'distribution-switch'), dev('acc-1', 'access-switch'), dev('acc-2', 'access-switch'), dev('acc-3', 'access-switch')];
    const links = [link('core', 'dist-a'), link('core', 'dist-b'), ...['acc-1', 'acc-2', 'acc-3'].flatMap((a) => [link('dist-a', a), link('dist-b', a)])];
    const s = structureOf(devices, links);
    expect(names(s.unitOf.get('dist-a')!.members)).toBe('dist-a+dist-b');
  });

  it('does not pair two that feed different devices', () => {
    const devices = [dev('core', 'core-switch'), dev('dist-a', 'distribution-switch'), dev('dist-b', 'distribution-switch'), dev('acc-1', 'access-switch'), dev('acc-2', 'access-switch'), dev('acc-3', 'access-switch')];
    const links = [link('core', 'dist-a'), link('core', 'dist-b'), link('dist-a', 'acc-1'), link('dist-b', 'acc-1'), link('dist-a', 'acc-2'), link('dist-b', 'acc-3')];
    const s = structureOf(devices, links);
    expect(s.unitOf.get('dist-a')!).not.toBe(s.unitOf.get('dist-b')!);
  });

  it('hangs a device with leaves of its own under the one device that feeds it, whatever else it has plugged in', () => {
    // A switch of the access layer under another, with four printers on it.
    const devices = [dev('dist', 'distribution-switch'), dev('acc-1', 'access-switch'), dev('acc-2', 'access-switch'), ...[1, 2, 3, 4].map((i) => dev(`prn-${i}`, 'printer'))];
    const links = [link('dist', 'acc-1'), link('acc-1', 'acc-2'), ...[1, 2, 3, 4].map((i) => link('acc-2', `prn-${i}`))];
    const s = structureOf(devices, links);
    expect(s.unitOf.get('acc-2')!.parent).toBe(s.unitOf.get('acc-1'));
    expect(s.unitOf.get('acc-2')!.rank).toBeGreaterThan(s.unitOf.get('acc-1')!.rank);
    for (const i of [1, 2, 3, 4]) expect(s.unitOf.get(`prn-${i}`)!.parent).toBe(s.unitOf.get('acc-2'));
  });

  it('starts a part of the network that has no feeder of its own under the layers above it, not at the top', () => {
    // A storage switch nobody uplinks, with servers of its own and one it
    // shares with the access switch.
    const devices = [
      dev('internet', 'internet'), dev('fw', 'firewall'), dev('core', 'core-switch'), dev('acc', 'access-switch'),
      dev('stor-sw', 'distribution-switch'), dev('nas-1', 'server'), dev('nas-2', 'server'), dev('nas-3', 'server'), dev('shared', 'server'),
    ];
    const links = [
      link('internet', 'fw'), link('fw', 'core'), link('core', 'acc'),
      link('stor-sw', 'nas-1'), link('stor-sw', 'nas-2'), link('stor-sw', 'nas-3'), link('stor-sw', 'shared'), link('acc', 'shared'),
    ];
    const s = structureOf(devices, links);
    const stor = s.unitOf.get('stor-sw')!;
    expect(stor.parent).toBeNull();
    expect(stor.rank).toBe(s.unitOf.get('core')!.rank + 1);
  });
});

describe('who stands beside whom', () => {
  it('sets a firewall pair on a stick beside the cores whose distribution it also feeds', () => {
    const devices = [
      dev('core-1', 'core-switch', 'core'), dev('core-2', 'core-switch', 'core'),
      dev('fw-1', 'firewall', 'fw'), dev('fw-2', 'firewall', 'fw'),
      dev('dist-1', 'distribution-switch', 'dist'), dev('dist-2', 'distribution-switch', 'dist'),
      dev('acc-1', 'access-switch'),
    ];
    const links = [
      link('core-1', 'core-2'), link('fw-1', 'fw-2'), link('dist-1', 'dist-2'),
      link('core-1', 'dist-1'), link('core-2', 'dist-2'), link('core-1', 'dist-2'), link('core-2', 'dist-1'),
      link('fw-1', 'dist-1'), link('fw-2', 'dist-2'),
      link('dist-1', 'acc-1'), link('dist-2', 'acc-1'),
    ];
    const s = structureOf(devices, links);
    const core = s.unitOf.get('core-1')!;
    const fw = s.unitOf.get('fw-1')!;
    expect(s.unitOf.get('dist-1')!.parent).toBe(core);
    expect(fw.besideOf).toBe(core);
    expect(core.beside).toContain(fw);
    expect(fw.rank).toBe(core.rank);
    expect(s.roots).not.toContain(fw);
  });

  it('sets the foot of a chain from the way out beside the head whose child it feeds, the chain kept over it', () => {
    const leaves = ['leaf-1a', 'leaf-1b', 'leaf-2a', 'leaf-2b', 'border-a', 'border-b'];
    const devices = [
      dev('spine-1', 'core-switch'), dev('spine-2', 'core-switch'),
      ...leaves.map((l) => dev(l, 'distribution-switch', l.slice(0, -1))),
      dev('internet', 'internet'), dev('edge-1', 'router', 'edge'), dev('edge-2', 'router', 'edge'),
    ];
    const links = [
      ...leaves.flatMap((l) => [link('spine-1', l), link('spine-2', l)]),
      link('leaf-1a', 'leaf-1b'), link('leaf-2a', 'leaf-2b'), link('border-a', 'border-b'),
      link('internet', 'edge-1'), link('internet', 'edge-2'), link('edge-1', 'border-a'), link('edge-2', 'border-b'),
    ];
    const s = structureOf(devices, links);
    const edge = s.unitOf.get('edge-1')!;
    const head = s.unitOf.get('border-a')!.parent!;
    expect(names(head.members)).toBe('spine-1+spine-2');
    expect(edge.besideOf).toBe(head);
    // Still the provider's own.
    expect(edge.parent).toBe(s.unitOf.get('internet'));
  });

  it('puts siblings cabled to each other in a chain next to each other in the order of the chain', () => {
    // Six switches under one core, cabled along: a-d, d-c, c-f, f-b, b-e.
    // Whatever pairs that makes of them, no cable of the chain passes over
    // a sibling, which the order of their names would have it do.
    const ids = ['s-a', 's-b', 's-c', 's-d', 's-e', 's-f'];
    const chain = [['s-a', 's-d'], ['s-d', 's-c'], ['s-c', 's-f'], ['s-f', 's-b'], ['s-b', 's-e']] as const;
    const devices = [dev('core', 'core-switch'), ...ids.map((id) => dev(id, 'access-switch'))];
    const links = [...ids.map((id) => link('core', id)), ...chain.map(([x, y]) => link(x, y))];
    const s = structureOf(devices, links);
    const kids = s.unitOf.get('core')!.children;
    expect(kids.length).toBeGreaterThanOrEqual(3);
    const at = (id: string) => kids.indexOf(s.unitOf.get(id)!);
    for (const [x, y] of chain) expect(Math.abs(at(x) - at(y)), `${x} ${y}`).toBeLessThanOrEqual(1);
  });
});

describe('what decides a layer, and what does not', () => {
  it('a spine stands over its leaves when one leaf\'s management port is plugged into a router', () => {
    const devices = [dev('internet', 'internet'), dev('edge', 'router'), dev('oob', 'router'), dev('spine', 'core-switch'), dev('leaf-1', 'access-switch'), dev('leaf-2', 'access-switch')];
    const links: UnitLink[] = [
      link('internet', 'edge'), link('edge', 'oob'),
      { source: 'oob', target: 'leaf-1', outOfBand: true },
      link('spine', 'leaf-1'), link('spine', 'leaf-2'),
    ];
    const s = structureOf(devices, links);
    const rank = (id: string) => s.unitOf.get(id)!.rank;
    expect(rank('spine')).toBeLessThan(rank('leaf-1'));
    expect(rank('leaf-1')).toBe(rank('leaf-2'));
    expect(s.unitOf.get('leaf-1')!.parent).toBe(s.unitOf.get('spine'));
    // Read as a cable like any other, it hung the spine under the leaf.
    const asCable = structureOf(devices, links.map((l) => ({ source: l.source, target: l.target })));
    expect(asCable.unitOf.get('spine')!.rank).toBeGreaterThan(asCable.unitOf.get('leaf-2')!.rank);
  });

  it('a server linked to nothing stands no higher than the servers that are linked, and never beside the top', () => {
    const devices = [dev('spine', 'core-switch'), dev('leaf', 'access-switch'), dev('host-1', 'server'), dev('host-2', 'server'), dev('box', 'generic')];
    const s = structureOf(devices, [link('spine', 'leaf'), link('leaf', 'host-1')]);
    const rank = (id: string) => s.unitOf.get(id)!.rank;
    expect(rank('host-2')).toBe(rank('host-1'));
    expect(rank('box')).toBeGreaterThan(rank('host-1'));
    // With nothing linked at all, nothing is moved down.
    const none = structureOf(devices, []);
    expect(devices.map((d) => none.unitOf.get(d.id)!.rank)).toEqual([0, 0, 0, 0, 0]);
  });
});
