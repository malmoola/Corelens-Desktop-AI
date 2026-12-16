import type { MerakiNetwork, MerakiScope } from './ipc';

/** The most Meraki networks one diagnosis reads, as Rust allows. */
export const MAX_DIAGNOSE_NETWORKS = 25;

/**
 * What the project's Meraki section offers for the customer just chosen:
 * `ask` the first time a customer is chosen in a project with no scope
 * (Limit this project to this organisation?), `change` for a customer other
 * than the scope's, `networks` for the scope's own (its networks can be
 * ticked), `none` when nothing is chosen or the question was put aside.
 */
export function scopeOffer(
  scope: MerakiScope | null,
  organizationId: string,
  declined: ReadonlySet<string>,
): 'ask' | 'change' | 'networks' | 'none' {
  if (!organizationId) return 'none';
  if (scope?.organizationId === organizationId) return 'networks';
  if (declined.has(organizationId)) return 'none';
  return scope ? 'change' : 'ask';
}

/** The network ids a scope names; empty means all of them. */
export function scopedIds(scope: MerakiScope | null): string[] {
  return scope ? scope.networks.map((n) => n.id) : [];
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
