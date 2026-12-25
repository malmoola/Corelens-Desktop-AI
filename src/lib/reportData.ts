/**
 * What a PDF report says, gathered from the project: its rows,
 * already worded, so the layout only lays them out.
 */
import { availabilityModel, type AvailabilityModel, type MonitoredSpan, type ReportCheck } from './availabilityReport';
import { reportRows } from './baselines';
import type { BackupChecksView, BeforeAfterModel } from './beforeAfterDoc';
import { cableSchedule } from './cableSchedule';
import { isDevice } from './deviceKind';
import { linkStyleDefaults } from './linkDefaults';
import { allEdges, allNodes } from './pages';
import { availability, type Sample } from './sparkline';
import type { AsBuiltView, ModelSummaryView, ReportInput, ReportSection, ReportTemplate } from './reportPdf';
import { coverageLabel } from './cite';
import type { AsBuilt, AsBuiltPart, AsBuiltSummary, BaselineVerdict, Cite, CollectionRunSummary, TopologyBuilt } from './ipc';
import { buildTopology } from './topology';
import type { TopoEdge, TopoNode } from '../state/store';
import { t, type MessageKey } from '../i18n';
import type { DiffRow } from './runDiff';
import type { ProjectDocument } from '../state/store';
import type { DeviceNodeData, EventRow, HealthStatus, Probe, ProbeRuntime, ProjectMeta } from '../types/domain';
import { STATUS_LABEL } from '../types/domain';

export interface ReportSources {
  meta: ProjectMeta;
  doc: ProjectDocument;
  template: ReportTemplate;
  sections: readonly ReportSection[];
  generatedAt: Date;
  runtime: ReadonlyMap<string, ProbeRuntime>;
  samples: ReadonlyMap<string, readonly Sample[]>;
  events: readonly EventRow[];
  /**
   * What was recorded of the checks: every change of state kept for the
   * project, and the stretches checks were running. The Results are read
   * from it.
   *
   * They used to be read from the window of the session in progress alone,
   * which is the last 120 samples of each check and is emptied when checks
   * stop: a report made after Stop said "Not checked, Not run" of every
   * check, and a month's report gave 100% to a check that had been down for
   * six hours two weeks before. Absent, that window is all there is, and
   * the report says so.
   */
  history?: { events: readonly EventRow[]; sessions: readonly MonitoredSpan[]; now: number };
  nodeStatus: (id: string) => HealthStatus;
  typeLabel: (type: string) => string;
  diagrams: { name: string; svg: string }[];
  diffs: { title: string; rows: DiffRow[]; note?: string; notCompared?: boolean }[];
  /** Each device against its group's golden configurations, as judged
   *  when the report was made. */
  baselines?: readonly BaselineVerdict[];
  /** Two backup runs compared, masked, where a pair was chosen. */
  beforeAfter?: BeforeAfterModel;
  /** The Backups tab's checks on that pair's after run, masked. */
  backupChecks?: BackupChecksView;
  /** A collection run's as-built, where one was chosen for the report. */
  asBuilt?: AsBuilt;
  /** A model's summary of that as-built, and whether the engineer ticked
   *  that they read it. */
  modelSummary?: { summary: AsBuiltSummary; reviewed: boolean };
}

/** A time as the report's tables write it: UTC, year first, whatever the
 *  Times setting. A report is a record sent on and read in other zones. */
const iso = (ms: number) => new Date(ms).toISOString().slice(0, 16).replace('T', ' ');

/**
 * The record the Results are read from, and whether it is everything kept.
 *
 * A report of how the network has been running is of all of it. The others
 * are of the network as the last run of checks found it: a verification
 * after a change is not made better or worse by the month before.
 */
function recorded(s: ReportSources): { model: AvailabilityModel; whole: boolean } | null {
  const h = s.history;
  if (!h) return null;
  const newest = h.sessions.reduce<MonitoredSpan | null>((a, b) => (!a || b.fromMs > a.fromMs ? b : a), null);
  const whole = s.template.id === 'monthly' || !newest;
  const model = whole
    ? availabilityModel([...h.events], h.now, [...h.sessions])
    : availabilityModel(h.events.filter((e) => e.sessionId === newest.id), h.now, [newest]);
  return model.checks.length ? { model, whole } : null;
}

/** A check's own record: an event says of its check the object it is on,
 *  its kind and its target. */
