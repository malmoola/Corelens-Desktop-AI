import { describe, expect, it } from 'vitest';

import { parseCsv } from './csv';
import {
  filterInventory,
  inventoryCsv,
  inventoryRowMatches,
  inventoryRows,
  inventoryWorkbook,
  modelVersions,
  parseInventoryQuery,
  sortInventory,
} from './inventoryTable';
import { releaseOf } from './release';
import { unzipStored } from './xlsxReadBack';
import { emptyDocument, type TopoNode } from '../state/store';
import type { LifecycleRow } from './lifecycle';

const device = (id: string, over: Record<string, unknown> = {}): TopoNode =>
  ({
    id, type: 'device', position: { x: 0, y: 0 },
    data: { label: id, deviceType: 'access-switch', tags: [], addresses: [], locked: false, maintenance: false, showDetails: true, ...over },
  }) as TopoNode;

const at = (address: string) => ({ addresses: [{ id: 'a', label: 'Mgmt', address, isPrimary: true }] });

/** Two models with mixed software, a device with no version, one with no
 *  model, and a drawn box that is not a device. */
const doc = () => {
  const d = emptyDocument();
  d.pages[0]!.nodes = [
    device('SW-1', { ...at('192.0.2.11'), vendor: 'Contoso', model: 'CS-9000', serial: 'FAKE0001', osVersion: 'Contoso OS Software, Version 4.1(2), RELEASE', site: 'Site A', rack: 'R1', rackU: 12, inventory: { collectedAt: 1_000, ports: [], vlans: [], routes: [], spanningTree: [] } }),
    device('SW-2', { ...at('192.0.2.12'), vendor: 'Contoso', model: 'CS-9000', serial: 'FAKE0002', osVersion: 'Contoso OS Software, Version 4.1(2), RELEASE', site: 'Site A' }),
    device('SW-10', { ...at('192.0.2.13'), vendor: 'Contoso', model: 'CS-9000', serial: 'FAKE0003', osVersion: 'Contoso OS Software, Version 4.0(9), RELEASE', site: 'Site B' }),
    device('SW-3', { ...at('192.0.2.14'), vendor: 'Contoso', model: 'CS-9000', serial: 'FAKE0004', site: 'Site B' }),
    device('FW-1', { ...at('192.0.2.1'), deviceType: 'firewall', vendor: 'Fabrikam', model: 'FX-100', osVersion: '7.2.5' }),
    device('FW-2', { ...at('192.0.2.2'), deviceType: 'firewall', vendor: 'Fabrikam', model: 'FX-100', osVersion: '7.4.1' }),
    device('PC-1', { ...at('192.0.2.50'), deviceType: 'workstation', osVersion: '10' }),
    device('box', { deviceType: 'rectangle', label: 'A box' }),
  ];
  return d;
};

const TABLE: LifecycleRow[] = [{ model: 'CS-9000', endOfSale: '2020-01-01', endOfSupport: '2030-01-01', note: '' }];

describe('the release a device runs', () => {
  it('is read from a version line where there is one, and is the whole text where not', () => {
    expect(releaseOf('Contoso OS Software, Version 4.1(2), RELEASE')).toBe('4.1(2)');
    expect(releaseOf('Example IOS XE Software, Version 17.09.04a')).toBe('17.09.04a');
    expect(releaseOf(' 7.2.5 ')).toBe('7.2.5');
    expect(releaseOf('')).toBe('');
  });
});

describe('inventory rows', () => {
  const rows = inventoryRows(doc(), TABLE, '2026-01-01');
  const by = (label: string) => rows.find((r) => r.label === label)!;

  it('has every device once and leaves drawn shapes out', () => {
    expect(rows.map((r) => r.label).sort()).toEqual(['FW-1', 'FW-2', 'PC-1', 'SW-1', 'SW-10', 'SW-2', 'SW-3']);
  });

  it('carries what the device is, where it is, what it runs and when it was last read', () => {
    expect(by('SW-1')).toMatchObject({
      address: '192.0.2.11', vendor: 'Contoso', model: 'CS-9000', serial: 'FAKE0001', release: '4.1(2)',
      software: 'Contoso OS Software, Version 4.1(2), RELEASE', site: 'Site A', rack: 'R1 U12', lastRead: 1_000, page: 'Page 1',
    });
    expect(by('SW-2').lastRead).toBeNull();
  });

  it('gives each device its lifecycle verdict from the table', () => {
    expect(by('SW-1').lifecycle).toBe('unsold');
    expect(by('FW-1').lifecycle).toBe('unknown');
  });

  it('flags the device whose release differs from the most common one of its model', () => {
    expect(by('SW-10')).toMatchObject({ drift: true, usual: '4.1(2)' });
    expect(by('SW-1').drift).toBe(false);
    expect(by('SW-2').drift).toBe(false);
  });

  it('flags nothing where no release is the most common', () => {
    // One each: neither is the model's usual release, and which is newer
    // is not claimed.
    expect(by('FW-1').drift).toBe(false);
    expect(by('FW-2').drift).toBe(false);
  });

  it('does not flag a device that reports no version, nor one with no model', () => {
    expect(by('SW-3')).toMatchObject({ release: '', drift: false });
    expect(by('PC-1').drift).toBe(false);
  });

  it('keeps two vendors apart even when they name a model alike', () => {
    const d = doc();
    d.pages[0]!.nodes.push(
      device('OTHER-1', { vendor: 'Northwind', model: 'CS-9000', osVersion: '1.0' }),
      device('OTHER-2', { vendor: 'Northwind', model: 'CS-9000', osVersion: '1.0' }),
      device('OTHER-3', { vendor: 'Northwind', model: 'CS-9000', osVersion: '1.0' }),
    );
    const r = inventoryRows(d, [], '2026-01-01');
    expect(r.find((x) => x.label === 'SW-1')!.drift).toBe(false);
    expect(r.find((x) => x.label === 'OTHER-1')!.drift).toBe(false);
  });
});

