import { describe, expect, it } from 'vitest';
import { citedDeviceNames, citeLabel, coverageLabel, handleChip, parseHandle, rawLabel, resolvedLabel, splitHandles } from './cite';
import type { Cite } from './ipc';
import { formatTime } from './timeFormat';

const at = Date.UTC(2026, 10, 30, 14, 5, 9);
const cite: Cite = { run: 'col-1', runSource: 'live', device: 'dev-a', table: 'arp', command: 'show ip arp vrf BLUE', seq: 7, at, atKind: 'reply', handle: 'ev:col-1/dev-a/7/arp/0123456789ab' };

describe('evidence handles', () => {
  it('takes a row handle apart', () => {
    expect(parseHandle(' ev:col-1/dev-a/7/arp/0123456789ab ')).toEqual({ kind: 'row', run: 'col-1', device: 'dev-a', seq: 7, table: 'arp', h12: '0123456789ab' });
    expect(parseHandle('ev:imp-2/dev-b/0/mac_table/abcdefabcdef')).toEqual({ kind: 'row', run: 'imp-2', device: 'dev-b', seq: 0, table: 'mac_table', h12: 'abcdefabcdef' });
  });

  it('keeps the slashes and colons of a link end', () => {
    expect(parseHandle('ev:col-1/link/SW-A:Gi1/0/1~SW-B:ge-0/0/0:1/0123456789ab')).toEqual({ kind: 'link', run: 'col-1', ends: 'SW-A:Gi1/0/1~SW-B:ge-0/0/0:1', h12: '0123456789ab' });
    expect(parseHandle('ev:col-1/l3/R1:Gi0/1~R2:Gi0/1/0123456789ab')?.kind).toBe('l3');
  });

  it('refuses what is not a handle', () => {
    for (const bad of ['', 'col-1/dev-a/7/arp/0123456789ab', 'ev:/dev-a/7/arp/0123456789ab', 'ev:col-1/dev-a/x/arp/0123456789ab', 'ev:col-1/dev-a/7/arp/0123', 'ev:col-1/dev-a/7/arp/0123456789AB', 'ev:col-1/dev-a/7/arp/extra/0123456789ab', 'ev:col-1/link/nowhere/0123456789ab']) {
      expect(parseHandle(bad), bad).toBeNull();
    }
  });
});

describe('a cite in words', () => {
  it('says the command, the device and whose clock the time is', () => {
    const line = citeLabel(cite, 'dtg-zulu');
    expect(line).toContain('show ip arp vrf BLUE on dev-a');
    expect(line).toContain(formatTime(at, 'dtg-zulu'));
    expect(line).toContain('when the reply arrived');
  });

  it('says an imported run was imported', () => {
    const line = citeLabel({ ...cite, runSource: 'import', atKind: 'import' }, 'dtg-zulu');
    expect(line).toContain('imported at');
    expect(line).not.toContain('reply arrived');
  });

  it('says when a fact has no command or no time', () => {
    expect(citeLabel({ ...cite, command: null, at: null })).toBe('no command recorded on dev-a, time not recorded');
  });

  it('says a reply was not kept, and why', () => {
    expect(rawLabel({ state: 'notKept', keptRuns: 10 })).toBe('Raw reply not kept: only the newest 10 runs and pinned runs keep them.');
    expect(rawLabel({ state: 'none' })).toBe('No reply stands behind this fact.');
    expect(rawLabel({ state: 'kept', text: 'x' })).toBeNull();
  });

  it('says evidence changed rather than naming another row', () => {
    expect(resolvedLabel({ state: 'changed', handle: cite.handle })).toBe('Evidence changed since it was cited.');
  });

  it('says a link was derived, and from which commands as sent', () => {
    const line = resolvedLabel({
      state: 'found',
      cite: { ...cite, table: 'link', command: null, seq: null, at: null },
      row: {},
      raw: { state: 'none' },
      derivedFrom: [
        { device: 'dev-a', command: 'show_cdp_neighbors_detail', note: '', cmd: 'show cdp neighbors detail', seq: 2, at },
        // A step the run's log has no line for is named by its step.
        { device: 'dev-b', command: 'show_cdp_neighbors_detail', note: '' },
      ],
    });
    expect(line).toBe('Derived by Corelens from 2 rows: show cdp neighbors detail on dev-a; show_cdp_neighbors_detail on dev-b');
  });

  it('never says a derived fact came from no rows', () => {
    const found = { state: 'found' as const, cite: { ...cite, command: null, seq: null, at: null }, raw: { state: 'none' as const }, derivedFrom: [] };
    expect(resolvedLabel({ ...found, cite: { ...found.cite, table: 'l3' }, row: { subnet: '192.0.2.0/30', proto: 'ospf' } })).toBe(
      'Derived by Corelens: both ends have an address in 192.0.2.0/30, confirmed as neighbours by ospf',
    );
    expect(resolvedLabel({ ...found, cite: { ...found.cite, table: 'l3' }, row: { subnet: '192.0.2.0/30', proto: '' } })).toBe('Derived by Corelens: both ends have an address in 192.0.2.0/30');
    expect(resolvedLabel({ ...found, cite: { ...found.cite, table: 'link' }, row: {} })).toBe('Derived by Corelens; the rows it was derived from were not recorded');
  });
});

