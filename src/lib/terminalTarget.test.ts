import { describe, expect, it } from 'vitest';
import { isHostName, isIpv4, isIpv6, parseTerminalPort, parseTerminalTarget } from './terminalTarget';

describe('parseTerminalTarget', () => {
  it('takes an IPv4 address, trimmed', () => {
    expect(parseTerminalTarget('  192.0.2.10 ')).toEqual({ ok: true, host: '192.0.2.10', kind: 'ipv4' });
  });

  it('takes an IPv6 address, bare or in brackets, with a zone or an IPv4 tail', () => {
    expect(parseTerminalTarget('2001:db8::1')).toEqual({ ok: true, host: '2001:db8::1', kind: 'ipv6' });
    expect(parseTerminalTarget('[2001:db8::1]')).toEqual({ ok: true, host: '2001:db8::1', kind: 'ipv6' });
    expect(parseTerminalTarget('fe80::1%eth0')).toMatchObject({ ok: true, kind: 'ipv6' });
    expect(parseTerminalTarget('::ffff:192.0.2.1')).toMatchObject({ ok: true, kind: 'ipv6' });
    expect(parseTerminalTarget('2001:db8:0:0:0:0:0:1')).toMatchObject({ ok: true, kind: 'ipv6' });
  });

  it('takes a host name', () => {
    expect(parseTerminalTarget('core-sw1.example.net')).toEqual({ ok: true, host: 'core-sw1.example.net', kind: 'name' });
    expect(parseTerminalTarget('switch7')).toMatchObject({ ok: true, kind: 'name' });
    expect(parseTerminalTarget('host.example.')).toMatchObject({ ok: true, kind: 'name' });
  });

  it('says why when there is nothing to dial', () => {
    expect(parseTerminalTarget('')).toEqual({ ok: false, problem: 'empty' });
    expect(parseTerminalTarget('   ')).toEqual({ ok: false, problem: 'empty' });
  });

  it('refuses a list of addresses, a login in the address and a URL', () => {
    expect(parseTerminalTarget('192.0.2.1 192.0.2.2')).toEqual({ ok: false, problem: 'spaces' });
    expect(parseTerminalTarget('admin@192.0.2.1')).toEqual({ ok: false, problem: 'login' });
    expect(parseTerminalTarget('ssh://192.0.2.1')).toEqual({ ok: false, problem: 'scheme' });
  });

  it('refuses what an ssh client would read as an option, and other non-addresses', () => {
    for (const bad of ['-oProxyCommand=x', 'host_name', 'a..b', '-host', 'host-', '256.1.1.1', '192.0.2', '192.0.2.01', '1.2.3.4.5', '2001:db8:::1', '[host.example]', 'host;reboot', '1:2:3:4:5:6:7:8:9']) {
      expect(parseTerminalTarget(bad), bad).toEqual({ ok: false, problem: 'invalid' });
    }
  });

  it('refuses a label longer than DNS allows', () => {
    expect(parseTerminalTarget(`${'a'.repeat(64)}.example`)).toEqual({ ok: false, problem: 'invalid' });
    expect(isHostName(`${'a'.repeat(63)}.example`)).toBe(true);
  });
});

describe('the address forms', () => {
  it('reads IPv4 strictly', () => {
    expect(isIpv4('0.0.0.0')).toBe(true);
    expect(isIpv4('255.255.255.255')).toBe(true);
    expect(isIpv4('300.1.1.1')).toBe(false);
  });
  it('reads IPv6 strictly', () => {
    expect(isIpv6('::')).toBe(true);
    expect(isIpv6('::1')).toBe(true);
    expect(isIpv6('1::2::3')).toBe(false);
    expect(isIpv6('12345::1')).toBe(false);
    expect(isIpv6('1:2:3:4:5:6:7')).toBe(false);
  });
});

describe('parseTerminalPort', () => {
  it('leaves a blank port to the protocol', () => {
    expect(parseTerminalPort('')).toEqual({ ok: true, port: undefined });
  });
  it('takes 1 to 65535 and nothing else', () => {
    expect(parseTerminalPort(' 2222 ')).toEqual({ ok: true, port: 2222 });
    expect(parseTerminalPort('65535')).toEqual({ ok: true, port: 65535 });
    for (const bad of ['0', '65536', '-1', '22a', '2.5', '999999']) expect(parseTerminalPort(bad), bad).toEqual({ ok: false, problem: 'port' });
  });
});