describe('counts per model and release', () => {
  it('lists each model with how many devices run each release, most first', () => {
    const counts = modelVersions(inventoryRows(doc(), [], '2026-01-01'));
    expect(counts.map((m) => [m.model, m.devices, m.versions.map((v) => `${v.release}:${v.count}`), m.usual])).toEqual([
      ['CS-9000', 4, ['4.1(2):2', '4.0(9):1', ':1'], '4.1(2)'],
      ['FX-100', 2, ['7.2.5:1', '7.4.1:1'], null],
    ]);
  });
});

describe('filtering the inventory', () => {
  const rows = inventoryRows(doc(), TABLE, '2026-01-01');
  const shown = (q: string) => rows.filter((r) => inventoryRowMatches(r, parseInventoryQuery(q))).map((r) => r.label).sort();

  it('matches a bare word anywhere a person would look', () => {
    expect(shown('fake0003')).toEqual(['SW-10']);
    expect(shown('192.0.2.1')).toEqual(['FW-1', 'SW-1', 'SW-10', 'SW-2', 'SW-3']);
  });

  it('narrows by a field, excludes with a minus, and reads drift and lifecycle whole', () => {
    expect(shown('model:fx-100')).toEqual(['FW-1', 'FW-2']);
    expect(shown('site:"site b" -version:4.0')).toEqual(['SW-3']);
    expect(shown('drift:yes')).toEqual(['SW-10']);
    expect(shown('lifecycle:unsold')).toEqual(['SW-1', 'SW-10', 'SW-2', 'SW-3']);
    expect(shown('vendor:contoso -lifecycle:unsold')).toEqual([]);
  });
});

describe('showing one model', () => {
  // A Contoso model named like CS-9000 but longer, and another vendor's
  // CS-9000: neither is the Contoso CS-9000.
  const d = doc();
  d.pages[0]!.nodes.push(
    device('SW-20', { vendor: 'Contoso', model: 'CS-9000X', osVersion: '4.1(2)' }),
    device('OTHER-1', { vendor: 'Northwind', model: 'CS-9000', osVersion: '1.0' }),
  );
  const rows = inventoryRows(d, [], '2026-01-01');
  const models = modelVersions(rows);
  const key = (vendor: string, model: string) => models.find((m) => m.vendor === vendor && m.model === model)!.key;
  const shown = (q: string, model: string | null) => filterInventory(rows, parseInventoryQuery(q), model).map((r) => r.label).sort();

  it('shows that vendor and model alone, not one whose name merely starts the same', () => {
    expect(shown('', key('Contoso', 'CS-9000'))).toEqual(['SW-1', 'SW-10', 'SW-2', 'SW-3']);
    expect(shown('', key('Contoso', 'CS-9000X'))).toEqual(['SW-20']);
    expect(shown('', key('Northwind', 'CS-9000'))).toEqual(['OTHER-1']);
  });

  it('applies the typed filter as well, and every device with no model chosen', () => {
    expect(shown('site:"site a"', key('Contoso', 'CS-9000'))).toEqual(['SW-1', 'SW-2']);
    expect(shown('', null)).toHaveLength(rows.length);
  });

  it('matches a model whose name differs only in case and spacing', () => {
    const r = inventoryRows({ pages: [{ ...d.pages[0]!, nodes: [device('X-1', { vendor: 'contoso ', model: 'cs-9000' })] }] }, [], '2026-01-01');
    expect(filterInventory(r, [], key('Contoso', 'CS-9000')).map((x) => x.label)).toEqual(['X-1']);
  });
});

