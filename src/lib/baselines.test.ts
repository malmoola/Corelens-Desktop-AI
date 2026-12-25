import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { baselineProblem, baselineSummary, baselineVerdicts, groupChoices, groupKeys, judgeBaselinesNow, newestPerBaseline, parseIgnore, reportRows, takenMs, verdictsFor } from './baselines';
import { ipc, type BaselineVerdict } from './ipc';
import { projectLeft } from './projectLeft';
import type { TopoNode } from '../state/store';

const node = (id: string, data: Record<string, unknown>): TopoNode =>
  ({ id, type: 'device', position: { x: 0, y: 0 }, data: { tags: [], addresses: [], ...data } }) as unknown as TopoNode;

const verdict = (over: Partial<BaselineVerdict>): BaselineVerdict => ({
  baselineId: 'b1', baselineName: 'Access', device: 'EXAMPLE-SW-A', address: '192.0.2.11', source: 'backup',
  folder: 'EXAMPLE-SW-A', file: 'f', taken: '20260829-090000', missing: [], extra: [], missingCount: 0, extraCount: 0, ignored: 0, truncated: false, secrets: 0, cut: 0,
  ...over,
});

describe('groupKeys', () => {
  const nodes = [
    node('a', { label: 'EXAMPLE-SW-A', role: 'Access', vendor: 'Cisco', tags: ['floor-2'], site: 'Example Site', addresses: [{ address: '192.0.2.11' }, { address: '198.51.100.11' }] }),
    node('b', { label: 'EXAMPLE-SW-B', addresses: [{ address: '192.0.2.12' }] }),
    // A second drawing of A, on another page: the first keeps the name.
    node('a2', { label: 'EXAMPLE-SW-A', role: 'Core', addresses: [] }),
    { ...node('z', { label: 'Zone' }), type: 'zone' } as unknown as TopoNode,
  ];

  it('keys each drawn device by its name and every address, with what its groups match on', () => {
    const keys = groupKeys(nodes, 'Project Site');
    const a = { site: 'Example Site', role: 'Access', vendor: 'Cisco', tags: ['floor-2'] };
    expect(keys['EXAMPLE-SW-A']).toEqual(a);
    expect(keys['192.0.2.11']).toEqual(a);
    expect(keys['198.51.100.11']).toEqual(a);
    // No site of its own: the project's.
    expect(keys['EXAMPLE-SW-B']).toEqual({ site: 'Project Site', role: '', vendor: '', tags: [] });
    expect(keys.Zone).toBeUndefined();
  });

  it('offers the values the diagram has for each kind of group', () => {
    expect(groupChoices(nodes, 'role')).toEqual(['Access', 'Core']);
    expect(groupChoices(nodes, 'tag')).toEqual(['floor-2']);
    expect(groupChoices(nodes, 'device')).toEqual(['EXAMPLE-SW-A', 'EXAMPLE-SW-B']);
    expect(groupChoices(nodes, 'all')).toEqual([]);
  });
});

describe('verdicts on the diagram', () => {
  it('finds a drawn device\'s verdicts by its name or its address', () => {
    const vs = [verdict({}), verdict({ device: 'EXAMPLE-SW-B', address: '192.0.2.12' })];
    expect(verdictsFor(vs, { label: 'EXAMPLE-SW-A', addresses: [] })).toHaveLength(1);
    expect(verdictsFor(vs, { label: 'Drawn otherwise', addresses: [{ address: '192.0.2.12' }] })[0]!.device).toBe('EXAMPLE-SW-B');
    expect(verdictsFor(vs, { label: 'EXAMPLE-SW-Z', addresses: [] })).toEqual([]);
  });

  it('reads when each was taken, and keeps the newest of each golden configuration', () => {
    expect(takenMs(verdict({}))).toBe(new Date(2026, 7, 29, 9, 0, 0).getTime());
    expect(takenMs(verdict({ source: 'collection', taken: '1788000000000' }))).toBe(1788000000000);
    const older = verdict({ taken: '20260801-090000', missingCount: 3 });
    const newer = verdict({ source: 'collection', taken: String(new Date(2026, 7, 30).getTime()) });
    const other = verdict({ baselineId: 'b2', baselineName: 'Every device', extraCount: 2 });
    expect(newestPerBaseline([older, newer, other])).toEqual([newer, other]);
  });

  // Two switches still called by the same name are two devices: a
  // collection run names a device by what it calls itself, and its address
  // tells them apart. A backup filed without an address is still the same
  // device as a collection of that name.
  it('keeps two devices of one name apart by their addresses', () => {
    const one = verdict({ device: 'Switch', address: '192.0.2.1', source: 'collection', taken: String(new Date(2026, 7, 30).getTime()), missingCount: 1 });
    const two = verdict({ device: 'Switch', address: '192.0.2.2', source: 'collection', taken: String(new Date(2026, 7, 31).getTime()) });
    expect(newestPerBaseline([one, two])).toEqual([one, two]);
    expect(reportRows([one, two]).map((r) => r.result)).toEqual(['1 missing', 'Matches']);
    const filedWithout = verdict({ device: 'Switch', address: null, taken: '20260801-090000', extraCount: 4 });
    expect(newestPerBaseline([filedWithout, two])).toEqual([two]);
  });

  it('says in a few words whether a device is as its golden configurations have it', () => {
    expect(baselineSummary([])).toBe('');
    expect(baselineSummary([verdict({})])).toBe('Matches Access');
    expect(baselineSummary([verdict({ missingCount: 2, extraCount: 1 }), verdict({ baselineId: 'b2', baselineName: 'Every device' })]))
      .toBe('Access: 2 missing, 1 extra; matches Every device');
    expect(baselineSummary([verdict({ extraCount: 1 })])).toBe('Access: 1 extra');
  });
});

