import { describe, expect, it } from 'vitest';
import { sourceWords, whySays } from './evidence';

describe('why a device says what it says', () => {
  const now = 10 * 60 * 60 * 1000;

  it('says nothing where there is no evidence, rather than inventing a source', () => {
    expect(whySays(undefined, 'class')).toBeNull();
    expect(whySays({ platform: { source: 'prompt' } }, 'class')).toBeNull();
  });

  it('writes one sentence with the source, the reporter and the time', () => {
    const evidence = {
      class: { source: 'neighbour-report', seenBy: 'CORE-SW1', seenAtMs: now - 5 * 60_000, detail: 'cisco WS-C2960' },
      uptime: { source: 'snmp:sysUpTime', seenAtMs: now - 3 * 60 * 60_000 },
      hostname: { source: 'prompt', detail: 'EDGE-RTR1' },
    };
    expect(whySays(evidence, 'class', now)).toBe(
      'Read from a neighbour’s advertisement, reported by CORE-SW1, 5 minutes ago. It said: cisco WS-C2960',
    );
    expect(whySays(evidence, 'uptime', now)).toBe('Read from SNMP sysUpTime, 3 hours ago.');
    expect(whySays(evidence, 'hostname', now)).toBe('Read from the device’s own prompt. It said: EDGE-RTR1');
  });

  it('shows an unknown source as it is, so a new one is never hidden', () => {
    expect(sourceWords('api:inventory')).toBe('api:inventory');
    expect(whySays({ serial: { source: 'api:inventory' } }, 'serial', now)).toBe('Read from api:inventory.');
  });

  it('names the command a login read it with, whichever command that was', () => {
    // The commands a crawl names as its sources: a firewall's status,
    // interface and performance readings, and each version spelling that
    // can be the one a device answers.
    for (const command of [
      'show version', 'display version', 'show system info', 'show sysinfo', '/system resource print',
      'net show system', 'nv show system', 'mca-cli-op info', 'mca-dump',
      'get system status', 'get system interface', 'get system performance status', 'show ip interface brief', 'show ip',
    ]) {
      expect(sourceWords(`ssh:${command}`)).toBe(`${command} over SSH`);
    }
    expect(whySays({ class: { source: 'ssh:get system status', detail: 'Version: FortiGate-60F v7.4.4' } }, 'class', now)).toBe(
      'Read from get system status over SSH. It said: Version: FortiGate-60F v7.4.4',
    );
    // No table of its own was read: not a command, and not shown as one.
    expect(sourceWords('ssh:reached-on')).toBe('the address it answered SSH on');
    expect(sourceWords('ssh:')).toBe('ssh:');
  });

  it('says which kind of table gave an address, and that a route named one', () => {
    expect(sourceWords('arp')).toBe('an ARP table, for its MAC (it advertised no address)');
    expect(sourceWords('mac_table')).toBe('a MAC table that lists the address each MAC used (it advertised no address)');
    expect(sourceWords('default-route')).toBe('a default route that names it as the next hop');
  });
});
