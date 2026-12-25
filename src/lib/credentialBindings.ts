/**
 * Which saved credential to try on which device.
 *
 * Two places say it: a device's own **Saved credentials** in the inspector, and
 * the project's rules by subnet or vendor in the crawl panel. Both are ids into
 * the vault — never a secret — and both go to the crawl as one list; Rust opens
 * the vault and tries the most specific match first.
 */
import { knownDevices } from './deviceNames';
import { ownPort } from './devicePort';
import { allNodes } from './pages';
import type { ProjectDocument } from '../state/store';
import type { DeviceNodeData } from '../types/domain';

export type BindingScope = 'device' | 'subnet' | 'vendor';

export interface CredentialRule {
  id: string;
  scope: 'subnet' | 'vendor';
  value: string;
  credentialId: string;
}

export interface BindingInput {
  scope: BindingScope;
  value: string;
  credentialId: string;
}

/** A binding's value and the port it ends in, where it names one:
 *  `192.0.2.10:2222`, `192.0.2.0/24:2222`. An IPv6 address without brackets
 *  has none. Read the same way in Rust (`bindings::with_port`). */
export function withPort(value: string): { value: string; port: number | null } {
  const v = value.trim();
  const m = /^\[(.+)\]:(\d{1,5})$/.exec(v) ?? /^([^:]+):(\d{1,5})$/.exec(v);
  const port = m ? Number(m[2]) : 0;
  return m?.[1] && port > 0 && port < 65536 ? { value: m[1], port } : { value: v, port: null };
}

/** `address` on `port`, as a binding's value. */
const onPort = (address: string, port: number) => (address.includes(':') ? `[${address}]:${port}` : `${address}:${port}`);

const CIDR = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})\/(\d{1,2})$/;

/** What is wrong with a rule's value, or null. */
export function ruleProblem(rule: Pick<CredentialRule, 'scope' | 'value'>): string | null {
  const v = rule.value.trim();
  if (!v) return rule.scope === 'subnet' ? 'Give a subnet, like 192.0.2.0/24.' : 'Give a vendor or platform word, like FortiSwitch.';
  if (rule.scope === 'subnet') {
    // Limited to one SSH port by writing it after the subnet.
    const m = CIDR.exec(withPort(v).value);
    if (!m || m.slice(1, 5).some((o) => Number(o) > 255) || Number(m[5]) > 32) return `${v} is not a subnet like 192.0.2.0/24.`;
  }
  return null;
}

/** Every binding a crawl should know about: each device's own saved
 *  credentials (by its addresses and name), then the project's rules.
 *
 *  Where devices drawn on one address keep different ports, a device's login
 *  is for the box on its own port alone: the other box is another device,
 *  and a login it refuses is a failed login in its log. An SNMP login has no
 *  such port and goes by the address. */
export function bindingsFor(doc: ProjectDocument): BindingInput[] {
  const out: BindingInput[] = [];
  const seen = new Set<string>();
  const add = (b: BindingInput) => {
    const key = `${b.scope}|${b.value.toLowerCase()}|${b.credentialId}`;
    if (seen.has(key) || !b.value.trim()) return;
    seen.add(key);
    out.push(b);
  };
  const nodes = allNodes(doc).filter((n) => n.type === 'device');
  // A device drawn on several pages is one box, on the port any of its
  // drawings keeps: a run writes the port on the one it was applied to.
  const portsOf = new Map<string, { ssh: number | null; telnet: number | null }>();
  const portsAt = new Map<string, Set<number>>();
  for (const { drawings } of knownDevices(doc)) {
    const drawn = drawings.map((d) => d.node.data as DeviceNodeData);
    const kept = (over: 'ssh' | 'telnet') => drawn.map((d) => ownPort(d, over)).find((p) => p !== undefined) ?? null;
    const ports = { ssh: kept('ssh'), telnet: kept('telnet') };
    for (const d of drawings) portsOf.set(d.node.id, ports);
    for (const a of drawn.flatMap((d) => d.addresses ?? [])) {
      const at = a.address.trim().toLowerCase();
      if (at) portsAt.set(at, (portsAt.get(at) ?? new Set()).add(ports.ssh ?? 22));
    }
  }
  /** Where the device of one drawing is logged in to at one of its addresses. */
  const places = (nodeId: string, address: string): string[] => {
    if ((portsAt.get(address.trim().toLowerCase())?.size ?? 0) < 2) return [address];
    const { ssh = null, telnet = null } = portsOf.get(nodeId) ?? {};
    return [ssh ?? 22, telnet ?? (ssh ? null : 23)].filter((p) => p !== null).map((p) => onPort(address.trim(), p));
  };
  for (const n of nodes) {
    const d = n.data as DeviceNodeData;
    for (const a of d.addresses ?? []) {
      if (!a.address) continue;
      if (d.sshCredentialId) for (const value of places(n.id, a.address)) add({ scope: 'device', value, credentialId: d.sshCredentialId });
    }
    if (d.sshCredentialId && d.hostname) add({ scope: 'device', value: d.hostname, credentialId: d.sshCredentialId });
    if (!d.snmpCredentialId) continue;
    for (const a of d.addresses ?? []) if (a.address) add({ scope: 'device', value: a.address, credentialId: d.snmpCredentialId });
    if (d.hostname) add({ scope: 'device', value: d.hostname, credentialId: d.snmpCredentialId });
  }
  for (const r of doc.credentialRules ?? []) {
    if (ruleProblem(r) || !r.credentialId) continue;
    add({ scope: r.scope, value: r.value.trim(), credentialId: r.credentialId });
  }
  return out;
}
