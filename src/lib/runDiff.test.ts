import { describe, expect, it } from 'vitest';

import type { CollectionDiff, CrawledDevice } from './ipc';
import { asDiffRows, diffCrawls, wholeCrawls, diffCsv, diffMarkdown, diffSessions, groupedFacts, type ProbeSummary } from './runDiff';

const sum = (probeId: string, over: Partial<ProbeSummary>): ProbeSummary => ({ probeId, samples: 100, healthy: 100, warning: 0, down: 0, avgRttMs: 2, p95RttMs: 4, ...over });
const name = (id: string) => ({ a: 'CORE ping', b: 'WEB https', c: 'DNS', d: 'OLD' })[id] ?? id;

describe('comparing validation sessions', () => {
  it('reports availability and latency that really changed, worst first', () => {
    const rows = diffSessions(
      [sum('a', {}), sum('b', { avgRttMs: 20, p95RttMs: 30 }), sum('d', {}), sum('c', { avgRttMs: 1, p95RttMs: 1 })],
      [sum('a', { healthy: 90, down: 10 }), sum('b', { avgRttMs: 40, p95RttMs: 90 }), sum('c', { avgRttMs: 2, p95RttMs: 3 }), sum('e', {})],
      name,
    );
    expect(rows.map((r) => [r.subject, r.change, r.before, r.after])).toEqual([
      ['CORE ping', 'Less available', '100%', '90%'],
      ['WEB https', 'Slower at the 95th percentile', '30 ms', '90 ms'],
      ['WEB https', 'Slower on average', '20 ms', '40 ms'],
      ['e', 'Only in the second session', '—', '100% up, 2 ms'],
      ['OLD', 'Only in the first session', '100% up, 2 ms', '—'],
    ]);
  });
});

const dev = (hostname: string, over: Partial<CrawledDevice> = {}): CrawledDevice => ({
  hostname, address: '192.0.2.1', addresses: [], probeTarget: '', class: 'switch', platform: null, serial: null, version: null,
  neighbors: [], hops: 0, reachedBy: 'ssh', attached: [], ...over,
});

describe('two devices of one name in two crawls', () => {
  // Devices were paired by name alone, each run keeping the last of a
  // name: of two switches both called `Switch` one was compared with itself
  // and the other not at all.
  const pair = (firstVersion: string) => [
    dev('Switch', { address: '192.0.2.11', version: firstVersion }),
    dev('Switch', { address: '192.0.2.12', version: '15.2(6)E' }),
  ];

  it('are each compared with themselves', () => {
    const rows = diffCrawls(pair('15.2(6)E'), pair('15.2(7)E'));
    expect(rows.filter((r) => r.change === 'Firmware changed')).toHaveLength(1);
    expect(rows[0]).toMatchObject({ subject: 'Switch (192.0.2.11)', before: '15.2(6)E', after: '15.2(7)E' });
    // Listed the other way round in the later run, nothing more is reported.
    expect(diffCrawls(pair('15.2(6)E'), [...pair('15.2(7)E')].reverse())).toHaveLength(1);
  });

  it('are each missed when gone', () => {
    const rows = diffCrawls(pair('15.2(6)E'), [dev('Switch', { address: '192.0.2.12', version: '15.2(6)E' })]);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ subject: 'Switch (192.0.2.11)', change: 'Device gone' });
  });

  it('are one device by its serial, whatever address it was reached on', () => {
    const before = [dev('SW-A', { address: '192.0.2.11', serial: 'FIXTURE0001', version: '1' })];
    const after = [dev('SW-A', { address: '192.0.2.99', serial: 'FIXTURE0001', version: '2' })];
    const rows = diffCrawls(before, after);
    expect(rows.map((r) => r.change)).toEqual(['Firmware changed']);
    expect(rows[0]!.subject).toBe('SW-A');
  });
});

describe('comparing crawls', () => {
  it('finds firmware, ports, neighbours, routes and devices that changed', () => {
    const nb = (n: string, port: string) => ({ deviceId: n, shortName: n, addresses: [], localInterface: port, remoteInterface: null, platform: null, serial: null, capabilities: [], version: null, class: 'switch' as const, discoveredBy: 'cdp' as const, chassisId: null, vendor: null });
    const port = (p: string, status: string) => ({ port: p, description: '', status, vlan: '1', duplex: '', speed: '', media: '' });
    const route = (prefix: string, hop: string) => ({ family: 4 as const, prefix, code: 'S', protocol: 'static', nextHops: [hop], interface: null, distance: 1, metric: 0 });
    const rows = diffCrawls(
      [dev('CORE', { version: '15.2(6)E', ports: [port('Gi0/1', 'connected'), port('Gi0/2', 'notconnect')], neighbors: [nb('ACC1', 'Gi0/1')], routes: [route('0.0.0.0/0', '192.0.2.254')] }), dev('GONE')],
      [dev('CORE', { version: '15.2(7)E', ports: [port('Gi0/1', 'notconnect'), port('Gi0/2', 'connected')], neighbors: [nb('ACC2', 'Gi0/2')], routes: [route('0.0.0.0/0', '192.0.2.253')] }), dev('NEW', { platform: 'C9200' })],
    );
    expect(rows.map((r) => [r.subject, r.change])).toEqual([
      ['CORE', 'Neighbour lost'],
      ['CORE', 'Route withdrawn'],
      ['CORE Gi0/1', 'Port went down'],
      ['GONE', 'Device gone'],
      ['CORE', 'Firmware changed'],
      ['CORE', 'Neighbour gained'],
      ['CORE', 'Route added'],
      ['CORE Gi0/2', 'Port came up'],
      ['NEW', 'Device appeared'],
    ]);
  });
});

