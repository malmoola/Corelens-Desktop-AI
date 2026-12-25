import { describe, expect, it } from 'vitest';

import { capsFor } from './linkStyle';
import { asBuiltView, documentableRuns, numberRanges, reportInput, runDiagram } from './reportData';
import { REPORT_TEMPLATES } from './reportPdf';
import { ACL_A, VERSION_A, sampleAsBuilt } from './asBuilt.fixture';
import type { CollectionRunSummary, TopologyBuilt } from './ipc';
import { emptyDocument, type TopoNode } from '../state/store';
import type { DeviceNodeData, EventRow, LinkData, Probe } from '../types/domain';

describe('what a report says', () => {
  const doc = emptyDocument();
  doc.pages[0]!.nodes = [
    { id: 'a', type: 'device', position: { x: 0, y: 0 }, data: { label: 'CORE-SW1', deviceType: 'core-switch', tags: [], vendor: 'Cisco', model: 'C9300', serial: 'S1', site: 'Lab', rack: 'R01', rackU: 40, addresses: [{ id: 'x', label: 'Mgmt', address: '192.0.2.10', isPrimary: true }],
      inventory: { collectedAt: 0, vlans: [], routes: [], spanningTree: [], ports: [{ port: 'Gi1/0/1', status: 'connected', speed: '1000', duplex: 'full', mode: 'trunk', trunkVlans: '1,10', errors: { input: 1, crc: 2, output: 0, collisions: 0, resets: 0, drops: 9 } }] } } },
    { id: 'z', type: 'device', position: { x: 0, y: 0 }, data: { label: 'Server room', deviceType: 'zone', tags: [] } },
  ] as unknown as TopoNode[];
  doc.probes = [{ id: 'p', objectKind: 'node', objectId: 'a', name: 'SSH', kind: 'tcp', target: '192.0.2.10', tcpPort: 22, intervalSeconds: 10, failureThreshold: 3, recoveryThreshold: 2, enabled: true, maintenance: false } as Probe];
  const r = reportInput({
    meta: { id: 'm', name: 'Lab', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false },
    doc, template: REPORT_TEMPLATES[0]!, sections: ['devices'], generatedAt: new Date(0),
    runtime: new Map([['p', { probeId: 'p', status: 'down' as const, lastRttMs: null, lastSuccessMs: null, lastFailureMs: 1, lastSummary: 'Refused', consecutiveFailures: 3, failureThreshold: 3 }]]),
    samples: new Map([['p', [{ timestampMs: 1, status: 'healthy', rttMs: 1 }, { timestampMs: 2, status: 'down', rttMs: null }, { timestampMs: 3, status: 'down', rttMs: null }, { timestampMs: 4, status: 'healthy', rttMs: 1 }]]]),
    events: [{ id: 'e', projectId: 'm', sessionId: null, timestampMs: 0, objectType: 'node', objectId: 'a', objectName: 'CORE-SW1', eventType: 'transition', previousStatus: 'healthy', currentStatus: 'down', probeType: 'tcp', target: '192.0.2.10', rttMs: null, message: 'Refused' }],
    nodeStatus: () => 'down', typeLabel: (t) => t.toUpperCase(), diagrams: [], diffs: [],
  });

  it('lists devices, not drawing shapes, with where they are', () => {
    expect(r.devices).toEqual([{ name: 'CORE-SW1', type: 'CORE-SWITCH', address: '192.0.2.10', model: 'Cisco C9300', serial: 'S1', location: 'Lab / R01 / U40', status: 'Down' }]);
    expect(r.statusCounts.down).toBe(1);
  });

  it('words ports, checks and results the way the tables show them', () => {
    expect(r.ports[0]).toEqual({ device: 'CORE-SW1', port: 'Gi1/0/1', status: 'connected', speed: '1000 full', vlan: 'trunk 1,10', errors: '3' });
    expect(r.probes[0]).toMatchObject({ object: 'CORE-SW1', kind: 'TCP', target: '192.0.2.10:22', every: '10 s', thresholds: '3 down / 2 up', enabled: 'yes' });
    expect(r.results[0]).toMatchObject({ status: 'Down', rtt: '—', availability: '50%', last: 'Refused' });
    expect(r.transitions[0]).toMatchObject({ object: 'CORE-SW1', change: 'Up → Down', time: '1970-01-01 00:00' });
  });
});

