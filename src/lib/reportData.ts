/**
 * What a PDF report says, gathered from the project: its rows,
 * already worded, so the layout only lays them out.
 */
import { availabilityModel, type AvailabilityModel, type MonitoredSpan, type ReportCheck } from './availabilityReport';
import { cableSchedule } from './cableSchedule';
import { allEdges, allNodes } from './pages';
import { availability, type Sample } from './sparkline';
import type { ReportInput, ReportSection, ReportTemplate } from './reportPdf';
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
}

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
  const devices = allNodes(s.doc).filter((n) => n.type === 'device' && !['zone', 'text', 'rectangle', 'rounded', 'circle', 'diamond', 'callout', 'cloud'].includes((n.data as DeviceNodeData).deviceType));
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
  };
}
