/**
 * The commands that open a Windows server for Corelens's work and close it
 * again, written for one server and this computer.
 *
 * They are text for the server's administrator to run on the server.
 * Corelens runs none of them. Opening makes a WinRM listener for HTTPS
 * (port 5986) on a certificate the server already holds, and a firewall
 * rule for that port that lets in this computer's address alone. Closing
 * removes that listener and that rule, named the same way in both.
 */

import type { LocalNetworks } from './ipc';

/** The firewall rule's name: the same when it is made and when it is removed. */
export const RULE_NAME = 'Corelens-WinRM-HTTPS-In';
/** What the rule is called in the server's own list of rules. */
export const RULE_DISPLAY_NAME = 'Corelens: WinRM over HTTPS (TCP 5986)';
/** The listener, as WinRM selects one: made and removed by the same words. */
export const LISTENER = "@{Transport='HTTPS'; Address='*'}";

const IPV4 = /^(25[0-5]|2[0-4]\d|1?\d?\d)(\.(25[0-5]|2[0-4]\d|1?\d?\d)){3}$/;
/** Hexadecimal groups and colons, with at most one `::`. */
const IPV6 = /^(?=.*:)(?!.*::.*::)[0-9a-fA-F:]{2,39}$/;
/** A DNS name: labels of letters, digits and hyphens. */
const NAME = /^(?=.{1,253}$)[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(\.[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*$/;

/** Whether text is an address a firewall rule takes: IPv4 or IPv6, written out. */
export function isAddress(text: string): boolean {
  const a = text.trim();
  return IPV4.test(a) || IPV6.test(a);
}

const asNumber = (a: string) => a.split('.').reduce((n, part) => n * 256 + Number(part), 0);

/**
 * The address this computer reaches `server` from, as far as its own
 * interfaces say: the one on the server's subnet, or else the one the
 * default route leaves by. Null where neither is known; the person then
 * types it.
 */
export function thisComputerFor(server: string, nets: LocalNetworks): string | null {
  const usable = nets.interfaces.filter((i) => IPV4.test(i.address) && i.prefix >= 0 && i.prefix <= 32);
  const to = server.trim();
  if (IPV4.test(to)) {
    const on = usable.find((i) => {
      const size = 2 ** (32 - i.prefix);
      return Math.floor(asNumber(i.address) / size) === Math.floor(asNumber(to) / size);
    });
    if (on) return on.address;
  }
  return usable.find((i) => i.defaultRoute)?.address ?? null;
}

export type AccessCommands = { on: string; off: string };

/**
 * The two blocks for the server at `server`, reached from `from`. Null
 * while either is missing or is not a name or an address: nothing is
 * shown with a gap in it.
 */
export function accessCommands(server: string, from: string): AccessCommands | null {
  const to = server.trim();
  const here = from.trim();
  if (!isAddress(here)) return null;
  const named = !isAddress(to);
  if (named && !NAME.test(to)) return null;
  // A certificate is found by the server's name where the project has
  // one; by its purpose alone where the project has only an address.
  const find = named
    ? `Get-ChildItem Cert:\\LocalMachine\\My -SSLServerAuthentication -DnsName '${to}'`
    : 'Get-ChildItem Cert:\\LocalMachine\\My -SSLServerAuthentication';
  const host = named ? `'${to}'` : '$cert.DnsNameList[0].Unicode';
  const on = [
    `$cert = ${find} | Where-Object { $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date) } | Sort-Object NotAfter -Descending | Select-Object -First 1`,
    "if (-not $cert) { throw 'This server has no certificate for server authentication that fits. It needs one from your organisation''s certificate authority first.' }",
    `New-WSManInstance -ResourceURI winrm/config/Listener -SelectorSet ${LISTENER} -ValueSet @{Hostname=${host}; CertificateThumbprint=$cert.Thumbprint}`,
    `New-NetFirewallRule -Name '${RULE_NAME}' -DisplayName '${RULE_DISPLAY_NAME}' -Direction Inbound -Protocol TCP -LocalPort 5986 -RemoteAddress ${here} -Action Allow`,
  ].join('\n');
  const off = [
    `Remove-WSManInstance -ResourceURI winrm/config/Listener -SelectorSet ${LISTENER}`,
    `Remove-NetFirewallRule -Name '${RULE_NAME}'`,
  ].join('\n');
  return { on, off };
}
