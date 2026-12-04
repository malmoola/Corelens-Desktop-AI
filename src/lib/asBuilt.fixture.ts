/**
 * A collection run's as-built as `asbuilt_data` returns it, for tests:
 * invented names, documentation addresses, and every state a part can be
 * in — rows, none found, not collected, failed and withheld.
 */
import type { AsBuilt, Cite } from './ipc';

export const RUN_STARTED = Date.UTC(2026, 10, 30, 9, 0, 0);
export const RUN_FINISHED = Date.UTC(2026, 10, 30, 9, 4, 30);

const cite = (device: string, seq: number, table: string, h12: string, command: string): Cite => ({
  run: 'col-7',
  runSource: 'live',
  device,
  table,
  command,
  seq,
  at: RUN_STARTED + seq * 1000,
  atKind: 'reply',
  handle: `ev:col-7/${device}/${seq}/${table}/${h12}`,
});

export const VERSION_A = cite('dev-a', 1, 'device', 'aaaaaaaaaaa1', 'show version');
export const VERSION_B = cite('dev-b', 1, 'device', 'bbbbbbbbbbb1', 'show version');
export const ADDR_A = cite('dev-a', 2, 'ip_address', 'aaaaaaaaaaa2', 'show ip interface brief');
export const ACL_A = cite('dev-a', 3, 'acl', 'aaaaaaaaaaa3', 'show access-lists');

export function sampleAsBuilt(): AsBuilt {
  const when = (c: Cite) => `${new Date(c.at!).toISOString().slice(0, 19).replace('T', ' ')} UTC`;
  return {
    run: { id: 'col-7', source: 'live', seed: '192.0.2.10', startedMs: RUN_STARTED, finishedMs: RUN_FINISHED, status: 'finished', atKind: 'reply' },
    parts: [
      {
        key: 'inventory', group: 'inventory', title: 'Inventory', device: null,
        columns: ['Device', 'Hostname', 'Vendor', 'Model', 'Serial', 'OS version', 'Management IP', 'Role', 'Platform'],
        rows: [
          { cells: ['EDGE-SW1', 'EDGE-SW1', 'Cisco', 'C9200L', 'FAKE0000001', '17.9.4', '192.0.2.10', 'access', 'cisco_ios'], cites: [VERSION_A] },
          { cells: ['EDGE-SW2', 'EDGE-SW2', 'Cisco', 'C9200L', 'FAKE0000002', '17.9.4', '192.0.2.11', 'access', 'cisco_ios'], cites: [VERSION_B] },
        ],
        gaps: [], withheld: false,
      },
      {
        key: 'membership', group: 'inventory', title: 'HA and stack membership', device: null,
        columns: ['Device', 'Kind', 'Member', 'Role', 'Model', 'Serial', 'Peer link'],
        rows: [],
        gaps: [
          { device: 'EDGE-SW1', table: 'ha_pair', coverage: { state: 'ranEmpty', command: 'show switch', at: RUN_STARTED + 4000, atKind: 'reply' } },
          { device: 'EDGE-SW2', table: 'ha_pair', coverage: { state: 'ranEmpty', command: 'show switch', at: RUN_STARTED + 5000, atKind: 'reply' } },
        ],
        withheld: false,
      },
      {
        key: 'addresses:dev-a', group: 'addressing', title: 'Addresses: EDGE-SW1', device: 'EDGE-SW1',
        columns: ['Interface', 'Address', 'VRF', 'Kind', 'Description'],
        rows: [{ cells: ['Vlan10', '192.0.2.1/24', 'default', 'primary', 'users'], cites: [ADDR_A] }],
        gaps: [], withheld: false,
      },
      {
        key: 'addresses:dev-b', group: 'addressing', title: 'Addresses: EDGE-SW2', device: 'EDGE-SW2',
        columns: ['Interface', 'Address', 'VRF', 'Kind', 'Description'],
        rows: [], gaps: [], withheld: true,
      },
      {
        key: 'vrfs', group: 'addressing', title: 'VRFs', device: null,
        columns: ['Device', 'VRF', 'RD', 'Import', 'Export', 'Interfaces'],
        rows: [],
        gaps: [
          { device: 'EDGE-SW1', table: 'vrf', coverage: { state: 'notPlanned' } },
          { device: 'EDGE-SW2', table: 'vrf', coverage: { state: 'notPlanned' } },
        ],
        withheld: false,
      },
      {
        key: 'configuration:dev-a', group: 'configuration', title: 'Configuration: EDGE-SW1', device: 'EDGE-SW1',
        columns: ['Item', 'Detail'],
        rows: [{ cells: ['Access lists', '3 rules in 1 list'], cites: [ACL_A, VERSION_A] }],
        gaps: [{ device: 'EDGE-SW1', table: 'route', coverage: { state: 'failed', command: 'show ip route', status: 'timeout', error: 'no prompt after 30 s' } }],
        withheld: false,
      },
      {
        key: 'citations', group: 'citations', title: 'Citations', device: null,
        columns: ['Device', 'Command', 'Log line', 'When'],
        rows: [
          { cells: ['EDGE-SW1', 'show version', '1', when(VERSION_A)], cites: [VERSION_A] },
          { cells: ['EDGE-SW1', 'show ip interface brief', '2', when(ADDR_A)], cites: [ADDR_A] },
          { cells: ['EDGE-SW1', 'show access-lists', '3', when(ACL_A)], cites: [ACL_A] },
          { cells: ['EDGE-SW2', 'show version', '1', when(VERSION_B)], cites: [VERSION_B] },
        ],
        gaps: [], withheld: false,
      },
    ],
    totals: { devices: 2, reached: 2, addresses: 1, subnets: 1, conflicts: 0, gaps: 5, withheld: 1 },
  };
}
