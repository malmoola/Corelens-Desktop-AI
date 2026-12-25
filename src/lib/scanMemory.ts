/**
 * What a discovery form remembers of how a run may log in, as settings.
 *
 * The seed, the subnets and the login were kept with the project and came
 * back when the form was put on the screen again; the kinds of device the
 * run may log in to, the engine, the transport, hopping through and the
 * wait for a second factor were not, and came back as their defaults:
 * routers and firewalls unticked for a customer's network were ticked
 * again after a look at another tab. These are the same kind of thing and
 * are kept the same way. A setting is one string.
 */

/** The kinds of device ticked, as a setting: a list, so that none at all
 *  is told from nothing kept. */
export function loginKindsToSetting(kinds: readonly string[]): string {
  return JSON.stringify([...kinds]);
}

/**
 * The kinds kept, or null where nothing was (the form's own default then).
 * Only kinds the form still offers; anything else in the setting is dropped.
 */
export function loginKindsFromSetting<T extends string>(value: string | null | undefined, offered: readonly T[]): T[] | null {
  if (!value) return null;
  try {
    const kept: unknown = JSON.parse(value);
    if (!Array.isArray(kept)) return null;
    return offered.filter((k) => kept.includes(k));
  } catch {
    return null;
  }
}

/** A kept choice, if it is one of those there are. */
export function oneOf<T extends string>(value: string | null | undefined, choices: readonly T[]): T | null {
  return choices.includes(value as T) ? (value as T) : null;
}

/** The most devices one run may visit, as the form offers them. */
export const DEVICE_LIMITS = [100, 250, 500, 1000, 2000, 5000] as const;

/** The device limit a form starts with, and the one nothing kept means. */
export const DEVICE_LIMIT_DEFAULT = 500;

/** The device limit kept, if it is one the form offers; the default otherwise. */
export function deviceLimitFromSetting(value: string | null | undefined): number {
  const n = Number(value);
  return (DEVICE_LIMITS as readonly number[]).includes(n) ? n : DEVICE_LIMIT_DEFAULT;
}

/** The device limit as a setting: nothing for the default. */
export function deviceLimitToSetting(limit: number): string | null {
  return limit === DEVICE_LIMIT_DEFAULT ? null : String(limit);
}

/**
 * A jump server as the form holds it: whether it is ticked, its address and
 * port, its saved login by vault id, and the addresses reached through it.
 * Never a user name or a password: the login is the vault's.
 */
export type JumpServerChoice = { on: boolean; host: string; port: number; credentialId?: string; reach: string };

/** A jump server as a setting: nothing while nothing about it was given. */
export function jumpServerToSetting(j: JumpServerChoice): string | null {
  const host = j.host.trim();
  const reach = j.reach.trim();
  if (!j.on && !host && !j.credentialId && !reach && j.port === 22) return null;
  return JSON.stringify({ on: j.on, host, port: j.port, credentialId: j.credentialId || undefined, reach });
}

/** The jump server kept, or null where nothing readable was. Only the five
 *  fields are taken; anything else in the setting is dropped. */
export function jumpServerFromSetting(value: string | null | undefined): JumpServerChoice | null {
  if (!value) return null;
  try {
    const kept: unknown = JSON.parse(value);
    if (!kept || typeof kept !== 'object' || Array.isArray(kept)) return null;
    const k = kept as Record<string, unknown>;
    const port = typeof k.port === 'number' && Number.isInteger(k.port) && k.port >= 1 && k.port <= 65535 ? k.port : 22;
    return {
      on: k.on === true,
      host: typeof k.host === 'string' ? k.host : '',
      port,
      credentialId: typeof k.credentialId === 'string' && k.credentialId ? k.credentialId : undefined,
      reach: typeof k.reach === 'string' ? k.reach : '',
    };
  } catch {
    return null;
  }
}
