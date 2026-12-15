import { describe, expect, it } from 'vitest';

import { discoverySuggestions, fillSummary } from './discoverySuggestions';
import type { ProjectDocument, TopoNode } from '../state/store';

/** Documentation addresses only — nothing from anyone's network. */
const device = (id: string, label: string, deviceType: string, address: string, extra = {}): TopoNode =>
  ({
    id,
    type: 'device',
    position: { x: 0, y: 0 },
    data: {
      label,
      deviceType,
      tags: [],
      addresses: address ? [{ id: `${id}-a`, label: 'Management', address, isPrimary: true }] : [],
      ...extra,
    },
  }) as unknown as TopoNode;

const doc = (nodes: TopoNode[], ipam?: ProjectDocument['ipam']): ProjectDocument =>
  ({
    pages: [{ id: 'p', name: 'P', nodes, edges: [], canvas: {} }],
    activePageId: 'p',
    probes: [],
    ...(ipam ? { ipam } : {}),
  }) as unknown as ProjectDocument;

describe('what to put in the discovery form', () => {
  it('starts from the devices a crawl can actually walk from', () => {
    const s = discoverySuggestions(
      doc([
        device('a', 'Printer', 'printer', '192.0.2.50'),
        device('b', 'Core', 'core-switch', '192.0.2.10'),
        device('c', 'Edge', 'firewall', '192.0.2.1'),
      ]),
    );
    // A printer is never a seed; a core switch comes before a firewall.
    expect(s.seeds).toEqual(['192.0.2.10', '192.0.2.1']);
  });

  it('prefers a device a crawl has already reached', () => {
    const s = discoverySuggestions(
      doc([
        device('a', 'Access 2', 'access-switch', '192.0.2.12'),
        device('b', 'Access 1', 'access-switch', '192.0.2.11', { discoveredVia: 'CDP' }),
      ]),
    );
    expect(s.seeds).toEqual(['192.0.2.11', '192.0.2.12']);
  });

  it('offers the register\'s private subnets, in address order', () => {
    const s = discoverySuggestions(
      doc([device('a', 'Core', 'core-switch', '172.16.5.10')], {
        subnets: [{ id: 's1', cidr: '10.20.0.0/24', name: 'Site' }],
      }),
    );
    expect(s.subnets).toEqual(['10.20.0.0/24', '172.16.5.0/24']);
    expect(s.publicSubnets).toEqual([]);
  });

  it('does not offer a public connected route as a limit, and says which it left out', () => {
    // An edge firewall's WAN ports are connected routes like any other. In
    // the limit they would name the provider's routers as devices to log
    // in to.
    const routes = [
      { family: 4, protocol: 'connected', prefix: '10.0.0.0/24', interface: 'internal' },
      { family: 4, protocol: 'connected', prefix: '203.0.113.0/24', interface: 'wan1' },
      { family: 4, protocol: 'connected', prefix: '198.51.100.0/22', interface: 'wan2' },
      { family: 4, protocol: 'connected', prefix: '100.64.8.0/24', interface: 'cgnat' },
      { family: 4, protocol: 'connected', prefix: '169.254.1.0/24', interface: 'ha' },
    ];
    const s = discoverySuggestions(doc([device('a', 'Edge', 'firewall', '10.0.0.1', { inventory: { routes } })]));
    expect(s.subnets).toEqual(['10.0.0.0/24', '100.64.8.0/24']);
    expect(s.publicSubnets).toEqual(['198.51.100.0/22', '203.0.113.0/24']);
    // The seed is still offered: it is an address of the estate.
    expect(s.seeds).toEqual(['10.0.0.1']);
  });

  it('counts the devices it could not use, rather than going quiet', () => {
    const s = discoverySuggestions(doc([device('a', 'Core', 'core-switch', '')]));
    expect(s.seeds).toEqual([]);
    expect(s.skipped).toBe(1);
  });

  it('never repeats an address, and stops at the limit', () => {
    const many = Array.from({ length: 8 }, (_, i) =>
      device(`n${i}`, `Switch ${i}`, 'access-switch', '192.0.2.20'),
    );
    expect(discoverySuggestions(doc(many)).seeds).toEqual(['192.0.2.20']);

    const distinct = Array.from({ length: 8 }, (_, i) =>
      device(`d${i}`, `Switch ${i}`, 'access-switch', `192.0.2.${20 + i}`),
    );
    expect(discoverySuggestions(doc(distinct), 3).seeds).toHaveLength(3);
  });

  it('has nothing to say about an empty project, and does not mind', () => {
    expect(discoverySuggestions(doc([]))).toEqual({ seeds: [], subnets: [], publicSubnets: [], skipped: 0 });
  });
});

describe('what the form says after filling itself in', () => {
  const found = (seeds: string[], subnets: string[], publicSubnets: string[]) => ({ seeds, subnets, publicSubnets, skipped: 0 });

  it('says what went in, and nothing about public ranges when there are none', () => {
    expect(fillSummary(found(['10.0.0.1'], ['10.0.0.0/24', '10.0.1.0/24'], []))).toBe(
      'Filled in 1 seed and 2 subnets from this project. Change anything before you scan.',
    );
  });

  it('names the public ranges it left out and says one can be typed', () => {
    const said = fillSummary(found(['10.0.0.1'], ['10.0.0.0/24'], ['198.51.100.0/22', '203.0.113.0/24']));
    expect(said).toContain('Filled in 1 seed and 1 subnet from this project.');
    expect(said).toContain('Left out 2 public ranges (198.51.100.0/22, 203.0.113.0/24)');
    expect(said).toContain('type one under Stay inside these subnets');
    expect(fillSummary(found([], ['10.0.0.0/24'], ['203.0.113.0/24']))).toContain(
      'Left out 1 public range (203.0.113.0/24): type it under Stay inside these subnets',
    );
  });

  it('names three and counts the rest', () => {
    const said = fillSummary(found([], ['10.0.0.0/24'], ['192.0.2.0/24', '198.51.100.0/24', '203.0.113.0/25', '203.0.113.128/25', '203.0.114.0/24']));
    expect(said).toContain('Left out 5 public ranges (192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/25 and 2 more)');
  });

  it('does not report as left out a public range that is already listed', () => {
    const said = fillSummary(found([], ['10.0.0.0/24'], ['198.51.100.0/22', '203.0.113.0/24']), ['203.0.113.0/24']);
    expect(said).toContain('Left out 1 public range (198.51.100.0/22)');
    expect(fillSummary(found([], ['10.0.0.0/24'], ['203.0.113.0/24']), ['203.0.113.0/24'])).not.toContain('Left out');
  });

  it('says so when a project holds only public ranges, rather than that it is empty', () => {
    expect(fillSummary(found([], [], []))).toBe(
      'Nothing to fill in yet: this project has no addressed switches or routers, and no subnets in the register.',
    );
    const said = fillSummary(found([], [], ['203.0.113.0/24']));
    expect(said).toContain('Nothing was filled in');
    expect(said).toContain('no private subnets');
    expect(said).toContain('Left out 1 public range (203.0.113.0/24)');
  });
});