describe('a device one of the two crawls read in part', () => {
  const nb = (n: string, port: string) => ({ deviceId: n, shortName: n, addresses: [], localInterface: port, remoteInterface: null, platform: null, serial: null, capabilities: [], version: null, class: 'switch' as const, discoveredBy: 'cdp' as const, chassisId: null, vendor: null });
  const route = (prefix: string, hop: string) => ({ family: 4 as const, prefix, code: 'S', protocol: 'static', nextHops: [hop], interface: null, distance: 1, metric: 0 });
  const whole = dev('CORE', { neighbors: [nb('ACC1', 'Gi0/1')], routes: [route('0.0.0.0/0', '192.0.2.254')] });
  const cut = dev('CORE', { incomplete: { reason: 'time-limit', notRead: ['routes', 'neighbours'] } });

  it('has lost nothing the later crawl did not read, and says it was read in part', () => {
    const rows = diffCrawls([whole], [cut]);
    expect(rows.map((r) => [r.subject, r.change, r.after])).toEqual([
      ['CORE', 'Read in part', 'Read in part: the time allowed for one device ran out. Not read: routes, neighbours.'],
    ]);
  });

  it('has gained nothing the earlier crawl did not read', () => {
    const rows = diffCrawls([cut], [whole]);
    expect(rows.map((r) => [r.subject, r.change, r.before])).toEqual([
      ['CORE', 'Read in part', 'Read in part: the time allowed for one device ran out. Not read: routes, neighbours.'],
    ]);
  });
});

describe('a default route that changed', () => {
  it('is a route that changed, not a neighbour lost and another gained', () => {
    const wayOut = (address: string) => ({ deviceId: address, shortName: address, addresses: [{ ip: address, interface: null, isManagement: false }], localInterface: 'wan1', remoteInterface: null, platform: null, serial: null, capabilities: [], version: null, class: 'router' as const, discoveredBy: 'defaultRoute' as const, chassisId: null, vendor: null });
    const route = (hop: string) => ({ family: 4 as const, prefix: '0.0.0.0/0', code: 'S', protocol: 'static', nextHops: [hop], interface: 'wan1', distance: 10, metric: 0 });
    const rows = diffCrawls(
      [dev('FW1', { neighbors: [wayOut('203.0.113.1')], routes: [route('203.0.113.1')] })],
      [dev('FW1', { neighbors: [wayOut('203.0.113.5')], routes: [route('203.0.113.5')] })],
    );
    expect(rows.map((r) => r.change)).toEqual(['Route withdrawn', 'Route added']);
  });
});

describe('writing a comparison out', () => {
  const rows = [{ subject: 'CORE|1', change: 'Port went down', before: 'connected', after: '=notconnect', tone: 'worse' as const }];
  it('as Markdown', () => {
    expect(diffMarkdown('Crawls compared', 'Monday', 'Friday', rows)).toBe(
      '# Crawls compared\n\nFirst: Monday  \nSecond: Friday\n\n| What | Change | First | Second |\n| --- | --- | --- | --- |\n| CORE\\|1 | Port went down | connected | =notconnect |\n',
    );
    expect(diffMarkdown('T', 'a', 'b', [])).toMatch(/No differences\./);
  });
  it('as CSV, safe to open in a spreadsheet', () => {
    expect(diffCsv(rows)).toBe("What,Change,First,Second\r\nCORE|1,Port went down,connected,'=notconnect");
  });
});

// The report compared the two newest crawls whatever became of them: one
// closed ten seconds in, with three devices read, set against the forty of
// the crawl before it gave thirty-seven devices "gone".
describe('which crawls a report compares', () => {
  const run = (id: string, takenAt: number, status: string) => ({ id, takenAt, status });

  it('the two newest that ran to their end', () => {
    const got = wholeCrawls([run('c1', 1, 'complete'), run('c4', 4, 'running'), run('c3', 3, 'aborted'), run('c2', 2, 'complete'), run('c0', 0, 'complete')]);
    expect(got.pair?.map((r) => r.id)).toEqual(['c2', 'c1']);
    expect(got.later).toBe(2);
  });

  it('none where fewer than two did, and how many did', () => {
    expect(wholeCrawls([run('c2', 2, 'cancelled'), run('c1', 1, 'complete')])).toMatchObject({ pair: null, whole: 1, partial: 1 });
    expect(wholeCrawls([])).toMatchObject({ pair: null, whole: 0, partial: 0 });
  });
});

