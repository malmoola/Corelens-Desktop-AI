import { readFileSync } from 'node:fs';

import { describe, expect, it } from 'vitest';

import { asTraceResult, collectionRunOf, devicesIn, endingText, linksIn, toCsv, toMarkdown } from './collectedPath';
import { applicationNarrative, buildApplicationPage } from './appPath';
import type { PathOutcome } from './ipc';
import { devicesOnPath } from './pathTrace';

/** Written by the builder itself (`the_pages_fixture_is_what_the_builder_writes`). */
const load = (name: string) => JSON.parse(readFileSync(new URL(`../../crates/corelens-path/fixtures/${name}.json`, import.meta.url), 'utf8')) as PathOutcome;
const core = load('path-outcome');
const firewall = load('path-outcome-firewall');

describe('the path the Rust builder writes, on the page', () => {
  // Every other table this app writes for a spreadsheet keeps a name that
  // begins with = + - or @ from being run as a formula. This one did not.
  it('writes no cell a spreadsheet would run as a formula', () => {
    const tampered = JSON.parse(JSON.stringify(firewall)) as typeof firewall;
    const hop = tampered.forward.paths[0]!.hops[0]!;
    hop.device = '=1+1';
    hop.vrf = '-MGMT';
    const row = toCsv(tampered).split('\n')[1]!.split(',');
    expect(row).toContain("'=1+1");
    expect(row).toContain("'-MGMT");
    expect(row.some((cell) => /^[=+\-@]/.test(cell))).toBe(false);
  });

  it('finds the collection a stored run was built from', () => {
    expect(collectionRunOf('collection col-1759000000000')).toBe('col-1759000000000');
    expect(collectionRunOf('192.0.2.1')).toBeNull();
    expect(collectionRunOf(undefined)).toBeNull();
  });

  it('keeps both equal-cost legs as paths the highlight and the page generator read', () => {
    const tr = asTraceResult(core.forward);
    expect(tr.kind).toBe('delivered');
    expect(tr.paths).toHaveLength(2);
    expect(tr.paths[0]![0]).toMatchObject({ device: 'ACC1', prefix: '203.0.113.0/24', protocol: 'ospf', ecmp: 2 });
    expect(new Set(devicesOnPath(tr))).toEqual(new Set(['ACC1', 'CORE1', 'CORE2', 'DC1']));
    expect(new Set(devicesIn(core))).toEqual(new Set(['ACC1', 'CORE1', 'CORE2', 'DC1']));
  });

  it('offers each interface the path leaves a device by towards another, once', () => {
    expect(linksIn(core)).toEqual([
      { device: 'ACC1', interface: 'Gi1/0/49' },
      { device: 'CORE1', interface: 'Gi1/2' },
      { device: 'ACC1', interface: 'Gi1/0/50' },
      { device: 'CORE2', interface: 'Gi1/2' },
    ]);
  });

  it('says the firewall verdict and the translation on the hop, and marks destination NAT as a segment', () => {
    const hop = asTraceResult(firewall.forward).paths[0]![0]!;
    expect(hop.segment).toEqual({ kind: 'nat', was: '203.0.113.10', now: '10.1.1.10', description: 'VIP-WEB' });
    expect(hop.notes?.join(' ')).toContain('allowed');
    expect(hop.notes?.join(' ')).toContain('web-in (1)');
  });

  it('makes a path that stops the result the page reports in red', () => {
    const stopped: PathOutcome = {
      ...firewall,
      forward: { ...firewall.forward, paths: [{ hops: [], ending: { kind: 'denied', at: 'FGT1', policy: 'block-rest (3)' } }] },
    };
    const tr = asTraceResult(stopped.forward);
    expect(tr.kind).toBe('unreachable');
    expect(tr.kind === 'unreachable' && tr.reason).toContain('block-rest (3)');
    expect(asTraceResult({ ...firewall.forward, paths: [{ hops: [], ending: { kind: 'insufficient', at: null, reason: 'No routing table was collected from R9.' } }] })).toMatchObject({ kind: 'insufficient', reason: 'No routing table was collected from R9.' });
    expect(endingText({ kind: 'unmanaged', at: 'R4', nextHop: '198.51.100.114', mac: '000000000114', name: null })).toContain('198.51.100.114');
  });

  // Two equal-cost legs, one of which arrives. The page ended every column
  // by the one result of the whole trace, so the leg that arrived was also
  // drawn to an "Unresolved" box with the other leg's reason, and no
  // destination was drawn at all.
  it('ends each leg of a page by that leg\u2019s own ending', () => {
    const paths = [...core.forward.paths];
    paths[1] = { ...paths[1]!, ending: { kind: 'unmanaged', at: 'CORE2', nextHop: '198.51.100.9', mac: null, name: null } };
    const tr = asTraceResult({ ...core.forward, paths });
    const page = buildApplicationPage(tr, { source: 'ACC1', destination: '203.0.113.50' });
    const tagged = (tag: string) => page.nodes.filter((n) => ((n.data as { tags?: string[] }).tags ?? []).includes(tag));
    expect(tagged('unresolved')).toHaveLength(1);
    expect(page.nodes.filter((n) => (n.data as { label?: string }).label === '203.0.113.50')).toHaveLength(1);
    // And the account of the leg that arrived does not end on the other's.
    expect(applicationNarrative(tr, { source: 'ACC1', destination: '203.0.113.50' }).join(' ')).not.toMatch(/It goes no further/);
  });

  it('exports a CSV row per hop, both ways, quoting what needs it', () => {
    const csv = toCsv(firewall);
    const lines = csv.trim().split('\n');
    expect(lines[0]).toBe('direction,path,hop,device,in_interface,vrf,src,dst,decision,prefix,protocol,next_hop,next_device,out_interface,firewall,nat,l2_path,notes');
    expect(lines.some((l) => l.startsWith('forward,1,1,FGT1,port1,default,203.0.113.99,203.0.113.10,connected,10.1.1.0/24'))).toBe(true);
    expect(lines.some((l) => l.startsWith('reverse,1,1,FGT1'))).toBe(true);
    expect(lines.every((l) => l.split(',').length >= 18 || l.includes('"'))).toBe(true);
  });

  it('writes a markdown report with the traceroute comparison', () => {
    const md = toMarkdown(core);
    expect(md).toContain('# Path from 192.0.2.50 to 203.0.113.50');
    expect(md).toContain('The traceroute matches the modeled path at 100%.');
    expect(md).toContain('| 1 | 198.51.100.2 | CORE1 | CORE1 | ✓ |');
    expect(md).toContain('the same routers both ways');
  });
});