function recordOf(model: AvailabilityModel, p: Probe): ReportCheck | undefined {
  const key = `${p.objectId}\u0000${p.kind}\u0000${p.target}`;
  return model.checks.find((c) => c.id === key || (c.id === p.objectId && c.probe === p.kind.toUpperCase() && c.target === p.target));
}

export function reportInput(s: ReportSources): ReportInput {
  const devices = allNodes(s.doc).filter(isDevice);
  const nameOf = new Map(devices.map((n) => [n.id, (n.data as DeviceNodeData).label]));
  const counts = { healthy: 0, warning: 0, down: 0, unknown: 0, disabled: 0, maintenance: 0 } as Record<HealthStatus, number>;
  for (const n of devices) counts[s.nodeStatus(n.id)] += 1;
  const kept = recorded(s);
  // Nothing is live once checks are stopped.
  const running = s.runtime.size > 0;
  const resultsNote = kept
    ? `Availability is over ${kept.whole ? 'the recorded history' : 'the last run of checks'}, ${iso(kept.model.fromMs)} to ${iso(kept.model.toMs)}.${running ? '' : ' Checks were not running when the report was made: status and last result are as last recorded.'}`
    : running
      ? 'Availability is over the samples held when the report was made.'
      : !s.doc.probes.length
        ? ''
        : s.history
          ? 'No check has run in this project yet.'
          : 'Checks were not running when the report was made.';
  return {
    meta: s.meta,
    template: s.template,
    sections: s.sections,
    generatedAt: s.generatedAt,
    statusCounts: counts,
    linkCount: allEdges(s.doc).length,
    diagrams: s.diagrams,
    devices: devices.map((n) => {
      const d = n.data as DeviceNodeData;
      return {
        name: d.label,
        type: s.typeLabel(d.deviceType),
        address: d.addresses?.find((a) => a.isPrimary)?.address ?? d.addresses?.[0]?.address ?? '',
        model: [d.vendor, d.model].filter(Boolean).join(' '),
        serial: d.serial ?? '',
        location: [d.site, d.rack, d.rackU !== undefined ? `U${d.rackU}` : ''].filter(Boolean).join(' / '),
        status: STATUS_LABEL[s.nodeStatus(n.id)],
      };
    }),
    ports: devices.flatMap((n) => {
      const d = n.data as DeviceNodeData;
      return (d.inventory?.ports ?? []).map((p) => {
        const e = p.errors;
        const errors = e ? e.input + e.output + e.crc + e.collisions : 0;
        return {
          device: d.label,
          port: p.port,
          status: p.status,
          speed: [p.speed, p.duplex].filter(Boolean).join(' '),
          vlan: p.mode === 'trunk' ? `trunk ${p.trunkVlans ?? ''}`.trim() : p.vlan !== undefined ? String(p.vlan) : '',
          errors: e ? String(errors) : '',
        };
      });
    }),
    cables: cableSchedule(s.doc),
    probes: s.doc.probes.map((p) => ({
      object: nameOf.get(p.objectId) ?? (p.objectKind === 'link' ? 'Link' : ''),
      name: p.name,
      kind: p.kind.toUpperCase(),
      target: p.kind === 'tcp' && p.tcpPort ? `${p.target}:${p.tcpPort}` : p.target,
      every: `${p.intervalSeconds} s`,
      thresholds: `${p.failureThreshold} down / ${p.recoveryThreshold} up`,
      enabled: p.enabled ? (p.maintenance ? 'maintenance' : 'yes') : 'no',
    })),
    resultsNote,
    results: s.doc.probes.map((p) => {
      // What the check finds now, while checks run; what it last found, from
      // the record, once they are stopped.
      const r = s.runtime.get(p.id);
      const was = kept ? recordOf(kept.model, p) : undefined;
      const up = availability(s.samples.get(p.id) ?? []);
      const lastKnown = was?.periods.filter((x) => !x.gap).at(-1);
      return {
        object: nameOf.get(p.objectId) ?? (p.objectKind === 'link' ? 'Link' : ''),
        name: p.name,
        status: STATUS_LABEL[r?.status ?? was?.now ?? 'unknown'],
        rtt: r?.lastRttMs != null ? `${Math.round(r.lastRttMs * 10) / 10} ms` : '—',
        // Over the stated period where there is a record of the check, as
        // the availability report counts it; the live window otherwise.
        availability: was ? `${was.availability.toFixed(2)}%` : up === null ? '—' : `${up}%`,
        last: r?.lastSummary ?? lastKnown?.detail ?? 'Not run',
      };
    }),
    transitions: s.events
      .filter((e) => e.eventType === 'transition')
      .slice()
      .sort((a, b) => a.timestampMs - b.timestampMs)
      .map((e) => ({
        time: iso(e.timestampMs),
        object: e.objectName,
        change: `${e.previousStatus ? STATUS_LABEL[e.previousStatus] : '?'} → ${e.currentStatus ? STATUS_LABEL[e.currentStatus] : '?'}`,
        detail: e.message,
      })),
    diffs: s.diffs,
    baselines: s.baselines ? reportRows(s.baselines) : undefined,
    beforeAfter: s.beforeAfter,
    backupChecks: s.backupChecks,
    asBuilt: s.asBuilt ? asBuiltView(s.asBuilt) : undefined,
    // A summary is printed only beside the as-built of the run it is of.
    modelSummary: s.modelSummary && s.modelSummary.summary.runId === s.asBuilt?.run.id ? modelSummaryView(s.modelSummary.summary, s.modelSummary.reviewed) : undefined,
  };
}

