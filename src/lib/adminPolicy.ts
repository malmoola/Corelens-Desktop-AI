import type { AdminPolicy, AdminPolicyEntry } from './ipc';

/**
 * The administrator's policy as the backend reports it, checked for its
 * shape: anything else (the browser, an older backend, a stub that answers
 * every command alike) is no policy at all. The backend enforces the policy
 * whatever the page shows; this only lets the page say so.
 */
export function normalisePolicy(v: unknown): AdminPolicy | null {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return null;
  const o = v as Record<string, unknown>;
  if (!Array.isArray(o.entries)) return null;
  const flag = (k: string) => o[k] === true;
  const mode = o.aiMode === 'off' || o.aiMode === 'local-only' || o.aiMode === 'allowed' ? o.aiMode : null;
  const strings = (x: unknown) => (Array.isArray(x) ? x.filter((s): s is string => typeof s === 'string') : []);
  const syslog = o.auditSyslog && typeof o.auditSyslog === 'object' ? (o.auditSyslog as AdminPolicy['auditSyslog']) : null;
  return {
    aiMode: mode,
    aiProviders: Array.isArray(o.aiProviders) ? strings(o.aiProviders) : null,
    updateCheckOff: flag('updateCheckOff'),
    telnetOff: flag('telnetOff'),
    changesOff: flag('changesOff'),
    requireApprover: flag('requireApprover'),
    auditSyslog: syslog,
    sharedProjectsOff: flag('sharedProjectsOff'),
    mcpBridgeOff: flag('mcpBridgeOff'),
    entries: (o.entries as unknown[]).filter((e): e is AdminPolicyEntry => !!e && typeof e === 'object' && typeof (e as AdminPolicyEntry).key === 'string'),
    problems: strings(o.problems),
    looked: strings(o.looked),
  };
}

/** The policy's entry for `key`, when the policy sets it. */
export function managedBy(policy: AdminPolicy | null, key: string): AdminPolicyEntry | undefined {
  return policy?.entries.find((e) => e.key === key);
}

/** Whether the policy lets questions go to `provider`. */
export function providerAllowed(policy: AdminPolicy | null, provider: string): boolean {
  if (!policy) return true;
  if (policy.aiMode === 'off') return false;
  if (policy.aiMode === 'local-only' && provider !== 'ollama' && provider !== 'local') return false;
  return !policy.aiProviders || policy.aiProviders.includes(provider);
}

/**
 * Whether the assistants' bridge is held off: its own key, AI off, or a
 * provider list that allows only models on this computer (an assistant
 * using the bridge may send what it reads anywhere).
 */
export function bridgeOff(policy: AdminPolicy | null): boolean {
  if (!policy) return false;
  const onlyLocal = !!policy.aiProviders && policy.aiProviders.every((p) => p === 'ollama' || p === 'local');
  return policy.mcpBridgeOff || policy.aiMode === 'off' || onlyLocal;
}