describe('the report', () => {
  it('gives a row per device and golden configuration, the differing first, with the lines', () => {
    const rows = reportRows([
      verdict({}),
      verdict({ device: 'EXAMPLE-SW-B', missingCount: 1, missing: [{ line: 4, text: 'ntp server 192.0.2.123', section: [] }], extraCount: 1, extra: [{ line: 9, text: 'shutdown', section: ['interface Vlan10'] }] }),
    ]);
    expect(rows.map((r) => [r.device, r.result])).toEqual([
      ['EXAMPLE-SW-B', '1 missing, 1 extra'],
      ['EXAMPLE-SW-A', 'Matches'],
    ]);
    expect(rows[0]!.lines).toEqual(['- ntp server 192.0.2.123', '+ interface Vlan10 › shutdown']);
    expect(rows[1]!.taken).toBe('2026-08-29 09:00');
  });
});

describe('parseIgnore', () => {
  it('takes one pattern a line and drops the blank ones', () => {
    expect(parseIgnore('^snmp-server location \n\n  ^banner \n')).toEqual(['^snmp-server location', '^banner']);
  });
});

describe('judging when asked', () => {
  /** Each call to the backend, answered when the test says. */
  let calls: { resolve: (v: BaselineVerdict[]) => void; reject: (e: Error) => void }[];
  beforeEach(() => {
    projectLeft();
    calls = [];
    vi.spyOn(ipc, 'judgeBaselines').mockImplementation(
      () => new Promise<BaselineVerdict[]>((resolve, reject) => void calls.push({ resolve, reject })),
    );
  });
  afterEach(() => {
    vi.restoreAllMocks();
    projectLeft();
  });

  // A golden configuration saved, or a backup group ended, while a judging
  // that began before it is still running: the answer to that earlier one
  // does not know of the change, so it is judged once more after it.
  it('judges again after the one running when asked during it, and shares that second one', async () => {
    const first = judgeBaselinesNow();
    const second = judgeBaselinesNow();
    const third = judgeBaselinesNow();
    expect(calls).toHaveLength(1);
    calls[0]!.resolve([]);
    expect(await first).toEqual([]);
    await vi.waitFor(() => expect(calls).toHaveLength(2));
    const fresh = [verdict({ missingCount: 1 })];
    calls[1]!.resolve(fresh);
    expect(await second).toEqual(fresh);
    expect(await third).toEqual(fresh);
    expect(calls).toHaveLength(2);
    expect(baselineVerdicts.get()).toEqual(fresh);
  });

  it('keeps nothing of a project closed while its judging was running', async () => {
    const asked = judgeBaselinesNow();
    projectLeft();
    // The next project asks for its own, and is not handed the closed one's.
    const next = judgeBaselinesNow();
    expect(calls).toHaveLength(2);
    calls[0]!.resolve([verdict({})]);
    await asked;
    expect(baselineVerdicts.get()).toBeNull();
    calls[1]!.reject(new Error('the backup folder is gone'));
    await next;
    expect(baselineProblem.get()).toBe('the backup folder is gone');
    const late = judgeBaselinesNow();
    projectLeft();
    calls[2]!.reject(new Error('of the closed project'));
    await late;
    expect(baselineProblem.get()).toBeNull();
  });
});
