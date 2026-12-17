/**
 * How hard a discovery run pushes the devices it logs in to: how many at
 * once, how long each may take, how often a silent port, a login or a
 * command that timed out is tried again, the least gaps between logins to
 * one device and through one jump host, and the pause between commands.
 *
 * Kept with the project, like the rest of the scan's settings, as one JSON
 * setting of numbers. `paceFromSetting` rebuilds it field by field, each
 * held to what the form offers, so a stored value from an older version or
 * one edited by hand can never ask for more than the form could.
 */
export interface RunPace {
  /** Devices worked on at the same time. */
  concurrency: number;
  /** How long one device may take, in seconds. */
  perHostTimeoutSecs: number;
  /** More dials of a login port that did not answer. */
  retries: number;
  /** More tries of a login or a command that timed out. */
  sessionRetries: number;
  /** The least seconds between two logins to one device. */
  loginGapSecs: number;
  /** The least seconds between two sessions through one jump host. */
  jumpGapSecs: number;
  /** The pause between a device's commands, in milliseconds. */
  commandPauseMs: number;
}

/** What a run did before any of this was settable. */
export const DEFAULT_PACE: RunPace = {
  concurrency: 4,
  perHostTimeoutSecs: 300,
  retries: 1,
  sessionRetries: 0,
  loginGapSecs: 0,
  jumpGapSecs: 0,
  commandPauseMs: 0,
};

/** The choices each control offers. */
export const PACE_CHOICES = {
  concurrency: [1, 2, 4, 8, 16, 32],
  perHostTimeoutSecs: [60, 120, 300, 600],
  retries: [0, 1, 2, 3],
  sessionRetries: [0, 1, 2, 3],
  loginGapSecs: [0, 1, 2, 5, 10, 30, 60],
  jumpGapSecs: [0, 1, 2, 5, 10, 30, 60],
  commandPauseMs: [0, 250, 500, 1000, 2000, 5000],
} as const satisfies Record<keyof RunPace, readonly number[]>;

const LIMITS: Record<keyof RunPace, [number, number]> = {
  concurrency: [1, 32],
  perHostTimeoutSecs: [30, 1800],
  retries: [0, 3],
  sessionRetries: [0, 3],
  loginGapSecs: [0, 60],
  jumpGapSecs: [0, 60],
  commandPauseMs: [0, 5000],
};

/** The stored setting as a pace; anything missing or out of reach is the default's. */
export function paceFromSetting(text: string | null | undefined): RunPace {
  let raw: Record<string, unknown> = {};
  try {
    const parsed: unknown = text ? JSON.parse(text) : {};
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) raw = parsed as Record<string, unknown>;
  } catch {
    raw = {};
  }
  const out = { ...DEFAULT_PACE };
  for (const key of Object.keys(DEFAULT_PACE) as (keyof RunPace)[]) {
    const v = raw[key];
    const [lo, hi] = LIMITS[key];
    if (typeof v === 'number' && Number.isFinite(v)) out[key] = Math.min(hi, Math.max(lo, Math.round(v)));
  }
  return out;
}

/** The setting to store: `null` (nothing kept) when it is the default. */
export function paceToSetting(pace: RunPace): string | null {
  const same = (Object.keys(DEFAULT_PACE) as (keyof RunPace)[]).every((k) => pace[k] === DEFAULT_PACE[k]);
  if (same) return null;
  const out: Partial<RunPace> = {};
  for (const key of Object.keys(DEFAULT_PACE) as (keyof RunPace)[]) out[key] = pace[key];
  return JSON.stringify(out);
}

/** What the collector is sent of the four that only it keeps: the ones at
 *  their default are left out, so a run asks for nothing it did not before. */
export function collectorPace(pace: RunPace): {
  sessionRetries?: number;
  loginGapSecs?: number;
  jumpGapSecs?: number;
  commandPauseMs?: number;
} {
  return {
    ...(pace.sessionRetries ? { sessionRetries: pace.sessionRetries } : {}),
    ...(pace.loginGapSecs ? { loginGapSecs: pace.loginGapSecs } : {}),
    ...(pace.jumpGapSecs ? { jumpGapSecs: pace.jumpGapSecs } : {}),
    ...(pace.commandPauseMs ? { commandPauseMs: pace.commandPauseMs } : {}),
  };
}
