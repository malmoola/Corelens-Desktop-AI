import { describe, expect, it } from 'vitest';
import { addressScope, checksSeen, localNetworkBlocked, type CheckSeen } from './localNetwork';
import type { Probe, ProbeRuntime } from '../types/domain';

// What macOS answers a program it has not let onto the local network:
// the ping's send, and a TCP connect, refused with "No route to host".
const BLOCKED_PING = 'Destination unreachable (No route to host (os error 65))';
const BLOCKED_TCP = 'No route to host (os error 65)';
const BLOCKED_PERM = 'Could not send the ping: Operation not permitted (os error 1)';

const blocked = (target: string, said = BLOCKED_PING): CheckSeen => ({ target, answered: false, said });
const answered = (target: string): CheckSeen => ({ target, answered: true, said: 'Reply, 3 ms' });
const timedOut = (target: string): CheckSeen => ({ target, answered: false, said: 'Request timed out' });

describe('addressScope', () => {
  it('counts RFC 1918, link-local and unique local addresses as the local network', () => {
    for (const a of ['10.1.2.3', '172.16.0.1', '172.31.255.254', '192.168.1.1', '169.254.10.20', 'fd00::1', 'fc12:3456::1', 'fe80::1']) {
      expect(addressScope(a), a).toBe('private');
    }
  });
  it('counts other unicast addresses as public', () => {
    for (const a of ['198.51.100.7', '203.0.113.9', '172.32.0.1', '2001:db8::1']) {
      expect(addressScope(a), a).toBe('public');
    }
  });
  it('has no scope for names, loopback, multicast or the unspecified address', () => {
    for (const a of ['switch.example.net', '', '127.0.0.1', '::1', '224.0.0.5', '0.0.0.0', 'ff02::1', '10.1.2', '300.1.1.1']) {
      expect(addressScope(a), a).toBeNull();
    }
  });
});

describe('localNetworkBlocked', () => {
  it('is said on macOS when every private address is refused and a public one answers', () => {
    expect(localNetworkBlocked('macos', [blocked('192.168.1.10'), blocked('10.0.0.1', BLOCKED_TCP), answered('198.51.100.7')])).toBe(true);
  });

  it('is said on macOS when there is no public address and every private one is refused', () => {
    expect(localNetworkBlocked('macos', [blocked('192.168.1.10'), blocked('fe80::1', BLOCKED_PERM)])).toBe(true);
  });

  it('is never said on Windows or Linux, whatever the checks found', () => {
    const seen = [blocked('192.168.1.10'), answered('198.51.100.7')];
    expect(localNetworkBlocked('windows', seen)).toBe(false);
    expect(localNetworkBlocked('linux', seen)).toBe(false);
    expect(localNetworkBlocked(null, seen)).toBe(false);
  });

  it('is not said when one private address answers', () => {
    expect(localNetworkBlocked('macos', [blocked('192.168.1.10'), answered('192.168.1.11'), answered('198.51.100.7')])).toBe(false);
  });

  it('is not said when a private address failed some other way', () => {
    expect(localNetworkBlocked('macos', [blocked('192.168.1.10'), timedOut('192.168.1.11'), answered('198.51.100.7')])).toBe(false);
  });

  it('is not said when public addresses are checked and none of them answers', () => {
    expect(localNetworkBlocked('macos', [blocked('192.168.1.10'), timedOut('198.51.100.7')])).toBe(false);
  });

  it('is not said with no private address checked', () => {
    expect(localNetworkBlocked('macos', [answered('198.51.100.7')])).toBe(false);
    expect(localNetworkBlocked('macos', [])).toBe(false);
  });

  it('leaves names out: only an address says which network it is on', () => {
    expect(localNetworkBlocked('macos', [blocked('switch.example.net')])).toBe(false);
    expect(localNetworkBlocked('macos', [blocked('192.168.1.10'), blocked('switch.example.net', 'Request timed out')])).toBe(true);
  });
});

describe('checksSeen', () => {
  const probe = (id: string, target: string, kind: Probe['kind'] = 'icmp'): Probe => ({
    id, projectId: 'p', objectKind: 'node', objectId: id, name: id, kind, target, intervalSeconds: 10, timeoutMs: 1000,
    failureThreshold: 3, recoveryThreshold: 1, enabled: true, maintenance: false, isPrimary: true,
  });
  const run = (probeId: string, lastSuccessMs: number | null, lastSummary: string | null): ProbeRuntime => ({
    probeId, status: lastSuccessMs ? 'healthy' : 'down', lastRttMs: null, lastSuccessMs, lastFailureMs: null, lastSummary, consecutiveFailures: 0, failureThreshold: 3,
  });

  it('pairs each check that has run with its target, and leaves out the ones that have not', () => {
    const runtime = new Map([['a', run('a', null, BLOCKED_PING)], ['b', run('b', 5, 'Reply, 2 ms')]]);
    expect(checksSeen([probe('a', '192.168.1.10'), probe('b', '198.51.100.7'), probe('c', '10.0.0.1')], runtime)).toEqual([
      { target: '192.168.1.10', answered: false, said: BLOCKED_PING },
      { target: '198.51.100.7', answered: true, said: 'Reply, 2 ms' },
    ]);
  });

  it('leaves out a manual check, which never reaches the network', () => {
    const runtime = new Map([['m', run('m', null, BLOCKED_PING)]]);
    expect(checksSeen([probe('m', '192.168.1.10', 'manual')], runtime)).toEqual([]);
  });
});