describe('coverage in words', () => {
  it('reads each of the five states differently', () => {
    const lines = [
      coverageLabel({ state: 'collected', rows: 3 }),
      coverageLabel({ state: 'ranEmpty', command: 'show mac address-table', at, atKind: 'reply' }, 'dtg-zulu'),
      coverageLabel({ state: 'failed', command: 'show ip route', status: 'timeout', error: 'no reply in 30 s' }),
      coverageLabel({ state: 'notRun', command: 'show standby', status: 'refused', reason: null }),
      coverageLabel({ state: 'notPlanned' }),
    ];
    expect(lines).toEqual([
      '3 rows collected',
      `None found by show mac address-table at ${formatTime(at, 'dtg-zulu')}`,
      'show ip route failed (timeout): no reply in 30 s',
      'show standby was refused as not read-only',
      'No command feeds this table on this platform',
    ]);
    expect(new Set(lines).size).toBe(5);
  });

  it('counts one row as one', () => {
    expect(coverageLabel({ state: 'collected', rows: 1 })).toBe('1 row collected');
  });

  it('times an imported empty answer by the import', () => {
    expect(coverageLabel({ state: 'ranEmpty', command: 'show vlan', at, atKind: 'import' }, 'dtg-zulu')).toBe(`None found by show vlan in the files imported at ${formatTime(at, 'dtg-zulu')}`);
    expect(coverageLabel({ state: 'ranEmpty', command: 'show vlan', at: null, atKind: 'reply' })).toBe('None found by show vlan');
  });

  it('says why a command was not run', () => {
    expect(coverageLabel({ state: 'notRun', command: 'show vrf', status: 'planSkipped', reason: 'gate `cap.vrf` is not met' })).toBe('show vrf was left out of the plan: gate `cap.vrf` is not met');
    expect(coverageLabel({ state: 'notRun', command: null, status: 'deviceFailed', reason: 'auth' })).toBe('The device was not collected: auth');
    expect(coverageLabel({ state: 'notRun', command: 'show lldp neighbors detail', status: 'notSent', reason: null })).toBe('show lldp neighbors detail was planned and the run ended before it was sent');
    expect(coverageLabel({ state: 'notRun', command: 'show ip route', status: 'notCaptured', reason: null })).toBe('show ip route was not among the imported files');
    expect(coverageLabel({ state: 'notRun', command: 'show x', status: 'unsupported', reason: '% Invalid input' })).toBe('The device does not support show x: % Invalid input');
    expect(coverageLabel({ state: 'notRun', command: 'show x', status: 'skipped', reason: null })).toBe('show x was not asked');
    expect(coverageLabel({ state: 'failed', command: 'show x', status: 'error', error: null })).toBe('show x failed (error)');
  });
});

describe('handles in an answer', () => {
  const row = 'ev:col-1/dev-a/3/arp/0123456789ab';
  const link = 'ev:col-1/link/SW-A:Gi1/0/1~SW-B:Gi1/0/2/abcdefabcdef';

  it('finds them the way the backend does, the words around them kept', () => {
    expect(splitHandles(`Learned on Vlan10 (${row}). The link [${link}]: up.`)).toEqual([
      { text: 'Learned on Vlan10 (' },
      { handle: row },
      { text: '). The link [' },
      { handle: link },
      { text: ']: up.' },
    ]);
    expect(splitHandles(`${row}.`)).toEqual([{ handle: row }, { text: '.' }]);
  });

  it('leaves alone what only looks like one', () => {
    for (const text of ['prev:x/0123456789ab', 'ev:col-1/dev-a/3/arp/0123456789abcd', 'no handle, ev:col-1/x', 'plain words']) {
      expect(splitHandles(text), text).toEqual([{ text }]);
    }
    expect(splitHandles('')).toEqual([]);
  });

  it('names a chip by its table and device, or by the link\'s ends', () => {
    // The table as a person reads it, not as it is kept.
    expect(handleChip(row)).toBe('ARP · dev-a');
    expect(handleChip('ev:col-1/dev-a/3/mac_table/0123456789ab')).toBe('MAC table · dev-a');
    expect(handleChip(link)).toBe('link SW-A:Gi1/0/1 ↔ SW-B:Gi1/0/2');
    expect(handleChip('ev:nonsense')).toBe('ev:nonsense');
  });

  it('names the device as whoever shows the chip knows it, where it does', () => {
    const facts = [
      { device: 'ACC-1', cites: [{ device: 'dev-acc-1' }, { device: 'dev-acc-1' }] },
      { device: 'DIST-1', cites: [{ device: 'dev-dist-1' }] },
      // Read from two devices: neither id is this fact's device.
      { device: 'ACC-1 and CORE-1', cites: [{ device: 'dev-acc-1' }, { device: 'dev-core-1' }] },
      { device: 'EDGE-1', cites: [] },
    ];
    const named = citedDeviceNames(facts);
    expect(named('dev-acc-1')).toBe('ACC-1');
    expect(named('dev-dist-1')).toBe('DIST-1');
    expect(named('dev-core-1'), 'an id no fact settles stays as it is').toBe('dev-core-1');
    expect(handleChip('ev:col-1/dev-acc-1/3/mac_table/0123456789ab', named)).toBe('MAC table · ACC-1');
    expect(citeLabel({ ...cite, device: named('dev-acc-1') }, 'local-24')).toContain('show ip arp vrf BLUE on ACC-1');
  });
});
