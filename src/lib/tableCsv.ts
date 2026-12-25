/**
 * The project's tables as CSV: every port a crawl read, every VLAN
 * each device has, and what every probe last found.
 *
 * Devices, links and the cable schedule already had their own files; these
 * are the rest of what an engineer is asked for in a spreadsheet. Every page
 * is included, because a table is an inventory, not a drawing.
 *
 * `asBuiltCsv` is the device table of an as-built document: one row per
 * device with what it is, where it is, how it is addressed and what it is
 * cabled to. `asBuiltWorkbook` is that table and the others an as-built
 * needs, as the tabs of one Excel file.
 */
import { toCsv } from './csv';
import { lastReadOf } from './inventory';
import { writeXlsx } from './xlsx';
import { buildIpam, ipamRows } from './ipam';
import { availability, type Sample } from './sparkline';
import type { ProjectDocument } from '../state/store';
import { SHAPE_DEVICE_TYPES, type DeviceNodeData, type LinkData, type NodeAddress, type Probe, type ProbeRuntime } from '../types/domain';
import { allEdges, allNodes } from './pages';
import type { AsBuiltView } from './reportPdf';
import { t, type MessageKey } from '../i18n';

// Page by page, so each device's page is known without searching for it.
const devicesOf = (doc: Pick<ProjectDocument, 'pages'>) =>
  doc.pages.flatMap((p) => p.nodes.filter((n) => n.type === 'device').map((n) => ({ id: n.id, d: n.data as DeviceNodeData, page: p.name })));

/** The devices an inventory lists, each with the page it is drawn on:
 *  boxes, zones and text are drawn shapes, not devices, and are left out. */
export function drawnDevices(doc: Pick<ProjectDocument, 'pages'>): { id: string; d: DeviceNodeData; page: string }[] {
  return devicesOf(doc).filter(({ d }) => !SHAPE_DEVICE_TYPES.has(d.deviceType));
}

/** The address a device is reached on: the one marked primary, else the first. */
export function primaryAddressOf(d: DeviceNodeData): NodeAddress | undefined {
  return d.addresses?.find((a) => a.isPrimary) ?? d.addresses?.[0];
}

/** The address register, a row per known address. */
export function ipamCsv(doc: ProjectDocument): string {
  return toCsv(ipamRows(buildIpam(allNodes(doc), doc.ipam), doc.ipam?.customFields));
}

export function portsCsv(doc: ProjectDocument): string {
  return toCsv(portRows(doc));
}

function portRows(doc: ProjectDocument): unknown[][] {
  const rows: unknown[][] = [];
  for (const { d, page } of devicesOf(doc)) {
    for (const p of d.inventory?.ports ?? []) {
      const e = p.errors;
      rows.push([
        d.label, page, p.port, p.description ?? '', p.status, p.speed ?? '', p.duplex ?? '', p.mode ?? '',
        p.vlan ?? '', p.trunkVlans ?? '', e?.input ?? '', e?.crc ?? '', e?.output ?? '', e?.collisions ?? '', e?.drops ?? '', e?.resets ?? '',
      ]);
    }
  }
  return [
    ['Device', 'Page', 'Port', 'Description', 'Status', 'Speed', 'Duplex', 'Mode', 'VLAN', 'Trunk VLANs', 'Input errors', 'CRC', 'Output errors', 'Collisions', 'Drops', 'Resets'],
    ...rows,
  ];
}

/** One row per VLAN per device, with how many of the device's ports carry it
 *  untagged. */
export function vlansCsv(doc: ProjectDocument): string {
  return toCsv(vlanRows(doc));
}

function vlanRows(doc: ProjectDocument): unknown[][] {
  const rows: unknown[][] = [];
  for (const { d, page } of devicesOf(doc)) {
    for (const v of d.inventory?.vlans ?? []) {
      const access = (d.inventory?.ports ?? []).filter((p) => p.mode !== 'trunk' && p.vlan === v.id).length;
      rows.push([v.id, v.name, d.label, page, access]);
    }
  }
  rows.sort((a, b) => Number(a[0]) - Number(b[0]) || String(a[2]).localeCompare(String(b[2])));
  return [['VLAN', 'Name', 'Device', 'Page', 'Access ports'], ...rows];
}