// The Results were read from the window of the session in progress: the last
// 120 samples of each check, and nothing once checks were stopped. A report
// made after Stop said "Unknown, Not run" for every check, and a month's
// report gave 100% for a check that had been down six hours two weeks before.
describe('a report\u2019s results, from what was recorded', () => {
  const HOUR = 3_600_000;
  const DAY = 24 * HOUR;
  const doc = emptyDocument();
  doc.pages[0]!.nodes = [
    { id: 'fw', type: 'device', position: { x: 0, y: 0 }, data: { label: 'EDGE-FW', deviceType: 'firewall', tags: [] } },
    { id: 'sw', type: 'device', position: { x: 0, y: 0 }, data: { label: 'CORE-SW1', deviceType: 'core-switch', tags: [] } },
  ] as unknown as TopoNode[];
  const probe = (id: string, objectId: string, target: string): Probe =>
    ({ id, objectKind: 'node', objectId, name: 'Ping', kind: 'icmp', target, intervalSeconds: 5, failureThreshold: 3, recoveryThreshold: 2, enabled: true }) as unknown as Probe;
  doc.probes = [probe('p-fw', 'fw', '192.0.2.1'), probe('p-sw', 'sw', '192.0.2.10')];
  const change = (id: string, sessionId: string, at: number, objectId: string, name: string, target: string, from: 'unknown' | 'healthy' | 'down', to: 'healthy' | 'down', message: string): EventRow => ({
    id, projectId: 'm', sessionId, timestampMs: at, objectType: 'node', objectId, objectName: name, eventType: 'transition',
    previousStatus: from, currentStatus: to, probeType: 'icmp', target, rttMs: null, message,
  });
  // Thirty days in one session, the firewall down for six hours in the middle; then a short second session.
  const events = [
    change('e1', 's1', 0, 'fw', 'EDGE-FW', '192.0.2.1', 'unknown', 'healthy', 'Reply in 2 ms'),
    change('e2', 's1', 0, 'sw', 'CORE-SW1', '192.0.2.10', 'unknown', 'healthy', 'Reply in 1 ms'),
    change('e3', 's1', 14 * DAY, 'fw', 'EDGE-FW', '192.0.2.1', 'healthy', 'down', 'No reply to 3 in a row'),
    change('e4', 's1', 14 * DAY + 6 * HOUR, 'fw', 'EDGE-FW', '192.0.2.1', 'down', 'healthy', 'Reply in 2 ms'),
    change('e5', 's2', 30 * DAY + HOUR, 'fw', 'EDGE-FW', '192.0.2.1', 'unknown', 'healthy', 'Reply in 3 ms'),
    change('e6', 's2', 30 * DAY + HOUR, 'sw', 'CORE-SW1', '192.0.2.10', 'unknown', 'down', 'No reply to 3 in a row'),
  ];
  const sessions = [{ id: 's1', fromMs: 0, toMs: 30 * DAY }, { id: 's2', fromMs: 30 * DAY + HOUR, toMs: 30 * DAY + 2 * HOUR }];
  const made = (template: 'monthly' | 'verification', over: Partial<Parameters<typeof reportInput>[0]> = {}) =>
    reportInput({
      meta: { id: 'm', name: 'Lab', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false },
      doc, template: REPORT_TEMPLATES.find((t) => t.id === template)!, sections: ['results'], generatedAt: new Date(31 * DAY),
      // Checks were stopped: nothing is live.
      runtime: new Map(), samples: new Map(), events: [],
      history: { events, sessions, now: 31 * DAY },
      nodeStatus: () => 'unknown', typeLabel: (t) => t, diagrams: [], diffs: [],
      ...over,
    });

  it('a month\u2019s report counts an outage of two weeks ago, with checks stopped', () => {
    const r = made('monthly');
    const fw = r.results[0]!;
    // Six hours down of thirty days and an hour watched.
    expect(fw.availability).toBe('99.17%');
    expect(fw).toMatchObject({ status: 'Up', last: 'Reply in 3 ms' });
    expect(r.results[1]).toMatchObject({ status: 'Down', last: 'No reply to 3 in a row' });
    expect(r.resultsNote).toMatch(/recorded history, 1970-01-01 00:00 to 1970-01-31 02:00/);
    expect(r.resultsNote).toMatch(/not running when the report was made/);
  });

  it('carries the golden configurations’ verdicts as the report prints them, and none where none were asked for', () => {
    expect(made('verification').baselines).toBeUndefined();
    const verdict = { baselineId: 'b1', baselineName: 'Access', device: 'CORE-SW1', address: '192.0.2.10', source: 'backup' as const, folder: 'CORE-SW1', file: 'f', taken: '19700101-000000', missing: [{ line: 3, text: 'ntp server 192.0.2.123', section: [] }], extra: [], missingCount: 1, extraCount: 0, ignored: 0, truncated: false, secrets: 0, cut: 0 };
    const r = made('verification', { baselines: [verdict] });
    expect(r.baselines).toEqual([expect.objectContaining({ device: 'CORE-SW1', baseline: 'Access', result: '1 missing', lines: ['- ntp server 192.0.2.123'] })]);
  });

  it('a verification report is of the last run of checks, not of the month before it', () => {
    const r = made('verification');
    expect(r.results[0]).toMatchObject({ status: 'Up', availability: '100.00%', last: 'Reply in 3 ms' });
    expect(r.results[1]).toMatchObject({ status: 'Down', availability: '0.00%' });
    expect(r.resultsNote).toMatch(/last run of checks, 1970-01-31 01:00 to 1970-01-31 02:00/);
  });

  it('what a check finds now is still the live result while checks run', () => {
    const r = made('monthly', {
      runtime: new Map([['p-fw', { probeId: 'p-fw', status: 'warning' as const, lastRttMs: 41.26, lastSuccessMs: 1, lastFailureMs: null, lastSummary: 'Reply in 41 ms', consecutiveFailures: 0, failureThreshold: 3 }]]),
    });
    expect(r.results[0]).toMatchObject({ status: 'Warning', rtt: '41.3 ms', last: 'Reply in 41 ms', availability: '99.17%' });
    expect(r.resultsNote).not.toMatch(/not running/);
  });

  it('says so where nothing was ever recorded', () => {
    const r = made('monthly', { history: { events: [], sessions: [], now: 31 * DAY } });
    expect(r.results[0]).toMatchObject({ status: 'Not checked', availability: '\u2014', last: 'Not run' });
    expect(r.resultsNote).toMatch(/No check has run/);
  });
});