describe('two collection runs, fact by fact', () => {
  const diff: CollectionDiff = {
    changes: [{ kind: 'link', change: 'lost', subject: 'SW-A Gi1/0/1 — SW-B Gi1/0/2', before: 'cdp, confidence 1.0', after: '' }],
    counts: [{ kind: 'link', new: 0, lost: 1, changed: 0 }],
    facts: [
      { device: 'SW-B', table: 'interface', key: 'Gi1/0/2', change: 'changed', columns: [{ column: 'oper', before: 'up', after: 'down' }] },
      { device: 'SW-A', table: 'trunk', key: 'Po13', change: 'changed', columns: [{ column: 'allowed_vlans', before: '10,20,30,99', after: '10,20,99' }, { column: 'native_vlan', before: '1', after: '99' }] },
      { device: 'SW-A', table: 'arp', key: '192.0.2.50', change: 'lost', columns: [{ column: 'mac', before: '0000.5e00.5301', after: '' }] },
      { device: 'SW-A', table: 'arp', key: '192.0.2.51', change: 'new', columns: [{ column: 'mac', before: '', after: '0000.5e00.5302' }] },
    ],
  };

  it('follow the other changes, grouped by device and then table, with each column on both sides', () => {
    const rows = asDiffRows(diff);
    expect(rows.map((r) => [r.subject, r.change, r.before, r.after, r.tone])).toEqual([
      ['SW-A Gi1/0/1 — SW-B Gi1/0/2', 'link gone', 'cdp, confidence 1.0', '', 'worse'],
      ['SW-A arp 192.0.2.50', 'arp fact gone', 'mac: 0000.5e00.5301', '', 'worse'],
      ['SW-A arp 192.0.2.51', 'new arp fact', '', 'mac: 0000.5e00.5302', 'neutral'],
      ['SW-A trunk Po13', 'trunk fact changed', 'allowed_vlans: 10,20,30,99; native_vlan: 1', 'allowed_vlans: 10,20,99; native_vlan: 99', 'neutral'],
      ['SW-B interface Gi1/0/2', 'interface fact changed', 'oper: up', 'oper: down', 'neutral'],
    ]);
    expect(rows[3]!.fact).toEqual({ device: 'SW-A', table: 'trunk', key: 'Po13', columns: diff.facts[1]!.columns });
    expect(rows[0]!.fact).toBeUndefined();
  });

  it('number keys in number order, so Gi1/0/2 comes before Gi1/0/10', () => {
    const fact = (device: string, key: string): CollectionDiff['facts'][number] => ({ device, table: 'interface', key, change: 'changed', columns: [{ column: 'oper', before: 'up', after: 'down' }] });
    const many: CollectionDiff = { changes: [], counts: [], facts: [fact('SW-10', 'Gi1/0/1'), fact('SW-2', 'Gi1/0/10'), fact('SW-2', 'Gi1/0/2'), fact('SW-2', '192.0.2.100'), fact('SW-2', '192.0.2.20')] };
    expect(groupedFacts(many).map((f) => `${f.device} ${f.key}`)).toEqual(['SW-2 192.0.2.20', 'SW-2 192.0.2.100', 'SW-2 Gi1/0/2', 'SW-2 Gi1/0/10', 'SW-10 Gi1/0/1']);
  });

  it('an answer without facts gives the changes alone', () => {
    const older = { changes: diff.changes, counts: diff.counts } as unknown as CollectionDiff;
    expect(asDiffRows(older)).toHaveLength(1);
  });

  it('export device, table, key and each column, as Markdown and CSV', () => {
    const rows = asDiffRows(diff);
    const md = diffMarkdown('Collection runs compared', 'col-0', 'col-1', rows);
    expect(md).toContain('| SW-A Gi1/0/1 — SW-B Gi1/0/2 | link gone | cdp, confidence 1.0 |  |');
    expect(md).toContain('## Facts by device and table\n\n### SW-A\n\n| Table | Key | Change | Column | First | Second |');
    expect(md).toContain('| trunk | Po13 | trunk fact changed | allowed_vlans | 10,20,30,99 | 10,20,99 |');
    expect(md).toContain('| trunk | Po13 | trunk fact changed | native_vlan | 1 | 99 |');
    expect(md.indexOf('### SW-A')).toBeLessThan(md.indexOf('### SW-B'));
    const csv = diffCsv(rows).split('\r\n');
    expect(csv[0]).toBe('What,Change,First,Second,Device,Table,Key,Column');
    expect(csv[1]).toBe('SW-A Gi1/0/1 — SW-B Gi1/0/2,link gone,"cdp, confidence 1.0",,,,,');
    expect(csv).toContain('SW-A trunk Po13,trunk fact changed,"10,20,30,99","10,20,99",SW-A,trunk,Po13,allowed_vlans');
    expect(csv).toContain('SW-A trunk Po13,trunk fact changed,1,99,SW-A,trunk,Po13,native_vlan');
    expect(csv).toHaveLength(1 + 1 + 5);
  });
});
