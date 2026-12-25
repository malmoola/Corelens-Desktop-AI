import { describe, expect, it } from 'vitest';

import type { AttachedDevice, CollectionRunSummary, CrawledDevice } from './ipc';
import { askableRun, askableRuns, factSays, readMore, runAge, whereIs } from './whereIs';

const attached = (a: Partial<AttachedDevice>): AttachedDevice => ({
  mac: '0000.5e00.5301',
  port: 'Gi0/1',
  address: null,
  vendor: null,
  hostname: null,
  class: null,
  vlan: null,
  portPopulation: 1,
  ...a,
});

const device = (d: Partial<CrawledDevice>): CrawledDevice =>
  ({
    hostname: 'LAB-ACCESS-SW1',
    address: '192.0.2.11',
    addresses: [{ ip: '192.0.2.11', interface: 'Vlan1', isManagement: false }],
    probeTarget: '192.0.2.11',
    class: 'switch',
    platform: 'WS-C2960CX-8PC-L',
    serial: 'FOC0000TEST',
    version: null,
    neighbors: [],
    hops: 0,
    reachedBy: 'ssh',
    attached: [],
    ...d,
  }) as CrawledDevice;

/** A printer on one port, a laptop sharing an uplink, and a phone on wi-fi. */
const estate: CrawledDevice[] = [
  device({
    attached: [
      attached({ mac: '00:0c:e6:00:00:a0', port: 'Gi0/7', vlan: '14', hostname: 'PRINTER-2F', vendor: 'Hewlett Packard' }),
      attached({ mac: '74:56:3c:00:00:01', port: 'Gi0/1', vlan: '1', portPopulation: 9, address: '192.0.2.50' }),
    ],
  }),
  device({
    hostname: 'LAB-FW1',
    address: '192.0.2.1',
    addresses: [{ ip: '192.0.2.1', interface: 'wan1', isManagement: false }],
    class: 'firewall',
    platform: 'FortiGate-60F',
    serial: 'FGT0000TEST',
    attached: [
      // A FortiGate reports a wireless client with the SSID where a switch
      // reports a port.
      attached({ mac: 'aa:bb:cc:00:00:01', port: 'CORP-WIFI', hostname: 'handset-7', vendor: 'Apple', address: '192.0.2.90' }),
    ],
  }),
];

describe('where is this', () => {
  it('finds a thing by its MAC however either side punctuates it', () => {
    for (const q of ['00:0c:e6:00:00:a0', '000c.e600.00a0', '000CE60000A0', '00-0c-e6-00-00-a0']) {
      const hits = whereIs(q, estate);
      expect(hits.length, q).toBe(1);
      expect(hits[0]!.seenBy).toBe('LAB-ACCESS-SW1');
      expect(hits[0]!.port).toBe('Gi0/7');
      expect(hits[0]!.vlan).toBe('14');
      expect(hits[0]!.matchedOn).toBe('mac');
    }
  });

  it('says when a port leads to another switch rather than to one thing', () => {
    const one = whereIs('00:0c:e6:00:00:a0', estate)[0]!;
    expect(one.sharedPort).toBe(false);
    const shared = whereIs('192.0.2.50', estate)[0]!;
    expect(shared.sharedPort).toBe(true);
    expect(shared.portPopulation).toBe(9);
  });

  it('calls a port shared only where it is a switch port', () => {
    // A firewall's interface carries a network, however one engine counts it.
    const fw = device({
      hostname: 'FW1', class: 'firewall',
      attached: [attached({ mac: '0000.5e00.5350', port: 'internal', portKind: 'l3_interface', portPopulation: 30 }), attached({ mac: '0000.5e00.5351', port: 'guest', portKind: 'ssid', portPopulation: 12 })],
    });
    expect(whereIs('0000.5e00.5350', [fw])[0]).toMatchObject({ port: 'internal', sharedPort: false });
    expect(whereIs('0000.5e00.5351', [fw])[0]).toMatchObject({ port: 'guest', sharedPort: false });
  });

  it('answers a wireless client with the SSID it is on', () => {
    const hits = whereIs('handset-7', estate);
    expect(hits).toHaveLength(1);
    expect(hits[0]!.port).toBe('CORP-WIFI');
    expect(hits[0]!.seenBy).toBe('LAB-FW1');
  });

  it('finds everything a maker made', () => {
    const hits = whereIs('hewlett', estate);
    expect(hits).toHaveLength(1);
    expect(hits[0]!.hostname).toBe('PRINTER-2F');
    expect(hits[0]!.matchedOn).toBe('vendor');
  });

  it('finds a crawled device in its own right, not only things on its ports', () => {
    const hits = whereIs('LAB-FW1', estate);
    expect(hits).toHaveLength(1);
    expect(hits[0]!.isDevice).toBe(true);
    expect(hits[0]!.deviceClass).toBe('firewall');
  });

  it('matches an address by leading octets but does not match a bare number everywhere', () => {
    expect(whereIs('192.0.2', estate).length).toBeGreaterThan(1);
    // `14` is a VLAN on one row; it must not also match every address holding 14.
    const vlanHits = whereIs('14', estate);
    expect(vlanHits.every((h) => h.matchedOn !== 'address')).toBe(true);
  });

  it('puts the surest match first', () => {
    // A maker's name that happens to contain the hex of somebody else's MAC
    // is a real hazard: `aabbcc` is both an OUI and a plausible substring.
    // The row that actually holds that MAC must come first.
    const withDecoy: CrawledDevice[] = [
      ...estate,
      device({
        hostname: 'LAB-ACCESS-SW2',
        address: '192.0.2.12',
        addresses: [{ ip: '192.0.2.12', interface: 'Vlan1', isManagement: false }],
        attached: [attached({ mac: '11:22:33:00:00:09', port: 'Gi0/2', vendor: 'aabbcc Systems' })],
      }),
    ];
    const hits = whereIs('aabbcc000001', withDecoy);
    expect(hits[0]!.matchedOn).toBe('mac');
    expect(hits[0]!.hostname).toBe('handset-7');
  });

  it('an empty query asks nothing rather than returning the estate', () => {
    expect(whereIs('', estate)).toEqual([]);
    expect(whereIs('   ', estate)).toEqual([]);
  });

  it('finds nothing when nothing matches, rather than guessing', () => {
    expect(whereIs('nothing-like-this', estate)).toEqual([]);
  });
});