export function probeResultsCsv(
  doc: ProjectDocument,
  runtime: ReadonlyMap<string, ProbeRuntime>,
  samples: ReadonlyMap<string, readonly Sample[]>,
): string {
  const names = new Map(devicesOf(doc).map(({ id, d }) => [id, d.label]));
  // ISO 8601 whatever the Times setting: a CSV is sorted and compared by
  // other tools. The same holds for every time this file's tables write.
  const iso = (ms: number | null | undefined) => (ms ? new Date(ms).toISOString() : '');
  const target = (p: Probe) => (p.kind === 'tcp' && p.tcpPort ? `${p.target}:${p.tcpPort}` : p.target);
  return toCsv([
    ['Object', 'Probe', 'Kind', 'Target', 'Enabled', 'Status', 'Last RTT (ms)', 'Last success', 'Last failure', 'Failures in a row', 'Availability (%)', 'Samples', 'Last result'],
    ...doc.probes.map((p) => {
      const r = runtime.get(p.id);
      const s = samples.get(p.id) ?? [];
      return [
        names.get(p.objectId) ?? (p.objectKind === 'link' ? 'Link' : ''), p.name, p.kind, target(p), p.enabled ? 'yes' : 'no',
        r?.status ?? 'unknown', r?.lastRttMs ?? '', iso(r?.lastSuccessMs), iso(r?.lastFailureMs), r?.consecutiveFailures ?? '',
        availability(s) ?? '', s.length, r?.lastSummary ?? '',
      ];
    }),
  ]);
}

/** A crawl's VLAN ids as ranges: `1,10,14-16`. */
function vlanRanges(ids: number[]): string {
  const sorted = [...new Set(ids)].sort((a, b) => a - b);
  const out: string[] = [];
  for (let i = 0; i < sorted.length; i++) {
    let j = i;
    while (j + 1 < sorted.length && sorted[j + 1] === sorted[j]! + 1) j++;
    out.push(j > i ? `${sorted[i]}-${sorted[j]}` : String(sorted[i]));
    i = j;
  }
  return out.join(',');
}

/**
 * The device table an as-built document wants: one row per device, in site
 * then name order. Drawn shapes — boxes, zones, text — are not devices and
 * are left out. A cell that holds several things separates them with
 * semicolons, as the other device files do.
 */
export function asBuiltCsv(doc: ProjectDocument): string {
  return toCsv(asBuiltRows(doc));
}

function asBuiltRows(doc: ProjectDocument): unknown[][] {
  const devices = drawnDevices(doc);
  const names = new Map(devices.map(({ id, d }) => [id, d.label]));
  // Each device's cables, told from its own end.
  const cabled = new Map<string, string[]>();
  for (const e of allEdges(doc)) {
    const l = (e.data ?? {}) as Partial<LinkData>;
    if (l.kind === 'leader') continue;
    const ends = [
      [e.source, l.sourcePortLabel, e.target, l.targetPortLabel],
      [e.target, l.targetPortLabel, e.source, l.sourcePortLabel],
    ] as const;
    for (const [here, port, there, farPort] of ends) {
      const far = names.get(there);
      if (!names.has(here) || far === undefined) continue;
      const text = `${port ? `${port} to ` : ''}${far}${farPort ? ` ${farPort}` : ''}`;
      cabled.set(here, [...(cabled.get(here) ?? []), text]);
    }
  }
  const rows = devices
    .map(({ id, d, page }) => {
      const primary = primaryAddressOf(d);
      const others = (d.addresses ?? []).filter((a) => a !== primary && a.address);
      const ports = d.inventory?.ports ?? [];
      const up = ports.filter((p) => /^(connected|up)$/i.test(p.status)).length;
      return [
        d.label, d.hostname ?? '', d.deviceType, d.role ?? '', d.vendor ?? '', d.model ?? '', d.serial ?? '', d.assetTag ?? '',
        d.osVersion ?? '', primary?.address ?? '',
        others.map((a) => (a.label ? `${a.label}: ${a.address}` : a.address)).join('; '),
        d.mac ?? '', d.site ?? '', d.rack ?? '', d.rackU ?? '', d.rackUnits ?? '',
        d.stackKind ?? '', (d.stackMembers ?? '').split('\n').filter(Boolean).join('; '),
        ports.length ? `${up} of ${ports.length}` : '',
        vlanRanges((d.inventory?.vlans ?? []).map((v) => v.id)),
        (cabled.get(id) ?? []).join('; '),
        ((at) => (at ? new Date(at).toISOString() : ''))(lastReadOf(d.inventory)),
        page, d.notes ?? '',
      ];
    })
    .sort((a, b) => String(a[12]).localeCompare(String(b[12])) || String(a[0]).localeCompare(String(b[0]), undefined, { numeric: true }));
  return [
    ['Device', 'Hostname', 'Type', 'Role', 'Vendor', 'Model', 'Serial number', 'Asset tag',
     'Software', 'Management IP', 'Other addresses', 'MAC address', 'Site', 'Rack', 'Rack U', 'Height (U)',
     'Stack', 'Stack members', 'Ports in use', 'VLANs', 'Connects to', 'Last read', 'Page', 'Notes'],
    ...rows,
  ];
}

/** Every cable once, by the names of its two ends. A leader from a note to
 *  the thing it points at is not a cable. */
