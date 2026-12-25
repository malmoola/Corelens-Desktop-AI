import { describe, expect, it } from 'vitest';
import {
  csvCell,
  eventsToCsv,
  linksToCsv,
  nodesToCsv,
  parseCsv,
} from './csv';
import { guessMapping, headerRowOf, mapRows, type MappedDevices, type MappedLinks } from './columnMap';
import type { EventRow } from '../types/domain';

/** A file read the way the import reads it: the header found, its columns
 *  guessed, the rows mapped. */
function importDevices(text: string): MappedDevices {
  const grid = parseCsv(text);
  const at = headerRowOf(grid);
  return mapRows(grid, guessMapping(grid[at] ?? [], 'devices'), 'devices', at) as MappedDevices;
}
function importLinks(text: string): MappedLinks {
  const grid = parseCsv(text);
  const at = headerRowOf(grid);
  return mapRows(grid, guessMapping(grid[at] ?? [], 'links'), 'links', at) as MappedLinks;
}

describe('csv writing', () => {
  it('quotes separators, quotes and newlines', () => {
    expect(csvCell('a,b')).toBe('"a,b"');
    expect(csvCell('say "hi"')).toBe('"say ""hi"""');
    expect(csvCell('one\ntwo')).toBe('"one\ntwo"');
  });

  it('neutralises spreadsheet formula injection in device names', () => {
    expect(csvCell('=cmd|calc')).toBe("'=cmd|calc");
    expect(csvCell('@SUM(A1)')).toBe("'@SUM(A1)");
  });

  /** Test case 18. */
  it('exports transitions with timestamp, target, type, rtt and message', () => {
    const e: EventRow = {
      id: '1',
      projectId: 'p',
      sessionId: 's',
      timestampMs: 1700000000000,
      objectType: 'node',
      objectId: 'n1',
      objectName: 'CORE-SW-01',
      eventType: 'transition',
      previousStatus: 'healthy',
      currentStatus: 'down',
      probeType: 'icmp',
      target: '10.10.20.2',
      rttMs: null,
      message: 'Request timed out',
    };
    const csv = eventsToCsv([e]);
    const [header, row] = csv.split('\r\n');
    expect(header).toContain('previous_status,current_status');
    expect(row).toContain('CORE-SW-01');
    expect(row).toContain('healthy,down');
    expect(row).toContain('10.10.20.2');
    expect(row).toContain('Request timed out');
  });
});

describe('csv reading', () => {
  it('handles quoted fields and CRLF', () => {
    expect(parseCsv('a,b\r\n"1,1",2\r\n')).toEqual([
      ['a', 'b'],
      ['1,1', '2'],
    ]);
  });

  it('imports nodes and reports unusable rows instead of silently dropping them', () => {
    const { rows, errors } = importDevices(
      'name,type,ip,probe type,port,tags\nFW-01,firewall,10.0.0.1,icmp,,edge;hq\n,router,10.0.0.2,icmp,,\n',
    );
    expect(rows).toHaveLength(1);
    expect(rows[0]?.tags).toEqual(['edge', 'hq']);
    expect(errors[0]).toContain('Row 3');
  });

  it('defaults an unrecognised health rule instead of failing the import', () => {
    const { rows } = importLinks('source name,target name,health rule\nA,B,nonsense\n');
    expect(rows[0]?.healthRule).toBe('both-endpoints');
  });
});

