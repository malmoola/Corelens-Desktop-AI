import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { en } from '../i18n/en';
import { readText } from './sourceText.fixture';
import { capabilityName, columnName, commandStatus, factColumns, gateName, linkKindName, parserName, platformName, roleName, skippedReason, tableName, verifiedName } from './discoveryNames';

const catalogDir = join(__dirname, '../../resources/catalog');
const schema = JSON.parse(readText(join(catalogDir, 'schema.json'))) as { $defs: { table: { enum: string[] }; role: { enum: string[] } } };

describe('names a person reads for what a run stores by identifier', () => {
  it('names every platform a catalog is written for, with the catalog\'s own name in it', () => {
    for (const file of readdirSync(catalogDir).filter((f) => f.endsWith('.yaml'))) {
      const text = readText(join(catalogDir, file));
      const os = /^os:\s*(\S+)/m.exec(text)?.[1] ?? '';
      const name = (/^name:\s*(.+)$/m.exec(text)?.[1] ?? '').trim();
      expect(platformName(os), file).not.toBe(os);
      // The catalog's own name, or its first word where the name is long.
      expect(platformName(os), file).toContain(name.split(/[\s/(]/)[0]);
    }
  });

  it('names the platforms the way they were asked for', () => {
    expect(platformName('cisco_ios')).toBe('Cisco IOS / IOS-XE');
    expect(platformName('hpe_comware')).toBe('HPE Comware');
    expect(platformName('cisco_wlc_aireos')).toBe('Cisco AireOS WLC');
  });

  it('names every discovery table and role the catalog schema allows', () => {
    for (const table of schema.$defs.table.enum) expect(`discoveryTable.${table}` in en, table).toBe(true);
    for (const role of schema.$defs.role.enum) expect(roleName(role), role).not.toBe(role);
    expect(tableName('mac_table')).toBe('MAC table');
  });

  /** Every condition, parser and mark the catalogs hold, as they hold them. */
  const held = (key: string) => {
    const found = new Set<string>();
    for (const file of readdirSync(catalogDir).filter((f) => f.endsWith('.yaml'))) {
      for (const m of readText(join(catalogDir, file)).matchAll(new RegExp(`(?:^|[{,]) *(?:- )?${key}: *("[^"]*"|'[^']*'|[^,}\\n]+)`, 'gm'))) found.add(m[1]!.trim().replace(/^["']|["']$/g, ''));
    }
    return [...found];
  };

  it('says what a command is sent on, and what reads it, with no identifier left in it', () => {
    const gates = held('gate');
    expect(gates.length).toBeGreaterThan(20);
    for (const gate of gates) expect(gateName(gate), gate).not.toMatch(/cap\.|role\.|&&|\|\||[a-z]_[a-z]/);
    expect(gateName('always')).toBe('always');
    expect(gateName('cap.routing && !cap.bgp')).toBe('routing and not BGP');
    expect(gateName('(cap.stack || cap.vpc_mlag_vsx)')).toBe('(stacking or vPC, MLAG or VSX)');
    expect(skippedReason('gate `cap.bgp` is not met')).toBe('asked only of a device with: BGP');
    expect(skippedReason('refused on its last run')).toBe('refused on its last run');
    for (const parser of held('parser')) expect(parserName(parser), parser).not.toMatch(/[:_]/);
    for (const mark of held('verified')) expect(verifiedName(mark), mark).not.toBe(mark);
  });

  it('says how a command came back and what saw a link in words', () => {
    expect(commandStatus('parse_error')).toBe('answered, not read into rows');
    for (const status of ['ok', 'parse_error', 'unsupported', 'refused', 'timeout', 'auth', 'error', 'skipped', 'not_heard_of']) expect(commandStatus(status), status).not.toMatch(/_/);
    expect(linkKindName('cdp')).toBe('CDP');
    expect(linkKindName('inferred_mac')).toBe('MAC table');
    expect(capabilityName('vxlan_evpn')).toBe('VXLAN and EVPN');
  });

  it('writes a column in the words its name is made of, and leaves out what a fact is only cited to', () => {
    expect(columnName('forwarding_vlans')).toBe('forwarding VLANs');
    expect(columnName('next_hop')).toBe('next hop');
    expect(columnName('mac')).toBe('MAC');
    expect(columnName('_cmd')).toBe('command');
    expect(factColumns([{ column: '_cmd' }, { column: 'forwarding_vlans' }, { column: '_seq' }])).toEqual([{ column: 'forwarding_vlans' }]);
  });

  it('shows anything it has no name for as it came', () => {
    expect(platformName('cisco WS-C3850-48P')).toBe('cisco WS-C3850-48P');
    expect(platformName(undefined)).toBeUndefined();
    expect(tableName('no_such_table')).toBe('no_such_table');
  });
});
