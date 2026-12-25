import { dtg } from './dtg';
import type { EventRow, HealthStatus, LinkHealthRuleType, ProbeKind } from '../types/domain';

/** RFC4180-ish quoting. A leading =,+,-,@ is prefixed with ' so spreadsheet
 *  software does not evaluate imported device names as formulas. */
export function csvCell(value: unknown): string {
  const s = value == null ? '' : String(value);
  const guarded = /^[=+\-@\t\r]/.test(s) ? `'${s}` : s;
  return /[",\n\r]/.test(guarded) ? `"${guarded.replace(/"/g, '""')}"` : guarded;
}

export function toCsv(rows: unknown[][]): string {
  return rows.map((r) => r.map(csvCell).join(',')).join('\r\n');
}

export function eventsToCsv(events: EventRow[]): string {
  const header = [
    'timestamp',
    // Alongside the ISO stamp, the DTG an operator actually pastes
    // into a change record or an incident log.
    'dtg',
    'object_type',
    'object_name',
    'previous_status',
    'current_status',
    'probe_type',
    'target',
    'rtt_ms',
    'details',
  ];
  // Both time columns are fixed, whatever the Times setting: ISO 8601 for
  // whatever sorts the file, a Zulu DTG for whoever pastes it into a record.
  const rows = events.map((e) => [
    new Date(e.timestampMs).toISOString(),
    dtg(e.timestampMs, { seconds: true }),
    e.objectType,
    e.objectName,
    e.previousStatus ?? '',
    e.currentStatus ?? '',
    e.probeType ?? '',
    e.target ?? '',
    e.rttMs ?? '',
    e.message,
  ]);
  return toCsv([header, ...rows]);
}

/** Minimal CSV reader: handles quoted fields, embedded commas and CRLF. */
export function parseCsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = '';
  let quoted = false;
  for (let i = 0; i < text.length; i += 1) {
    const c = text[i]!;
    if (quoted) {
      if (c === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i += 1;
        } else quoted = false;
      } else field += c;
    } else if (c === '"') quoted = true;
    else if (c === ',') {
      row.push(field);
      field = '';
    } else if (c === '\n') {
      row.push(field);
      rows.push(row);
      row = [];
      field = '';
    } else if (c !== '\r') field += c;
  }
  if (field || row.length) {
    row.push(field);
    rows.push(row);
  }
  return rows.filter((r) => r.some((c) => c.trim() !== ''));
}

export interface NodeCsvRow {
  name: string;
  type: string;
  address: string;
  probeType: ProbeKind;
  port?: number;
  notes?: string;
  tags: string[];
  /** Inventory. A diagram that knows the serial of every box on it is an
   *  asset register that happens to be drawn, and the serial is what an RMA,
   *  a support contract and a licence are all keyed on. Optional throughout:
   *  a file written before these columns existed still imports. */
  vendor?: string;
  model?: string;
  serial?: string;
  assetTag?: string;
  /** The device's own ports, where it answers on others than 22 and 23. */
  sshPort?: number;
  telnetPort?: number;
  /** Where it is and what it does, from a mapped spreadsheet
   *  or a NetBox export. */
  role?: string;
  site?: string;
  rack?: string;
  /** The lowest unit it occupies. */
  rackU?: number;
  /** The top unit, where a sheet gives that and no height: the lowest is
   *  worked out once the device's own height is known. */
  rackTop?: number;
  /** Height in rack units. */
  rackUnits?: number;
  /** The device this one is cabled to, by name: a sheet's "connects to" or
   *  "management device" column. */
  uplink?: string;
  /** The page it is on, in a file that lists several pages' devices: what
   *  tells two devices of one name apart. */
  page?: string;
}

export interface LinkCsvRow {
  source: string;
  target: string;
  sourcePort: string;
  targetPort: string;
  label: string;
  healthRule: LinkHealthRuleType;
}

/**
 * The diagram written back out as the two files that can be read back in.
 *
 * Import existed and export did not, which made CSV a one-way door: a diagram
 * built from a spreadsheet could not be handed back to the spreadsheet, and a
 * diagram built by a crawl could not be handed to anyone who does not run
 * Corelens. The columns are exactly the ones the importers read, so a file
 * written here reopens as the same diagram.
 *
 * Positions are deliberately not exported. A CSV is an inventory, and the
 * moment it carries coordinates people start editing them in a spreadsheet.
 * A project package is the format that keeps a layout.
 */
export function nodesToCsv(
  nodes: {
    label: string; type: string; address: string; probeType: string; port?: number;
    notes?: string; tags: string[];
    vendor?: string; model?: string; serial?: string; assetTag?: string;
    hostname?: string; mac?: string; vlan?: string; osVersion?: string;
    switchPort?: string; openPorts?: string; discoveredVia?: string;
    site?: string; rack?: string; role?: string;
    stackKind?: string; stackMembers?: string;
    sshPort?: number; telnetPort?: number;
  }[],
): string {
  // Only where a device keeps one: a file of devices on the usual ports is
  // written as it always was.
  const ports = nodes.some((n) => n.sshPort || n.telnetPort);
  // Every column discovery can know, because this is wanted
  // for profiling and not only for re-importing a diagram. New columns go on
  // the end, so a spreadsheet built against the old ones still lines up and
  // the header-driven importer reads either.
  return toCsv([
    ['Name', 'Type', 'IP', 'Probe type', 'Port', 'Notes', 'Tags',
     'Vendor', 'Model', 'Serial number', 'Asset tag',
     'Hostname', 'MAC address', 'VLAN', 'Software', 'Connects to',
     'Open ports', 'Found by', 'Site', 'Rack', 'Role',
     'Stack', 'Stack members', ...(ports ? ['SSH port', 'Telnet port'] : [])],
    ...nodes.map((n) => [
      n.label,
      n.type,
      n.address,
      n.probeType,
      n.port ?? '',
      n.notes ?? '',
      // Semicolons, because a comma inside a cell is the thing this format is
      // worst at and the importer splits on these.
      n.tags.join('; '),
      n.vendor ?? '',
      n.model ?? '',
      n.serial ?? '',
      n.assetTag ?? '',
      n.hostname ?? '',
      n.mac ?? '',
      n.vlan ?? '',
      n.osVersion ?? '',
      n.switchPort ?? '',
      n.openPorts ?? '',
      n.discoveredVia ?? '',
      n.site ?? '',
      n.rack ?? '',
      n.role ?? '',
      n.stackKind ?? '',
      // One per line in the app; semicolons in a spreadsheet cell, which is
      // the only separator this format handles without quoting games.
      (n.stackMembers ?? '').split('\n').filter(Boolean).join('; '),
      ...(ports ? [n.sshPort ?? '', n.telnetPort ?? ''] : []),
    ]),
  ]);
}

export function linksToCsv(
  links: { source: string; target: string; sourcePort: string; targetPort: string; label: string; healthRule: string }[],
): string {
  return toCsv([
    ['Source name', 'Target name', 'Source port', 'Target port', 'Link label', 'Health rule'],
    ...links.map((l) => [l.source, l.target, l.sourcePort, l.targetPort, l.label, l.healthRule]),
  ]);
}

export const STATUS_ORDER: HealthStatus[] = [
  'healthy',
  'warning',
  'down',
  'unknown',
  'maintenance',
  'disabled',
];