describe('writing the diagram back out', () => {
  const nodes = [
    {
      label: 'CORE-SW', type: 'core-switch', address: '10.0.0.1',
      probeType: 'icmp', notes: 'Rack 4', tags: ['site-hq', 'discovered'],
    },
    {
      label: 'Web, staging', type: 'server', address: '10.0.0.8',
      probeType: 'tcp', port: 443, notes: '', tags: [],
    },
  ];

  it('writes a header the importer understands', () => {
    const { rows, errors } = importDevices(nodesToCsv(nodes));
    expect(errors).toEqual([]);
    expect(rows).toHaveLength(2);
  });

  it('survives a round trip unchanged', () => {
    // The whole point. If this drifts, a diagram exported to a spreadsheet
    // comes back as a different diagram.
    const { rows } = importDevices(nodesToCsv(nodes));
    expect(rows[0]).toEqual({
      name: 'CORE-SW', type: 'core-switch', address: '10.0.0.1',
      probeType: 'icmp', port: undefined, notes: 'Rack 4',
      tags: ['site-hq', 'discovered'],
    });
    expect(rows[1]!.port).toBe(443);
  });

  it('keeps a name containing a comma in one cell', () => {
    // "Web, staging" split across two columns would shift every field after
    // it and silently corrupt the type of that row.
    const { rows } = importDevices(nodesToCsv(nodes));
    expect(rows[1]!.name).toBe('Web, staging');
    expect(rows[1]!.type).toBe('server');
  });

  it('writes links the importer reads back', () => {
    const links = [
      {
        source: 'CORE-SW', target: 'ACC-SW', sourcePort: 'Gi1/0/1',
        targetPort: 'Gi0/1', label: 'Uplink', healthRule: 'both-endpoints',
      },
    ];
    const { rows, errors } = importLinks(linksToCsv(links));
    expect(errors).toEqual([]);
    expect(rows[0]).toEqual(links[0]);
  });

  it('carries every fact discovery can learn, for profiling', () => {
    // The export includes everything discovery learns — MAC, name, IP,
    // vendor and the rest — because it is read to profile an estate, not
    // only to re-import a diagram.
    const csv = nodesToCsv([
      {
        label: 'LAB-CORE-SW1', type: 'switch', address: '192.168.77.7',
        probeType: 'icmp', tags: ['core'],
        vendor: 'Cisco Systems', model: 'WS-C2960CX-8PC-L',
        serial: 'FOC0000TEST', assetTag: 'ASSET-1',
        hostname: 'LAB-CORE-SW1.lab.local', mac: 'cc:7f:75:00:00:03', vlan: '10',
        osVersion: 'Cisco IOS Software, C2960CX Software, Version 15.2(7)E',
        switchPort: 'CORE-SW Gi1/0/1', openPorts: '22/SSH, 443/HTTPS',
        discoveredVia: 'Logged in', site: 'HQ', rack: 'R1', role: 'access',
      },
    ]);
    const [header, row] = csv.split('\r\n');
    for (const column of ['MAC address', 'VLAN', 'Software', 'Connects to',
                          'Open ports', 'Found by', 'Hostname', 'Serial number']) {
      expect(header, `missing column ${column}`).toContain(column);
    }
    expect(row).toContain('cc:7f:75:00:00:03');
    expect(row).toContain('FOC0000TEST');
    expect(row).toContain('22/SSH');
    expect(row).toContain('Logged in');
    // A value with a comma in it must not shift every column after it.
    expect(row).toContain('"Cisco IOS Software, C2960CX Software, Version 15.2(7)E"');
  });

  it('still gives a device nothing is known about its own row', () => {
    // A row per device, even an empty one: a profile with holes is useful and
    // a profile that silently drops hosts is not.
    const csv = nodesToCsv([
      { label: 'Unknown box', type: 'generic', address: '', probeType: 'manual', tags: [] },
    ]);
    const rows = csv.split('\r\n');
    expect(rows).toHaveLength(2);
    expect(rows[1]).toContain('Unknown box');
  });

  it('carries a device’s own ports there and back, and adds no column where no device has one', () => {
    const sw = { label: 'EDGE-B', type: 'access-switch', address: '192.0.2.1', probeType: 'icmp', tags: [] };
    expect(nodesToCsv([sw])).not.toContain('SSH port');
    const { rows } = importDevices(nodesToCsv([{ ...sw, sshPort: 2202, telnetPort: 2323 }, sw]));
    expect(rows.map((r) => [r.sshPort, r.telnetPort])).toEqual([[2202, 2323], [undefined, undefined]]);
  });

  it('writes an empty diagram as a header and nothing else', () => {
    const { rows, errors } = importDevices(nodesToCsv([]));
    expect(rows).toEqual([]);
    expect(errors).toEqual([]);
  });
});

describe("a stack's serials through the CSV", () => {
  it('survives the comma inside the cell', () => {
    // The field holds a list, and the separator is the one thing CSV is worst
    // at. The writer quotes the cell; this proves the reader gets it back.
    const csv = nodesToCsv([{
      label: 'ACC-STACK-01', type: 'access-switch', address: '192.0.2.31',
      probeType: 'icmp', tags: [], serial: 'FOC1932X0AA, FOC1932X0BB, FOC1932X0CC',
    }]);
    expect(csv).toContain('"FOC1932X0AA, FOC1932X0BB, FOC1932X0CC"');
    const { rows, errors } = importDevices(csv);
    expect(errors).toEqual([]);
    expect(rows[0]?.serial).toBe('FOC1932X0AA, FOC1932X0BB, FOC1932X0CC');
    expect(rows[0]?.name).toBe('ACC-STACK-01');
  });

  it('carries vendor, model and asset tag with it', () => {
    const csv = nodesToCsv([{
      label: 'CORE-SW-01', type: 'core-switch', address: '192.0.2.20',
      probeType: 'icmp', tags: [], vendor: 'Example', model: 'Model 9000',
      serial: 'EXA9000A001', assetTag: 'ASSET-4471',
    }]);
    const { rows } = importDevices(csv);
    expect(rows[0]).toMatchObject({
      vendor: 'Example', model: 'Model 9000',
      serial: 'EXA9000A001', assetTag: 'ASSET-4471',
    });
  });

  it('still reads a sheet written before those columns existed', () => {
    const { rows, errors } = importDevices('Name,Type,IP\r\nSW-01,access-switch,192.0.2.31');
    expect(errors).toEqual([]);
    expect(rows[0]?.name).toBe('SW-01');
    expect(rows[0]?.serial).toBeUndefined();
  });
});
