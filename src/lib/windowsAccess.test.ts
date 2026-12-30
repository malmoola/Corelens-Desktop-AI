import { describe, expect, it } from 'vitest';

import { accessCommands, isAddress, LISTENER, RULE_NAME, thisComputerFor } from './windowsAccess';
import type { LocalNetworks } from './ipc';

const nets: LocalNetworks = {
  gateway: '192.0.2.1',
  interfaces: [
    { name: 'eth0', address: '192.0.2.10', prefix: 24, subnet: '192.0.2.0/24', hosts: 254, defaultRoute: true },
    { name: 'eth1', address: '198.51.100.7', prefix: 25, subnet: '198.51.100.0/25', hosts: 126, defaultRoute: false },
  ],
};

describe('the commands that open a Windows server and close it again', () => {
  it('names the listener and the rule the same way in both', () => {
    const made = accessCommands('dc1.example.net', '192.0.2.10');
    expect(made).not.toBeNull();
    const { on, off } = made!;
    for (const block of [on, off]) {
      expect(block).toContain(`-Name '${RULE_NAME}'`);
      expect(block).toContain(`winrm/config/Listener -SelectorSet ${LISTENER}`);
    }
    expect(on).toContain('New-WSManInstance');
    expect(on).toContain('New-NetFirewallRule');
    expect(off.split('\n')).toEqual([
      `Remove-WSManInstance -ResourceURI winrm/config/Listener -SelectorSet ${LISTENER}`,
      `Remove-NetFirewallRule -Name '${RULE_NAME}'`,
    ]);
  });

  it('lets in this computer alone, on the HTTPS port alone', () => {
    const { on } = accessCommands('dc1.example.net', ' 192.0.2.10 ')!;
    const rule = on.split('\n').find((l) => l.startsWith('New-NetFirewallRule'))!;
    expect(rule).toContain('-RemoteAddress 192.0.2.10 ');
    expect(rule).toContain('-Direction Inbound -Protocol TCP -LocalPort 5986');
    expect(rule).toContain('-Action Allow');
    expect(rule).not.toMatch(/-RemoteAddress\s+(Any|\*)/i);
    expect(on).not.toContain('5985');
  });

  it('is written for this server: its certificate is found by the name the project has', () => {
    const { on } = accessCommands('dc1.example.net', '192.0.2.10')!;
    expect(on).toContain("-SSLServerAuthentication -DnsName 'dc1.example.net'");
    expect(on).toContain("Hostname='dc1.example.net'");
    // By address, the name is the certificate's own.
    const byAddress = accessCommands('192.0.2.20', '192.0.2.10')!.on;
    expect(byAddress).not.toContain('-DnsName');
    expect(byAddress).toContain('Hostname=$cert.DnsNameList[0].Unicode');
    // It uses a certificate that is there, and makes none.
    expect(on).not.toMatch(/New-SelfSignedCertificate/i);
    expect(on).toContain('if (-not $cert) { throw');
  });

  it('leaves no gap: nothing is given until both ends are known', () => {
    const pairs = (list: [string, string][]) => list;
    for (const [server, from] of pairs([['', '192.0.2.10'], ['dc1.example.net', ''], ['dc1.example.net', 'my-laptop'], ["dc1'; Stop-Service x; '", '192.0.2.10'], ['dc1 example', '192.0.2.10'], ['dc1.example.net', '192.0.2.10; x'], ['dc1.example.net', '192.0.2.0/24']])) {
      expect(accessCommands(server, from), `${server} from ${from}`).toBeNull();
    }
    for (const [server, from] of pairs([['dc1.example.net', '192.0.2.10'], ['192.0.2.20', '192.0.2.10'], ['DC1', '2001:db8::10']])) {
      const made = accessCommands(server, from)!;
      for (const block of [made.on, made.off]) {
        expect(block).not.toMatch(/[<>{}]\s*[A-Z_]+\s*[<>}]|\bTODO\b|\bYOUR\b|undefined|null|NaN/);
        expect(block).not.toMatch(/''\s|=\s*;|-RemoteAddress\s+-/);
      }
      expect(made.on).toContain(`-RemoteAddress ${from} `);
    }
  });

  it('takes an address written out and nothing else as this computer', () => {
    for (const a of ['192.0.2.10', '2001:db8::10', 'fe80::1']) expect(isAddress(a), a).toBe(true);
    for (const a of ['', '192.0.2', '192.0.2.256', 'host', '192.0.2.0/24', '1::2::3', 'Any', '*']) expect(isAddress(a), a).toBe(false);
  });

  it("finds this computer's address towards the server", () => {
    expect(thisComputerFor('198.51.100.20', nets)).toBe('198.51.100.7');
    expect(thisComputerFor('192.0.2.200', nets)).toBe('192.0.2.10');
    // Another network, or a name: the address the default route leaves by.
    expect(thisComputerFor('203.0.113.5', nets)).toBe('192.0.2.10');
    expect(thisComputerFor('198.51.100.200', nets)).toBe('192.0.2.10');
    expect(thisComputerFor('dc1.example.net', nets)).toBe('192.0.2.10');
    expect(thisComputerFor('192.0.2.20', { interfaces: [], gateway: null })).toBeNull();
  });
});
