import { describe, expect, it } from 'vitest';

import type { PathEnding, PathHop, PathL2Step, PathOutcome } from './ipc';
import { collectedLegs, litBy, tracedLegs } from './litPath';

const step = (device: string, inPort: string | null, outPort: string | null): PathL2Step => ({ device, inPort, outPort, vlan: '10', blocked: false });
const hop = (device: string, inInterface: string | null, outInterface: string | null, l2: PathL2Step[] = []): PathHop => ({
  device, inInterface, vrf: 'default', src: '', dst: '', decision: 'lpm', matched: null, via: [], outInterface, nextHop: null, nextHopMac: null,
  nextDevice: null, l2, firewall: null, nat: [], ecmp: 0, overlay: null, notes: [],
});
const arrives: PathEnding = { kind: 'delivered', device: null, endpoint: null };
const outcome = (paths: { hops: PathHop[]; ending?: PathEnding }[], leg: PathL2Step[] = []): Pick<PathOutcome, 'forward'> => ({
  forward: { from: '', to: '', source: { starts: [], endpoint: null, how: '', leg }, paths: paths.map((p) => ({ ending: arrives, ...p })), warnings: [], truncated: false },
});
const link = (id: string, source: string, target: string, sourcePortLabel: string, targetPortLabel: string, more: object = {}) => ({ id, source, target, data: { sourcePortLabel, targetPortLabel, ...more } });
const self = (d: string) => d;

/** Two cores and two distribution switches, each pair joined as well. */
const campus = [
  link('c1d1', 'CORE-1', 'DIST-1', 'Twe1/0/1', 'Twe1/1/1'),
  link('c1d2', 'CORE-1', 'DIST-2', 'Twe1/0/2', 'Twe1/1/1'),
  link('c2d1', 'DIST-1', 'CORE-2', 'Twe1/1/2', 'Twe1/0/1'),
  link('d1d2', 'DIST-1', 'DIST-2', 'Po1', 'Po1'),
  link('c1c2', 'CORE-1', 'CORE-2', 'Hu1/0/26', 'Hu1/0/26'),
  link('l3', 'CORE-1', 'DIST-2', '', '', { layer3: true }),
  link('d1a1', 'DIST-1', 'ACC-1', 'Po11', 'Po1', { bundle: { source: ['Twe1/0/3'], target: ['Te1/1/1'] } }),
];

describe('what a traced path lights', () => {
  it('follows each of two equal paths on its own', () => {
    const legs = collectedLegs(outcome([
      { hops: [hop('CORE-1', null, 'TwentyFiveGigE1/0/1'), hop('DIST-1', 'TwentyFiveGigE1/1/1', 'Vlan10')] },
      { hops: [hop('CORE-1', null, 'TwentyFiveGigE1/0/2'), hop('DIST-2', 'TwentyFiveGigE1/1/1', 'Vlan10')] },
    ]));
    const lit = litBy(legs, self, campus);
    // Not the link between the two distribution switches, which is the last
    // of one path beside the last of the other; and the cable, not the
    // layer-3 hop drawn beside it.
    expect(Object.fromEntries(lit.links)).toEqual({ c1d1: 1, c1d2: 1 });
    expect([...lit.nodes].sort()).toEqual(['CORE-1', 'DIST-1', 'DIST-2']);
  });

  it('points each link the way the packet goes, whichever end it was drawn from', () => {
    const legs = collectedLegs(outcome(
      [
        { hops: [hop('DIST-1', 'Vlan10', 'TwentyFiveGigE1/1/1'), hop('CORE-1', 'TwentyFiveGigE1/0/1', 'Vlan100')] },
        { hops: [hop('DIST-1', 'Vlan10', 'TwentyFiveGigE1/1/2'), hop('CORE-2', 'TwentyFiveGigE1/0/1', 'Vlan100', [step('CORE-2', null, 'Hu1/0/26'), step('CORE-1', 'HundredGigE1/0/26', 'Twe1/0/10')])] },
      ],
      [step('DIST-1', null, 'Po11'), step('ACC-1', 'Port-channel1', 'Gi1/0/1')],
    ));
    const lit = litBy(legs, self, campus);
    expect(Object.fromEntries(lit.links)).toEqual({ d1a1: -1, c1d1: -1, c2d1: 1, c1c2: -1 });
    expect(lit.nodes.has('ACC-1')).toBe(true);
  });

  it('crosses a switch nobody could read, and leaves for a next hop that is drawn', () => {
    const edges = [
      link('up', 'DIST', 'UNMANAGED', 'Gi1/0/10', ''),
      link('down', 'UNMANAGED', 'ACC', '', 'Gi1/0/48'),
      link('wan', 'FW', '198.51.100.9', 'Gi1/1', '', { relation: 'wayOut' }),
      link('dist', 'DIST', 'FW', 'Gi1/0/1', 'Gi1/2'),
      link('note', 'FW', 'DIST', '', '', { kind: 'leader' }),
    ];
    const legs = collectedLegs(outcome([
      { hops: [hop('ACC', null, 'Gi1/0/48'), hop('DIST', 'Gi1/0/10', 'Gi1/0/1'), hop('FW', 'Gi1/2', 'outside')], ending: { kind: 'unmanaged', at: 'FW', nextHop: '198.51.100.9', mac: null, name: null } },
    ]));
    const lit = litBy(legs, self, edges);
    expect(Object.fromEntries(lit.links)).toEqual({ down: -1, up: -1, dist: 1, wan: 1 });
    expect(lit.nodes.has('UNMANAGED')).toBe(true);
  });

  it('lights a path the page worked out itself the same way', () => {
    const h = (device: string, outInterface: string) => ({ device, outInterface, prefix: '', protocol: '', nextHop: null, distance: null, metric: null, why: '', via: [] });
    const legs = tracedLegs({ paths: [[h('CORE-1', 'Twe1/0/1'), h('DIST-1', 'Vlan10')], [h('CORE-1', 'Twe1/0/2'), h('DIST-2', 'Vlan10')]] });
    expect(Object.fromEntries(litBy(legs, self, campus).links)).toEqual({ c1d1: 1, c1d2: 1 });
  });
});
