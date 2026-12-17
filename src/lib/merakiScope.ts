import type { MerakiNetwork, MerakiScope, MerakiScopeChoice, MerakiScopeOrganization } from './ipc';

/** The most Meraki networks one diagnosis reads, as Rust allows. */
export const MAX_DIAGNOSE_NETWORKS = 25;

/** A scope as the page keeps it: one without its organisations is none. */
export function scopeOrNone(scope: MerakiScope | null | undefined): MerakiScope | null {
  return scope && Array.isArray(scope.organizations) ? scope : null;
}

/** The organisation of a scope with this id, if the project has it. */
export function scopeOrganization(scope: MerakiScope | null, organizationId: string): MerakiScopeOrganization | null {
  return scope?.organizations?.find((o) => o.organizationId === organizationId) ?? null;
}

/** The network ids ticked for one organisation of a scope; empty means all of them. */
export function scopedIds(scope: MerakiScope | null, organizationId: string): string[] {
  return scopeOrganization(scope, organizationId)?.networks.map((n) => n.id) ?? [];
}

/** A scope as the page sends it back to Rust. */
export function choicesOf(scope: MerakiScope | null): MerakiScopeChoice[] {
  return (scope?.organizations ?? []).map((o) => ({ organizationId: o.organizationId, networkIds: o.networks.map((n) => n.id) }));
}

/** The scope with one organisation's networks ticked anew (added when it is not in yet). */
export function withNetworks(scope: MerakiScope | null, organizationId: string, networkIds: readonly string[]): MerakiScopeChoice[] {
  const choices = choicesOf(scope);
  const at = choices.findIndex((c) => c.organizationId === organizationId);
  const next = { organizationId, networkIds: [...networkIds] };
  if (at < 0) return [...choices, next];
  return choices.map((c, i) => (i === at ? next : c));
}

/** The scope without one organisation. */
export function withoutOrganization(scope: MerakiScope | null, organizationId: string): MerakiScopeChoice[] {
  return choicesOf(scope).filter((c) => c.organizationId !== organizationId);
}

/** The organisations' names, for a sentence. */
export function scopeNames(scope: MerakiScope | null): string {
  return (scope?.organizations ?? []).map((o) => o.organizationName).join(', ');
}

/** A tick list with one id turned on or off, in a stable order. */
export function toggled(list: readonly string[], id: string): string[] {
  return list.includes(id) ? list.filter((x) => x !== id) : [...list, id];
}

/**
 * The Meraki networks a diagnosis would run on: those ticked that are still
 * in the scope's list, in the list's order, and whether that many may run.
 */
export function merakiRunChoice(ticked: readonly string[], available: readonly MerakiNetwork[]): { ids: string[]; canRun: boolean; tooMany: boolean } {
  const ids = available.filter((n) => ticked.includes(n.id)).map((n) => n.id);
  const tooMany = ids.length > MAX_DIAGNOSE_NETWORKS;
  return { ids, canRun: ids.length > 0 && !tooMany, tooMany };
}