describe("a collection run's as-built in words", () => {
  const view = asBuiltView(sampleAsBuilt());
  const section = (key: string) => view.sections.find((s) => s.key === key)!;

  it('numbers the citations in the order the Citations part lists them', () => {
    expect(view.citations.map((c) => [c.n, c.device, c.command, c.line])).toEqual([
      [1, 'EDGE-SW1', 'show version', '1'],
      [2, 'EDGE-SW1', 'show ip interface brief', '2'],
      [3, 'EDGE-SW1', 'show access-lists', '3'],
      [4, 'EDGE-SW2', 'show version', '1'],
    ]);
    expect(view.citations[2]!.handle).toBe(ACL_A.handle);
  });

  it('gives every row the numbers of what it rests on, and those sources in full', () => {
    const rows = view.sections.flatMap((s) => s.rows);
    expect(rows.length).toBe(4);
    for (const row of rows) {
      expect(row.cited).toMatch(/^\d/);
      expect(row.source).toMatch(/ on EDGE-SW\d, log line \d+, 2026-11-30 09:00:0\d UTC \(ev:col-7\//);
    }
    expect(section('configuration:dev-a').rows[0]!.cited).toBe('1, 3');
    expect(section('configuration:dev-a').rows[0]!.source).toBe(
      `show access-lists on EDGE-SW1, log line 3, 2026-11-30 09:00:03 UTC (${ACL_A.handle}); show version on EDGE-SW1, log line 1, 2026-11-30 09:00:01 UTC (${VERSION_A.handle})`,
    );
  });

  it('gives a handle the Citations part does not hold whole', () => {
    const a = sampleAsBuilt();
    a.parts = a.parts.map((p) => (p.group === 'citations' ? { ...p, rows: [], withheld: true } : p));
    const v = asBuiltView(a);
    expect(v.citationsWithheld).toBe('withheld: Citations held something that looks like a secret');
    expect(v.sections.find((s) => s.key === 'configuration:dev-a')!.rows[0]!.cited).toBe(`${ACL_A.handle}, ${VERSION_A.handle}`);
    expect(v.sections.find((s) => s.key === 'configuration:dev-a')!.rows[0]!.source).toContain('show access-lists on dev-a, log line 3, 2026-11-30 09:00:03 UTC');
  });

  it('says why a table is empty: found nothing, not collected, failed', () => {
    expect(section('membership').empty).toBe('None found in this run.');
    expect(section('membership').gaps[0]).toEqual({ device: 'EDGE-SW1', table: 'HA and stack membership', why: 'None found by show switch at 2026-11-30 09:00:04 UTC' });
    expect(section('vrfs').empty).toBe('Not collected in this run.');
    expect(section('vrfs').gaps[0]!.why).toMatch(/no command|not collected|platform/i);
    expect(section('configuration:dev-a').gaps[0]).toEqual({ device: 'EDGE-SW1', table: 'routes', why: 'show ip route failed (timeout): no prompt after 30 s' });
  });

  it('keeps a withheld part as a line saying so, and nothing of it', () => {
    expect(section('addresses:dev-b')).toMatchObject({ rows: [], withheld: 'withheld: Addresses: EDGE-SW2 held something that looks like a secret' });
  });

  it('says which run, when, and whose clock the times are', () => {
    expect(view.runLine).toBe('Collection run of 2026-11-30 09:00:00 UTC, collected live from 192.0.2.10, finished 2026-11-30 09:04:30 UTC, status finished.');
    expect(view.stamp).toBe('As collected at 2026-11-30 09:04:30 UTC');
    expect(view.times).toContain('when the device’s reply arrived');
    expect(view.totals).toBe('2 devices (2 reached). 1 address in 1 subnet; 0 address conflicts. 5 tables a device holds nothing in, each with the reason. 1 section withheld because it still looked as if it held a secret.');
    const imported = asBuiltView({ ...sampleAsBuilt(), run: { ...sampleAsBuilt().run, source: 'import', atKind: 'import', finishedMs: null } });
    expect(imported.stamp).toBe('As imported from files at 2026-11-30 09:00:00 UTC');
    expect(imported.times).toContain('when the files were imported');
  });

  it('writes citation numbers as ranges', () => {
    expect(numberRanges([7, 1, 2, 3, 3, 9, 10])).toBe('1–3, 7, 9–10');
    expect(numberRanges([])).toBe('');
  });

  it('carries the view into the report input', () => {
    const doc = emptyDocument();
    const r = reportInput({
      meta: { id: 'm', name: 'Lab', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false },
      doc, template: REPORT_TEMPLATES.find((x) => x.id === 'asbuilt')!, sections: ['addressing'], generatedAt: new Date(0),
      runtime: new Map(), samples: new Map(), events: [], nodeStatus: () => 'unknown', typeLabel: (t) => t, diagrams: [], diffs: [],
      asBuilt: sampleAsBuilt(),
    });
    expect(r.asBuilt?.run).toBe('2026-11-30 09:00:00 UTC');
  });

  it("carries a model's summary only beside the as-built of the run it is of", () => {
    const summary = { runId: 'col-7', model: 'Ollama qwen3', sentences: [{ text: `EDGE-SW1 runs 17.9.4 [${VERSION_A.handle}].`, handles: [VERSION_A.handle] }], dropped: 0, withheldFacts: 0, leftOutFacts: 0 };
    const sources = (asBuilt: ReturnType<typeof sampleAsBuilt> | undefined) => reportInput({
      meta: { id: 'm', name: 'Lab', customer: '', site: '', ticket: '', engineer: '', description: '', createdAt: 0, updatedAt: 0, archived: false },
      doc: emptyDocument(), template: REPORT_TEMPLATES.find((x) => x.id === 'asbuilt')!, sections: ['summary'], generatedAt: new Date(0),
      runtime: new Map(), samples: new Map(), events: [], nodeStatus: () => 'unknown', typeLabel: (t) => t, diagrams: [], diffs: [],
      asBuilt, modelSummary: { summary, reviewed: false },
    });
    expect(sources(sampleAsBuilt()).modelSummary).toEqual({ label: 'Written by Ollama qwen3; every sentence cites evidence; read before sending.', notes: [], sentences: summary.sentences, reviewed: false });
    expect(sources({ ...sampleAsBuilt(), run: { ...sampleAsBuilt().run, id: 'col-6' } }).modelSummary).toBeUndefined();
    expect(sources(undefined).modelSummary).toBeUndefined();
  });
});

describe("a run's topology as the review draws it", () => {
  const neighbor = (id: string, ip: string, local: string, remote: string) => ({ deviceId: id, shortName: id, addresses: [{ ip, interface: null, isManagement: true }], localInterface: local, remoteInterface: remote, platform: null, capabilities: [], version: null, class: 'switch', discoveredBy: 'cdp', serial: null, chassisId: null, vendor: null });
  const device = (name: string, ip: string, n: ReturnType<typeof neighbor>) => ({ hostname: name, address: ip, addresses: [{ ip, interface: null, isManagement: true }], probeTarget: ip, class: 'switch', platform: null, serial: null, version: null, neighbors: [n], hops: 0, reachedBy: 'ssh', attached: [], portChannels: [], defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {} });
  const built = {
    crawlRunId: 'topo-col-7',
    devices: [device('EDGE-SW1', '192.0.2.10', neighbor('EDGE-SW2', '192.0.2.11', 'Gi1/0/1', 'Gi1/0/2')), device('EDGE-SW2', '192.0.2.11', neighbor('EDGE-SW1', '192.0.2.10', 'Gi1/0/2', 'Gi1/0/1'))],
    notVisited: [],
    graph: { nodes: [], links: [], l3: [], overlays: [], endpoints: [], findings: [] },
  } as unknown as TopologyBuilt;

  it('places every device and the cable between them on an empty page', () => {
    const { nodes, edges } = runDiagram(built, 'm');
    expect(nodes.map((n) => (n.data as DeviceNodeData).label).sort()).toEqual(['EDGE-SW1', 'EDGE-SW2']);
    expect(edges).toHaveLength(1);
    // With the look of a link on a new page, and no arrowhead: the end a
    // cable happened to be read at says nothing of the network.
    const data = edges[0]!.data as LinkData;
    expect([data.direction, data.pathType]).toEqual(['none', 'bezier']);
    expect(capsFor(data)).toEqual({ start: 'none', end: 'none' });
  });
});

describe('the runs an as-built may be read from', () => {
  const run = (id: string, startedMs: number, over: Partial<CollectionRunSummary> = {}): CollectionRunSummary => ({
    id, projectId: 'p', seed: '192.0.2.10', startedMs, finishedMs: startedMs + 1000, status: 'finished', planOnly: false, diagnosticDir: null, source: 'live', devices: 2, ...over,
  });

  it('are the finished ones that collected something, newest first, as the assistant chooses', () => {
    const runs = [
      run('old', 1),
      run('dry', 5, { planOnly: true, devices: 0 }),
      run('good', 2),
      run('still-going', 4, { status: 'running', finishedMs: null }),
      run('reached-nothing', 3, { devices: 0 }),
    ];
    expect(documentableRuns(runs).map((r) => r.id)).toEqual(['good', 'old']);
  });
});