describe('sorting the inventory', () => {
  const rows = inventoryRows(doc(), TABLE, '2026-01-01');

  it('sorts names and addresses the way a person reads them', () => {
    expect(sortInventory(rows, 'label', 1).map((r) => r.label)).toEqual(['FW-1', 'FW-2', 'PC-1', 'SW-1', 'SW-2', 'SW-3', 'SW-10']);
    expect(sortInventory(rows, 'address', -1).map((r) => r.address)[0]).toBe('192.0.2.50');
  });

  it('puts a device never read last whichever way the time is sorted', () => {
    expect(sortInventory(rows, 'lastRead', 1)[0]!.label).toBe('SW-1');
    expect(sortInventory(rows, 'lastRead', -1)[0]!.label).toBe('SW-1');
  });

  it('sorts the lifecycle worst first', () => {
    expect(sortInventory(rows, 'lifecycle', 1)[0]!.lifecycle).toBe('unsold');
    expect(sortInventory(rows, 'lifecycle', 1).at(-1)!.lifecycle).toBe('unknown');
  });
});

describe('exporting the inventory', () => {
  const rows = sortInventory(inventoryRows(doc(), TABLE, '2026-01-01'), 'label', 1);

  it('writes the rows shown as CSV, with the release and whether it differs', () => {
    const csv = parseCsv(inventoryCsv(rows));
    expect(csv[0]).toEqual(['Device', 'Address', 'Vendor', 'Model', 'Serial', 'Software', 'Release', 'Most common release of its model', 'Site', 'Rack', 'Last read', 'Lifecycle', 'Golden configuration', 'Page']);
    const sw10 = csv.find((r) => r[0] === 'SW-10')!;
    expect(sw10).toEqual(['SW-10', '192.0.2.13', 'Contoso', 'CS-9000', 'FAKE0003', 'Contoso OS Software, Version 4.0(9), RELEASE', '4.0(9)', '4.1(2)', 'Site B', '', '', 'Past end of sale', '', 'Page 1']);
    expect(csv.find((r) => r[0] === 'SW-1')![10]).toBe('1970-01-01T00:00:01.000Z');
    expect(csv).toHaveLength(rows.length + 1);
  });

  it('writes the same table as a workbook', () => {
    const files = unzipStored(inventoryWorkbook(rows, new Date(0)));
    const sheet = files.get('xl/worksheets/sheet1.xml')!;
    expect(sheet).toContain('FAKE0003');
    expect(sheet).toContain('Most common release of its model');
  });
});

describe('golden configurations in the inventory', () => {
  const verdict = (device: string, address: string, missingCount: number, taken = '20260829-090000') => ({
    baselineId: 'b1', baselineName: 'Access', device, address, source: 'backup' as const, folder: device, file: 'f', taken,
    missing: [], extra: [], missingCount, extraCount: 0, ignored: 0, truncated: false, secrets: 0, cut: 0,
  });
  // SW-1 by its name, SW-2 by its address under the name it calls itself;
  // SW-2's older backup differed, its newest matches.
  const verdicts = [verdict('SW-1', '192.0.2.11', 2), verdict('EXAMPLE-SW-2', '192.0.2.12', 1, '20260801-090000'), verdict('EXAMPLE-SW-2', '192.0.2.12', 0)];
  const rows = inventoryRows(doc(), TABLE, '2026-01-01', verdicts);
  const by = (label: string) => rows.find((r) => r.label === label)!;

  it('says of each device how its newest configuration stands against its group\'s', () => {
    expect([by('SW-1').baseline, by('SW-1').baselineDiffers]).toEqual(['Access: 2 missing', true]);
    expect([by('SW-2').baseline, by('SW-2').baselineDiffers]).toEqual(['Matches Access', false]);
    expect([by('FW-1').baseline, by('FW-1').baselineDiffers]).toEqual(['', null]);
  });

  it('is filtered, sorted and exported like every other column', () => {
    expect(filterInventory(rows, parseInventoryQuery('golden:differs'), null).map((r) => r.label)).toEqual(['SW-1']);
    expect(filterInventory(rows, parseInventoryQuery('golden:matches'), null).map((r) => r.label)).toEqual(['SW-2']);
    expect(sortInventory(rows, 'baseline', 1).slice(0, 2).map((r) => r.label)).toEqual(['SW-1', 'SW-2']);
    expect(sortInventory(rows, 'baseline', -1).slice(0, 2).map((r) => r.label)).toEqual(['SW-2', 'SW-1']);
    const csv = parseCsv(inventoryCsv(sortInventory(rows, 'label', 1)));
    expect(csv.find((r) => r[0] === 'SW-1')![12]).toBe('Access: 2 missing');
  });
});
