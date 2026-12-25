import { describe, expect, it } from 'vitest';
import { parseCsv } from './csv';
import type { QueryAnswer, TracerouteHopDto } from './ipc';
import { locateCsv, pathCheckCsv, tracertCsv, whereIsCsv } from './resultsCsv';
import type { WhereHit } from './whereIs';

const hit = (over: Partial<WhereHit>): WhereHit => ({
  mac: '00:00:5e:00:53:01', address: '192.0.2.60', hostname: 'PRINTER-2F', vendor: 'Example Maker', deviceClass: null,
  seenBy: 'ACCESS-SW1', port: 'Gi0/7', vlan: '14', portPopulation: 1, sharedPort: false, isDevice: false, matchedOn: 'mac', ...over,
});

describe('whereIsCsv', () => {
  it('writes a header and one row per hit, as the table shows them', () => {
    const rows = parseCsv(whereIsCsv([hit({}), hit({ hostname: null, isDevice: true, seenBy: 'FW1', port: '', sharedPort: false, matchedOn: 'hostname' })]));
    expect(rows[0]).toEqual(['What', 'Address', 'MAC', 'Seen by', 'Port', 'Shared port', 'VLAN', 'Maker', 'Crawled device', 'Matched on']);
    expect(rows[1]).toEqual(['PRINTER-2F', '192.0.2.60', '00:00:5e:00:53:01', 'ACCESS-SW1', 'Gi0/7', '', '14', 'Example Maker', '', 'mac']);
    // A crawled device in its own right is named by itself, not seen by anything.
    expect(rows[2]?.slice(0, 4)).toEqual(['FW1', '192.0.2.60', '00:00:5e:00:53:01', '']);
    expect(rows[2]?.[8]).toBe('yes');
  });

  it('never lets a name a device reported start a formula', () => {
    const csv = whereIsCsv([
      hit({ hostname: '=HYPERLINK("http://example.invalid","x")', vendor: '+cmd', port: '-1+1', vlan: '@SUM(A1)' }),
      hit({ hostname: '\tTAB', vendor: '\rCR' }),
    ]);
    const rows = parseCsv(csv);
    expect(rows[1]?.[0]).toBe('\'=HYPERLINK("http://example.invalid","x")');
    expect(rows[1]?.[7]).toBe("'+cmd");
    expect(rows[1]?.[4]).toBe("'-1+1");
    expect(rows[1]?.[6]).toBe("'@SUM(A1)");
    expect(rows[2]?.[0]).toBe("'\tTAB");
    expect(rows[2]?.[7]).toBe("'\rCR");
  });

  it('quotes commas and quotes rather than splitting the row', () => {
    const rows = parseCsv(whereIsCsv([hit({ hostname: 'Printer, "2F"' })]));
    expect(rows[1]?.[0]).toBe('Printer, "2F"');
    expect(rows[1]).toHaveLength(10);
  });
});

describe('locateCsv', () => {
  it('writes each fact with its evidence and the run', () => {
    const cite = { run: 'col-1', runSource: 'live', device: 'dev-acc-1', table: 'mac_table', command: 'show mac address-table', seq: 3, at: 0, atKind: 'reply', handle: 'ev:col-1/dev-acc-1/3/mac_table/abc' };
    const answer = {
      query: 'locate', run: 'col-1', runSource: 'live', runStarted: '', runStartedMs: 0, times: '',
      facts: [{ device: 'ACC-1', says: '=seen on ACC-1', fields: { port: 'Gi1/0/1', vlan: '10' }, cites: [cite], likeliest: true }],
      coverage: [], notes: [], shown: 1, total: 1,
    } as unknown as QueryAnswer;
    const rows = parseCsv(locateCsv(answer, (c) => `${c.command} on ${c.device}`, '2026-11-30 09:00:00'));
    expect(rows[0]).toEqual(['Device', 'Port', 'VLAN', 'Likeliest', 'Says', 'Evidence', 'Handles', 'Run']);
    expect(rows[1]).toEqual(['ACC-1', 'Gi1/0/1', '10', 'yes', "'=seen on ACC-1", 'show mac address-table on dev-acc-1', 'ev:col-1/dev-acc-1/3/mac_table/abc', '2026-11-30 09:00:00']);
  });
});

describe('tracertCsv', () => {
  it('writes a row per router of each hop, silent hops as silent', () => {
    const hops: TracerouteHopDto[] = [
      { hop: 1, probes: [{ host: '192.0.2.1', rttMs: 1.2 }, { host: '192.0.2.1', rttMs: 1 }] },
      { hop: 2, probes: [{ host: null, rttMs: null }] },
      { hop: 3, probes: [{ host: '198.51.100.7', rttMs: 5 }, { host: '198.51.100.8', rttMs: 6 }] },
    ];
    const rows = parseCsv(tracertCsv(hops, (h) => (h === '192.0.2.1' ? 'EDGE' : null), new Set([3])));
    expect(rows).toEqual([
      ['Hop', 'Address', 'RTT ms', 'Device', 'Changed'],
      ['1', '192.0.2.1', '1.2 1', 'EDGE', ''],
      ['2', '*', '*', '', ''],
      ['3', '198.51.100.7', '5', '', 'yes'],
      ['3', '198.51.100.8', '6', '', 'yes'],
    ]);
  });

  it('guards a reverse name a resolver handed back', () => {
    const rows = parseCsv(tracertCsv([{ hop: 1, probes: [{ host: '=evil (192.0.2.1)', rttMs: 1 }] }], () => '@dev', new Set()));
    expect(rows[1]?.[1]).toBe("'=evil (192.0.2.1)");
    expect(rows[1]?.[3]).toBe("'@dev");
  });
});

describe('pathCheckCsv', () => {
  it('writes the check, its verdict and the drawn path', () => {
    const csv = pathCheckCsv({
      from: 'This machine', to: 'CORE (192.0.2.10)', protocol: 'tcp', port: 443, ok: false, detail: 'timed out',
      hops: [{ device: 'EDGE', status: 'up', linkAfter: 'down' }, { device: 'CORE', status: 'down', linkAfter: null }],
    });
    // The verdict and the path are two tables, a blank line between them.
    expect(csv).toContain('timed out\r\n\r\nStep,');
    const rows = parseCsv(csv);
    expect(rows[0]).toEqual(['From', 'To', 'Protocol', 'Port', 'Result', 'Detail']);
    expect(rows[1]).toEqual(['This machine', 'CORE (192.0.2.10)', 'tcp', '443', 'not reachable', 'timed out']);
    expect(rows[2]).toEqual(['Step', 'Device', 'Device status', 'Link to next']);
    expect(rows[3]).toEqual(['1', 'EDGE', 'up', 'down']);
    expect(rows[4]).toEqual(['2', 'CORE', 'down', '']);
  });

  it('says a check that was never made was not checked, and guards the detail', () => {
    const rows = parseCsv(pathCheckCsv({ from: 'A', to: 'B', protocol: 'icmp', port: null, ok: null, detail: '-Choose a login', hops: [] }));
    expect(rows[1]).toEqual(['A', 'B', 'icmp', '', 'not checked', "'-Choose a login"]);
    expect(rows).toHaveLength(2);
  });
});
