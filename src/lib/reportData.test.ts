import { describe, expect, it } from 'vitest';

import { reportInput } from './reportData';
import { REPORT_TEMPLATES } from './reportPdf';
import { emptyDocument, type TopoNode } from '../state/store';
import type { EventRow, Probe } from '../types/domain';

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