/** What a model's summary was not written from: facts past the most a
 *  summary is written from, and facts held back for looking as if they
 *  held a secret. */
export function summaryNotes(s: AsBuiltSummary): string[] {
  return [
    s.leftOutFacts > 0 ? t('modelSummary.leftOut', { count: s.leftOutFacts }) : '',
    s.withheldFacts > 0 ? t('modelSummary.withheld', { count: s.withheldFacts }) : '',
  ].filter(Boolean);
}

/** A model's summary under the label it is printed with. */
export function modelSummaryView(s: AsBuiltSummary, reviewed: boolean): ModelSummaryView {
  return { label: t('modelSummary.label', { model: s.model }), notes: summaryNotes(s), sentences: s.sentences, reviewed };
}

/** A time as the as-built writes it everywhere: UTC, to the second, as the
 *  Markdown as-built and its citations do. */
export const utc = (ms: number) => `${new Date(ms).toISOString().slice(0, 19).replace('T', ' ')} UTC`;

const TABLE_LABEL: Record<string, MessageKey> = {
  device: 'asbuilt.table.device',
  ha_pair: 'asbuilt.table.ha_pair',
  ip_address: 'asbuilt.table.ip_address',
  interface: 'asbuilt.table.interface',
  vrf: 'asbuilt.table.vrf',
  fhrp: 'asbuilt.table.fhrp',
  routing_neighbor: 'asbuilt.table.routing_neighbor',
  route: 'asbuilt.table.route',
  vlan: 'asbuilt.table.vlan',
  trunk: 'asbuilt.table.trunk',
  acl: 'asbuilt.table.acl',
  nat_rule: 'asbuilt.table.nat_rule',
  fw_policy: 'asbuilt.table.fw_policy',
};

/** A run's table in words, or its own name where there are none. */
export const tableLabel = (table: string) => (TABLE_LABEL[table] ? t(TABLE_LABEL[table]) : table);

/** Citation numbers as a reader scans them: `1–3, 7`. */
export function numberRanges(ns: readonly number[]): string {
  const sorted = [...new Set(ns)].sort((a, b) => a - b);
  const out: string[] = [];
  for (let i = 0; i < sorted.length; i++) {
    let j = i;
    while (j + 1 < sorted.length && sorted[j + 1] === sorted[j]! + 1) j++;
    out.push(j > i ? `${sorted[i]}–${sorted[j]}` : String(sorted[i]));
    i = j;
  }
  return out.join(', ');
}

/** What a part says where it has no rows: asked and empty is not the same
 *  as not collected. */
function emptyLine(p: AsBuiltPart): string {
  const ranEmpty = p.gaps.filter((g) => g.coverage.state === 'ranEmpty').length;
  if (p.gaps.length === 0) return t('asbuilt.noneInRun');
  if (ranEmpty === p.gaps.length) return t('asbuilt.noneFound');
  if (ranEmpty === 0) return t('asbuilt.notCollected');
  return t('asbuilt.someNotCollected');
}

/**
 * A run's as-built worded for a document: every row with the numbers of
 * the citations it rests on and its sources in full, every empty table
 * with why, and a withheld part as a line saying so.
 *
 * The citations are numbered in the order the Citations part lists them.
 * A handle that part does not hold (it was withheld) is given whole.
 */