describe('the collection run a question goes to', () => {
  const run = (r: Partial<CollectionRunSummary>): CollectionRunSummary => ({
    id: 'col-1', projectId: 'p', seed: '192.0.2.1', startedMs: 1000, finishedMs: 2000, status: 'finished',
    planOnly: false, diagnosticDir: null, source: 'live', devices: 3, ...r,
  });

  it('is the newest that collected something and has finished', () => {
    const runs = [
      run({ id: 'old', startedMs: 1000 }),
      run({ id: 'plan', startedMs: 5000, planOnly: true }),
      run({ id: 'empty', startedMs: 6000, devices: 0 }),
      run({ id: 'busy', startedMs: 7000, status: 'running' }),
      run({ id: 'new', startedMs: 4000, source: 'import' }),
    ];
    expect(askableRun(runs)?.id).toBe('new');
    expect(askableRun([run({ planOnly: true })])).toBeNull();
    expect(askableRun([])).toBeNull();
  });

  it('lists every run that can be asked, and names one that read more where a run found nothing', () => {
    const small = run({ id: 'small', startedMs: 9000, devices: 2 });
    const full = run({ id: 'full', startedMs: 1000, devices: 7 });
    const runs = askableRuns([full, run({ id: 'plan', startedMs: 5000, planOnly: true }), small]);
    expect(runs.map((r) => r.id)).toEqual(['small', 'full']);
    expect(readMore(runs, small)?.id).toBe('full');
    expect(readMore(runs, full)).toBeNull();
  });

  it('leaves the run and the time out of what a fact says, which are said once above it and beside its command', () => {
    expect(factSays('CORE-1 resolved 192.0.2.10 to 0200.0c21.0040 on Vlan100 in the run of 2026-12-25 04:46:25 UTC, read at 2026-12-25 04:46:30 UTC'))
      .toBe('CORE-1 resolved 192.0.2.10 to 0200.0c21.0040 on Vlan100');
    expect(factSays('0200.0c21.0040 was seen on ACC-1 Gi1/0/1 in VLAN 10 in the run of 2026-12-25 04:46:25 UTC, read at 2026-12-25 04:46:30 UTC; it is not a trunk'))
      .toBe('0200.0c21.0040 was seen on ACC-1 Gi1/0/1 in VLAN 10; it is not a trunk');
    expect(factSays('CORE-1 has 192.0.2.1 in the run from files imported 2026-12-25 04:46:30 UTC')).toBe('CORE-1 has 192.0.2.1');
    expect(factSays('CORE-1 has 192.0.2.1 in the run of 2026-12-25 04:46:25 UTC (no time recorded)')).toBe('CORE-1 has 192.0.2.1');
    expect(factSays('ports in running order')).toBe('ports in running order');
  });

  it('says how old it is in the largest whole unit', () => {
    const now = 10 * 86_400_000;
    expect(runAge(now - 20_000, now)).toBe('just now');
    expect(runAge(now - 60_000, now)).toBe('1 minute ago');
    expect(runAge(now - 59 * 60_000, now)).toBe('59 minutes ago');
    expect(runAge(now - 3 * 3_600_000, now)).toBe('3 hours ago');
    expect(runAge(now - 47 * 3_600_000, now)).toBe('47 hours ago');
    expect(runAge(now - 3 * 86_400_000, now)).toBe('3 days ago');
    expect(runAge(now + 5_000, now)).toBe('just now');
  });
});
