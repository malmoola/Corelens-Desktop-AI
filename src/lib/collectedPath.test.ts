
import { describe, expect, it } from 'vitest';

import { asTraceResult, collectionRunOf, decisionText, devicesIn, endingText, legLabel, linksIn, toCsv, toMarkdown } from './collectedPath';
import { applicationNarrative, buildApplicationPage } from './appPath';
import type { PathHop, PathOutcome, PathTrace } from './ipc';
import { devicesOnPath } from './pathTrace';
import { readText } from './sourceText.fixture';

/** Written by the builder itself (`the_pages_fixture_is_what_the_builder_writes`). */
const load = (name: string) => JSON.parse(readText(new URL(`../../crates/corelens-path/fixtures/${name}.json`, import.meta.url))) as PathOutcome;
const core = load('path-outcome');
const firewall = load('path-outcome-firewall');
/** A switch that does not route, then its gateway, which has no route. */
const switched = load('path-outcome-switch');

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

  /** One hop of the fixture, as another device with another decision. */
  const hopOf = (over: Partial<PathHop>): PathHop => ({
    ...core.forward.paths[0]!.hops[0]!,
    matched: null, via: [], nextHop: null, nextHopMac: null, nextDevice: null, outInterface: null, l2: [], ecmp: 0, notes: [],
    ...over,
  });
  const traceOf = (hops: PathHop[], ending: PathTrace['paths'][number]['ending']): PathTrace => ({ ...core.forward, paths: [{ hops, ending }] });

  it('calls paths equal-cost only where a route has next hops of one cost', () => {
    expect(legLabel(core.forward, 1)).toBe('Equal-cost path 2 of 2');
    const leg = (out: string, nextHop: string) => ({
      hops: [hopOf({ device: 'FW-A', decision: 'sdwan' as const, outInterface: out, nextHop, matched: { prefix: '0.0.0.0/0', protocol: 'static', kind: 'static', distance: 1, metric: 0, nextHop, command: 'fib:kernel', table: 'forwarding' } })],
      ending: { kind: 'unmanaged' as const, at: 'FW-A', nextHop, mac: '02005e000001', name: null },
    });
    const sdwan: PathTrace = { ...core.forward, paths: [leg('wan1', '198.51.100.1'), leg('wan2', '203.0.113.1')] };
    expect(legLabel(sdwan, 0)).toBe('Possible path 1 of 2');
    expect(asTraceResult(sdwan).paths[0]![0]!.why).toBe('an SD-WAN rule matched before the routing table; it goes to 198.51.100.1 out of wan1.');
    // A way out with no next hop named (a dial-up member, a tunnel) is the interface, and no dash.
    const bare = (decision: 'sdwan' | 'default') => {
      const p = leg('ppp1', '198.51.100.1');
      return asTraceResult({ ...core.forward, paths: [{ ...p, hops: [{ ...p.hops[0]!, decision, nextHop: null }] }] }).paths[0]![0]!.why;
    };
    expect(bare('sdwan')).toBe('an SD-WAN rule matched before the routing table; it goes out of ppp1.');
    expect(bare('default')).toBe('only the default route matched; it goes out of ppp1.');
    // Two gateways a source may use are no two routes either.
    const gateways: PathTrace = { ...core.forward, source: { ...core.forward.source!, starts: ['R1', 'R2'] } };
    expect(legLabel(gateways, 0)).toBe('Possible path 1 of 2');
    const md = toMarkdown({ forward: sdwan, reverse: null, asymmetry: null, verify: null });
    expect(md).toContain('### Possible path 2 of 2');
    expect(md).not.toContain('Equal-cost');
  });

  it('writes a MAC address with its separators', () => {
    const said = endingText({ kind: 'unmanaged', at: 'R4', nextHop: '198.51.100.114', mac: '02005e000114', name: null });
    expect(said).toContain('198.51.100.114 (02:00:5e:00:01:14)');
  });

  it('says from where to where the way back goes', () => {
    expect(toMarkdown(core)).toContain(`From ${core.reverse!.from} to ${core.reverse!.to}.`);
  });

  // A walk that ended on a device with nothing read there once wrote that
  // hop as the device's own address, and the page, the application page
  // and the report all said the packet had arrived on it.
  it('says nothing of arrival for a hop the walk ended on without a decision', () => {
    const reason = 'No routing table was collected from SW1.';
    const hop = hopOf({ device: 'SW1', decision: 'stopped' });
    const trace = traceOf([hop], { kind: 'insufficient', at: 'SW1', reason });
    const tr = asTraceResult(trace);
    expect(tr.kind).toBe('insufficient');
    const shown = tr.paths[0]![0]!;
    expect(shown).toMatchObject({ device: 'SW1', prefix: '', protocol: '', nextHop: null, step: 'stopped' });
    expect(shown.table).toBeUndefined();
    expect(shown.why).toContain(reason);
    expect(shown.why).not.toMatch(/arrived|owns|longest match|attached/);
    const account = applicationNarrative(tr, { source: 'SW1', destination: hop.dst }).join(' ');
    expect(account).toContain('SW1 is as far as the path is followed.');
    expect(account).toContain(reason);
    expect(account).not.toMatch(/itself|connected|attached to|selects/);
    // The same for a device that has no route: the reason, not an arrival.
    const dropped = asTraceResult(traceOf([hop], { kind: 'dropped', at: 'SW1', reason: 'SW1 has no route to 203.0.113.50 in the global table.' }));
    expect(dropped.paths[0]![0]!.why).toContain('SW1 has no route to 203.0.113.50');
    expect(toMarkdown({ forward: trace, reverse: null, asymmetry: null, verify: null })).toContain('| 1 | SW1 | none read |');
  });

  it('reads the builder\u2019s own path from a switch that does not route', () => {
    const tr = asTraceResult(switched.forward);
    expect(tr.kind).toBe('unreachable');
    const [sw, gw] = tr.paths[0]!;
    expect(sw).toMatchObject({ device: 'SW1', step: 'gateway', prefix: '', protocol: 'gateway', nextHop: '192.0.2.1', outInterface: 'Vlan9' });
    expect(sw!.why).toBe('has no routing table in this collection; as a host on its subnet it hands the packet to the gateway there, 192.0.2.1, out of Vlan9.');
    expect(gw).toMatchObject({ device: 'R1', step: 'stopped', prefix: '', protocol: '', nextHop: null });
    expect(gw!.why).toBe('is as far as the path is followed. R1 has no route to 203.0.113.50 in the global table.');
    const page = buildApplicationPage(tr, { source: 'SW1', destination: '203.0.113.50' });
    const labels = page.nodes.map((n) => (n.data as { label?: string }).label);
    expect(labels).toContain('Unresolved');
    expect(labels).not.toContain('203.0.113.50');
    const csv = toCsv(switched).split('\n');
    expect(csv[1]).toMatch(/^forward,1,1,SW1,,default,192\.0\.2\.21,203\.0\.113\.50,gateway,,,192\.0\.2\.1,R1,Vlan9,/);
    expect(csv[2]).toMatch(/^forward,1,2,R1,Vlan9,default,192\.0\.2\.21,203\.0\.113\.50,stopped,,,,,,/);
  });

  it('says a host handing its packet to its gateway as that, not as a route it matched', () => {
    const hop = hopOf({ device: 'SW1', decision: 'gateway', nextHop: '192.0.2.1', nextDevice: 'R1', outInterface: 'Vlan9', notes: ['192.0.2.1 is taken to be its gateway: the FHRP address on its subnet 192.0.2.0/24.'] });
    const tr = asTraceResult(traceOf([hop], { kind: 'unmanaged', at: 'R1', nextHop: '198.51.100.9', mac: null, name: null }));
    const shown = tr.paths[0]![0]!;
    expect(shown).toMatchObject({ device: 'SW1', prefix: '', protocol: 'gateway', nextHop: '192.0.2.1', outInterface: 'Vlan9', step: 'gateway' });
    expect(shown.why).toContain('192.0.2.1');
    expect(shown.why).not.toMatch(/longest match|default route|\(\)/);
    expect(shown.notes?.join(' ')).toContain('taken to be its gateway');
    const account = applicationNarrative(tr, { source: 'SW1', destination: hop.dst }).join(' ');
    expect(account).toContain('SW1 keeps no routing table in this collection and hands the traffic to the gateway of its subnet, 192.0.2.1 out of Vlan9.');
    expect(account).not.toMatch(/selects/);
  });

  // A forwarding table names no protocol for a route it was given, and
  // where the routing table held no such prefix either the page wrote an
  // empty pair of brackets.
  it('writes no empty brackets where no protocol is named', () => {
    const first = core.forward.paths[0]!.hops[0]!;
    const hop: PathHop = { ...first, matched: { ...first.matched!, protocol: '', kind: '', table: 'forwarding', command: 'fib:show_ip_cef' } };
    const shown = asTraceResult(traceOf([hop], core.forward.paths[0]!.ending)).paths[0]![0]!;
    expect(shown.protocol).toBe('');
    expect(shown.why).not.toContain('()');
    expect(shown.why).toContain(`${first.matched!.prefix} is the longest match`);
    // With one, it is in the brackets as before.
    expect(asTraceResult(core.forward).paths[0]![0]!.why).toContain(`${first.matched!.prefix} (ospf) is the longest match`);
  });

  it('says which table a subnet read from the device\u2019s own addresses came from', () => {
    const hop = hopOf({ device: 'SW1', decision: 'connected', outInterface: 'Vlan9', matched: { prefix: '192.0.2.0/24', protocol: 'connected', kind: 'connected', distance: null, metric: null, nextHop: null, command: 'show_interfaces', table: 'addresses' } });
    const shown = asTraceResult(traceOf([hop], { kind: 'delivered', device: null, endpoint: null })).paths[0]![0]!;
    expect(shown).toMatchObject({ prefix: '192.0.2.0/24', protocol: 'connected', table: 'addresses' });
    expect(shown.why).toBe('has 192.0.2.0/24 attached on Vlan9.');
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

describe('what a hop says it was decided by', () => {
  it('names the command as it was typed, in the words of the step where no more was kept', () => {
    const typed = JSON.parse(JSON.stringify(core)) as PathOutcome;
    const m = typed.forward.paths[0]!.hops[0]!.matched!;
    Object.assign(m, { command: 'fib:show_forwarding_ipv4_route_vrf_vrf', sent: 'show forwarding ipv4 route vrf USERS', table: 'forwarding' });
    expect(asTraceResult(typed.forward).paths[0]![0]!.notes?.join(' ')).toContain('(show forwarding ipv4 route vrf USERS)');
    delete m.sent;
    m.command = 'fib:show_ip_cef';
    expect(asTraceResult(typed.forward).paths[0]![0]!.notes?.join(' ')).toContain('(show ip cef)');
  });

  it('tells a table with no route from one nobody read', () => {
    const at = (ending: PathOutcome['forward']['paths'][number]['ending']) => {
      const hop = { ...core.forward.paths[0]!.hops[0]!, decision: 'stopped' as const, matched: null };
      return decisionText({ hops: [hop], ending }, 0);
    };
    expect(at({ kind: 'dropped', at: 'LEAF-3', reason: 'LEAF-3 has no route to 192.0.2.9 in VRF USERS.' })).toBe('no route');
    expect(at({ kind: 'insufficient', at: 'SW1', reason: 'No routing table was collected from SW1.' })).toBe('none read');
  });
});
