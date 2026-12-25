import { describe, expect, it, vi } from 'vitest';

import { discoverySuggestions, filledFrom, fillSummary, withSubnetsAdded } from './discoverySuggestions';
import * as dryRun from './dryRun';

// The real reader of a subnet, counted: how often a row is read is what
// makes a large project's fill quick or not.
vi.mock('./dryRun', async (original) => {
  const real = await original<typeof import('./dryRun')>();
  return { ...real, parseCidr: vi.fn(real.parseCidr) };
});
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

  it('leaves out a subnet that lies inside another one it offers', () => {
    // A loopback and a point-to-point link inside the site's range limit
    // nothing the range does not: only the range, and what lies outside it.
    const s = discoverySuggestions(
      doc([device('a', 'Core', 'core-switch', '10.20.0.5')], {
        subnets: [
          { id: 's1', cidr: '10.20.0.0/16', name: 'Site' },
          { id: 's2', cidr: '10.20.1.1/32', name: 'Loopback' },
          { id: 's3', cidr: '10.20.2.0/31', name: 'Link' },
          { id: 's4', cidr: '10.30.0.1/32', name: 'Elsewhere' },
        ],
      }),
    );
    expect(s.subnets).toEqual(['10.20.0.0/16', '10.30.0.1/32']);
  });

  it('adds to the form only what its subnets do not already cover, and keeps every one typed', () => {
    expect(withSubnetsAdded(['10.20.0.0/16', '10.99.0.0/24'], ['10.20.1.0/24', '10.20.0.0/16', '10.40.0.0/24', '10.40.0.0/30']))
      .toEqual(['10.20.0.0/16', '10.99.0.0/24', '10.40.0.0/24']);
    // A narrower one typed by hand stays, though a wider one is added.
    expect(withSubnetsAdded(['10.20.1.0/24'], ['10.20.0.0/16'])).toEqual(['10.20.1.0/24', '10.20.0.0/16']);
    // A row still being typed is left as it is.
    expect(withSubnetsAdded(['', '10.20.'], ['10.20.0.0/16'])).toEqual(['', '10.20.', '10.20.0.0/16']);
  });

  it('adds what a pair-by-pair comparison would, whatever the order and however the blocks nest', () => {
    // The rule said plainly, one pair at a time: a found block is added
    // unless a row holds it, another found block holds it, or an equal one
    // came before it.
    const read = (c: string) => {
      const [a, len] = c.trim().split('/');
      const parts = (a ?? '').split('.').map(Number);
      if (parts.length !== 4 || parts.some((n) => !Number.isInteger(n) || n < 0 || n > 255) || !/^\d{1,2}$/.test(len ?? '') || Number(len) > 32) return null;
      const size = 2 ** (32 - Number(len));
      const ip = parts.reduce((sum, n) => sum * 256 + n, 0);
      return { network: Math.floor(ip / size) * size, size, prefix: Number(len) };
    };
    const holds = (outer: string, inner: string) => {
      const [o, i] = [read(outer), read(inner)];
      return !!o && !!i && o.prefix <= i.prefix && i.network >= o.network && i.network < o.network + o.size;
    };
    const plainly = (rows: string[], found: string[]) => [
      ...rows,
      ...found.filter((c, at) => !found.some((other, j) => j !== at && holds(other, c) && (!holds(c, other) || j < at)) && !rows.some((r) => holds(r, c))),
    ];
    // A fixed sequence, so a failure is the same failure each time.
    let state = 7;
    const next = (below: number) => { state = (state * 1103515245 + 12345) % 2147483648; return state % below; };
    const block = () => `10.${next(4)}.${next(4) * 64}.${next(4) * 64}/${[8, 14, 16, 18, 24, 26, 30, 32][next(8)]}`;
    for (let round = 0; round < 200; round += 1) {
      const rows = [...Array.from({ length: next(5) }, block), ...(next(3) ? [] : ['', '10.20.'])];
      const found = Array.from({ length: next(12) }, block);
      expect(withSubnetsAdded(rows, found), `${JSON.stringify(rows)} + ${JSON.stringify(found)}`).toEqual(plainly(rows, found));
    }
  });

  it('reads each subnet of a large project once or twice, not once for every other subnet', () => {
    // Two thousand /24s, a /16 over half of them among the rows already typed.
    const found = Array.from({ length: 2000 }, (_, i) => `10.${Math.floor(i / 250)}.${i % 250}.0/24`);
    const rows = ['10.3.0.0/16', '172.16.0.0/24'];
    const counted = vi.mocked(dryRun.parseCidr);
    counted.mockClear();
    const next = withSubnetsAdded(rows, found);
    expect(next).toHaveLength(2 + 2000 - 250);
    expect(next.slice(0, 2)).toEqual(rows);
    expect(next).not.toContain('10.3.7.0/24');
    expect(counted.mock.calls.length, 'each row and each found subnet is read a fixed number of times').toBeLessThanOrEqual(2 * (found.length + rows.length));
    // The same for the list a project offers, which leaves out what another of its own subnets holds.
    counted.mockClear();
    const register = { subnets: [{ id: 'wide', cidr: '10.0.0.0/8', name: 'All' }, ...found.slice(0, 600).map((cidr, i) => ({ id: `s${i}`, cidr, name: '' }))] };
    expect(discoverySuggestions(doc([], register)).subnets).toEqual(['10.0.0.0/8']);
    expect(counted.mock.calls.length).toBeLessThan(600 * 20);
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

  it('counts what went into the form, not what the project holds', () => {
    const project = found(['10.0.0.1', '10.0.0.2'], ['10.0.0.0/24', '10.0.1.0/24'], []);
    // One seed and one subnet were already typed.
    const first = filledFrom('10.0.0.2', ['10.0.1.0/24'], project);
    expect(first).toEqual({ seed: '10.0.0.2, 10.0.0.1', subnets: ['10.0.1.0/24', '10.0.0.0/24'], added: { seeds: 1, subnets: 1 } });
    expect(fillSummary(project, ['10.0.1.0/24'], first.added)).toBe('Filled in 1 seed and 1 subnet from this project. Change anything before you scan.');
    // Pressed again, nothing goes in, and the line says that.
    const again = filledFrom(first.seed, first.subnets, project);
    expect(again).toEqual({ seed: first.seed, subnets: first.subnets, added: { seeds: 0, subnets: 0 } });
    expect(fillSummary(project, first.subnets, again.added)).toBe('Nothing new to fill in: the form already holds this project’s seeds and private subnets.');
    // A subnet a wider row already covers is not one that was filled in.
    const covered = filledFrom('', ['10.0.0.0/16'], project);
    expect(covered.added).toEqual({ seeds: 2, subnets: 0 });
    expect(fillSummary(project, ['10.0.0.0/16'], covered.added)).toContain('Filled in 2 seeds and 0 subnets');
  });

  it('still names the public ranges left out when nothing new went in', () => {
    const project = found(['10.0.0.1'], ['10.0.0.0/24'], ['203.0.113.0/24']);
    const again = filledFrom('10.0.0.1', ['10.0.0.0/24'], project);
    const said = fillSummary(project, ['10.0.0.0/24'], again.added);
    expect(said).toContain('Nothing new to fill in');
    expect(said).toContain('Left out 1 public range (203.0.113.0/24)');
  });

  it('leaves seeds typed as they were typed where the project has none to add', () => {
    expect(filledFrom('192.0.2.1;192.0.2.2', [], found([], ['10.0.0.0/24'], []))).toEqual({ seed: '192.0.2.1;192.0.2.2', subnets: ['10.0.0.0/24'], added: { seeds: 0, subnets: 1 } });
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