function linkRows(doc: ProjectDocument): unknown[][] {
  const devices = new Map(devicesOf(doc).filter(({ d }) => !SHAPE_DEVICE_TYPES.has(d.deviceType)).map((x) => [x.id, x]));
  const rows: unknown[][] = [];
  for (const e of allEdges(doc)) {
    const l = (e.data ?? {}) as Partial<LinkData>;
    const a = devices.get(e.source);
    const b = devices.get(e.target);
    if (l.kind === 'leader' || !a || !b) continue;
    rows.push([a.d.label, l.sourcePortLabel ?? '', b.d.label, l.targetPortLabel ?? '', l.label ?? '', l.cableType ?? '', l.cableLength ?? '', a.page, l.notes ?? '']);
  }
  rows.sort((x, y) => String(x[0]).localeCompare(String(y[0]), undefined, { numeric: true }) || String(x[2]).localeCompare(String(y[2]), undefined, { numeric: true }));
  return [['From', 'From port', 'To', 'To port', 'Label', 'Cable', 'Length', 'Page', 'Notes'], ...rows];
}

/** A cell that holds a whole number, as a number: a spreadsheet sorts and
 *  sums a column of them, and files a column of text digits under text. An
 *  identifier that only happens to be digits is left as it was typed. */
function typed(rows: unknown[][], numeric: readonly string[]): unknown[][] {
  const header = rows[0] ?? [];
  const at = new Set(numeric.map((h) => header.indexOf(h)).filter((i) => i >= 0));
  return rows.map((r, y) => (y === 0 ? r : r.map((v, x) => (at.has(x) && typeof v === 'string' && /^\d{1,9}$/.test(v) ? Number(v) : v))));
}

const RUN_TAB: Record<string, MessageKey> = {
  inventory: 'asbuilt.tab.inventory',
  membership: 'asbuilt.tab.membership',
  addresses: 'asbuilt.tab.addresses',
  subnets: 'asbuilt.tab.subnets',
  conflicts: 'asbuilt.tab.conflicts',
  vrfs: 'asbuilt.tab.vrfs',
  fhrp: 'asbuilt.tab.fhrp',
  configuration: 'asbuilt.tab.configuration',
};

/**
 * A collection run's as-built as tabs: one per table, a device's own parts
 * (its addresses, its configuration) together under a Device column, and
 * every row ending in its Source, the command, device, log line, time and
 * evidence handle of each fact it rests on. Then the citations, and every
 * table a device holds nothing in with why. A withheld part is a row
 * saying so.
 */
function runTabs(run: AsBuiltView): { name: string; rows: unknown[][] }[] {
  const tabs = new Map<string, { name: string; rows: unknown[][] }>();
  for (const p of run.sections) {
    const kind = p.key.split(':')[0]!;
    const perDevice = p.device !== null;
    let tab = tabs.get(kind);
    if (!tab) {
      tab = { name: RUN_TAB[kind] ? t(RUN_TAB[kind]) : p.title, rows: [[...(perDevice ? [t('asbuilt.col.device')] : []), ...p.columns, t('asbuilt.source')]] };
      tabs.set(kind, tab);
    }
    const lead = perDevice ? [p.device] : [];
    if (p.withheld) tab.rows.push([...lead, p.withheld]);
    else for (const row of p.rows) tab.rows.push([...lead, ...row.cells, row.source]);
  }
  const cited: unknown[][] = [[t('asbuilt.col.number'), t('asbuilt.col.device'), t('asbuilt.col.command'), t('asbuilt.col.line'), t('asbuilt.col.when'), t('asbuilt.col.handle')]];
  if (run.citationsWithheld) cited.push(['', run.citationsWithheld]);
  else for (const c of run.citations) cited.push([c.n, c.device, c.command, c.line, c.when, c.handle]);
  const gaps: unknown[][] = [[t('asbuilt.col.section'), t('asbuilt.col.device'), t('asbuilt.col.table'), t('asbuilt.col.why')]];
  for (const p of run.sections) for (const g of p.gaps) gaps.push([p.title, g.device, g.table, g.why]);
  return [...tabs.values(), { name: t('asbuilt.tab.citations'), rows: typed(cited, [t('asbuilt.col.line')]) }, { name: t('asbuilt.tab.gaps'), rows: gaps }];
}

/**
 * The as-built tables in one workbook: devices, links, ports, VLANs and
 * addresses, a tab each, with the same columns the separate CSV files have.
 * Given a collection run's as-built, its tables follow, each row with its
 * source.
 */
export function asBuiltWorkbook(doc: ProjectDocument, when = new Date(), run?: AsBuiltView): Uint8Array {
  return writeXlsx(
    [
      { name: 'Devices', rows: asBuiltRows(doc) },
      { name: 'Links', rows: linkRows(doc) },
      { name: 'Ports', rows: portRows(doc) },
      { name: 'VLANs', rows: vlanRows(doc) },
      { name: 'Addresses', rows: typed(ipamRows(buildIpam(allNodes(doc), doc.ipam), doc.ipam?.customFields), ['VLAN', 'Prefix']) },
      ...(run ? runTabs(run) : []),
    ],
    when,
  );
}