export function asBuiltView(a: AsBuilt): AsBuiltView {
  const cited = a.parts.find((p) => p.group === 'citations');
  const citations: AsBuiltView['citations'] = [];
  const numberOf = new Map<string, number>();
  for (const r of cited?.rows ?? []) {
    const handle = r.cites[0]?.handle;
    if (!handle || numberOf.has(handle)) continue;
    const [device = '', command = '', line = '', when = ''] = r.cells;
    numberOf.set(handle, citations.length + 1);
    citations.push({ n: citations.length + 1, device, command, line, when, handle });
  }
  const byHandle = new Map(citations.map((c) => [c.handle, c]));
  const source = (c: Cite) => {
    const known = byHandle.get(c.handle);
    const time = known?.when || (c.at !== null ? utc(c.at) : '');
    const params = { command: known?.command || c.command || t('cite.noCommand'), device: known?.device || c.device, line: known?.line ?? (c.seq !== null ? String(c.seq) : ''), time, handle: c.handle };
    return t(params.line ? 'asbuilt.citeSource' : 'asbuilt.citeSourceNoLine', params);
  };
  const r = a.run;
  const how = r.source === 'import' ? t('asbuilt.imported') : t('asbuilt.live', { seed: r.seed });
  const collectedMs = r.finishedMs ?? r.startedMs;
  const n = a.totals;
  return {
    run: utc(r.startedMs),
    runLine: t('asbuilt.runLine', { run: utc(r.startedMs), how, finished: r.finishedMs !== null ? t('asbuilt.finished', { time: utc(r.finishedMs) }) : '', status: r.status }),
    totals: t('asbuilt.totals', {
      devices: t('plural.device', { count: n.devices }),
      reached: n.reached,
      addresses: t('asbuilt.addresses', { count: n.addresses }),
      subnets: t('asbuilt.subnets', { count: n.subnets }),
      conflicts: t('asbuilt.conflicts', { count: n.conflicts }),
      gaps: t('asbuilt.gaps', { count: n.gaps }),
      withheld: t('asbuilt.withheld', { count: n.withheld }),
    }),
    times: t(r.atKind === 'import' ? 'asbuilt.times.import' : 'asbuilt.times.reply'),
    stamp: t(r.source === 'import' ? 'asbuilt.asImported' : 'asbuilt.asCollected', { time: utc(collectedMs) }),
    sections: a.parts
      .filter((p) => p.group !== 'citations')
      .map((p) => ({
        key: p.key,
        group: p.group,
        title: p.title,
        device: p.device,
        columns: p.columns,
        rows: p.rows.map((row) => ({
          cells: row.cells,
          cited: [numberRanges(row.cites.flatMap((c) => numberOf.get(c.handle) ?? [])), ...row.cites.filter((c) => !numberOf.has(c.handle)).map((c) => c.handle)].filter(Boolean).join(', '),
          source: row.cites.map(source).join('; '),
        })),
        empty: emptyLine(p),
        gaps: p.gaps.map((g) => ({ device: g.device, table: tableLabel(g.table), why: coverageLabel(g.coverage, utc) })),
        withheld: p.withheld ? t('asbuilt.withheldPart', { title: p.title }) : null,
      })),
    citations,
    citationsWithheld: cited?.withheld ? t('asbuilt.withheldPart', { title: cited.title }) : null,
  };
}

/**
 * The run's topology as the review would place it on an empty page: the
 * same builder the crawl review hands to the diagram, with nothing drawn
 * yet for it to match. The report draws devices as their symbols.
 */
export function runDiagram(built: TopologyBuilt, projectId: string): { nodes: TopoNode[]; edges: TopoEdge[] } {
  const topo = buildTopology({ devices: built.devices, notVisited: built.notVisited }, projectId, { origin: { x: 80, y: 80 }, nodeStyle: 'glyph', existingNodes: [], existingEdges: [] });
  // In the look a link has on a new page: with none, each was drawn with an
  // arrowhead at the end it happened to be read at.
  const style = linkStyleDefaults(undefined);
  return { nodes: topo.nodes, edges: topo.edges.map((e) => ({ ...e, data: { ...style, ...(e.data ?? {}) } }) as TopoEdge) };
}

/** A project's collection runs an as-built may be read from, newest first:
 *  those that reached a device and are no longer running, as the
 *  assistant's as-built chooses its newest run. A dry run reaches none. */
export function documentableRuns(runs: readonly CollectionRunSummary[]): CollectionRunSummary[] {
  return runs.filter((r) => !r.planOnly && r.devices > 0 && r.status !== 'running').sort((a, b) => b.startedMs - a.startedMs);
}
