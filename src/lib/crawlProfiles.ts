/**
 * Crawl profiles: a run's settings saved under a name and used again —
 * "Branch sites", "Data centre core", "Lab" — each with its seeds, limits,
 * which tables to read, and which saved credentials to use.
 *
 * Remembers the last run; this names several. Kept with the project,
 * because seeds and subnets belong to an estate. **Never a secret**: SSH and
 * SNMP credentials are vault ids, and a typed SNMP row keeps only its version,
 * user and algorithms, exactly stores it. `readProfile` rebuilds a
 * profile field by field from what was stored, so nothing else — a password a
 * future change let slip in — survives being read back.
 *
 * A profile holds everything the remembered scan holds, so loading one
 * leaves nothing of the form as the last run happened to set it. The fields
 * added for that are optional: a profile saved before them has none, and
 * loading it leaves those controls as they are.
 */
export interface CrawlProfile {
  id: string;
  name: string;
  seed: string;
  subnets: string[];
  maxHops: number;
  preference: 'loopback' | 'management' | 'first';
  port: number;
  transport: 'ssh' | 'telnet' | 'sshThenTelnet';
  credentialId: string | null;
  /** The SNMP rows' shape, without secrets (see `snmpRowsShape`). */
  snmp: string | null;
  details: {
    routes: boolean;
    spanningTree: boolean;
    vlans: boolean;
    /** Both default to off when a profile predates them, which is what
     *  an older saved profile should mean — not "ask for everything new". */
    vrfs: boolean;
    overlay: boolean;
  };
  reverseDns: boolean;
  concurrency: number;
  perHostTimeoutSecs: number;
  retries: number;
  secondFactor: boolean;
  /** Reach each device by hopping through the one that found it. */
  hopThrough: boolean;
  /** Discover everything: follow neighbours beyond the listed subnets. */
  followAnywhere: boolean;
  // From here on: absent in a profile saved before the field existed, and
  // then the form's control is left as it is.
  /** The subnets whose Scan box is ticked. */
  sweep?: string[];
  /** The kinds of device the run may log in to. */
  loginKinds?: string[];
  /** The discovery engine. */
  engine?: 'collector' | 'classic';
  /** No device is connected to a second time with the older SSH algorithms. */
  forbidOlderSsh?: boolean;
  /** The collector's retries of a login or command that timed out. */
  sessionRetries?: number;
  /** The least seconds between two logins to one device. */
  loginGapSecs?: number;
  /** The least seconds between two sessions through one jump host. */
  jumpGapSecs?: number;
  /** The pause between a device's commands, in milliseconds. */
  commandPauseMs?: number;
}

const str = (v: unknown, fallback = '') => (typeof v === 'string' ? v : fallback);
const num = (v: unknown, fallback: number, lo: number, hi: number) =>
  typeof v === 'number' && Number.isFinite(v) ? Math.min(hi, Math.max(lo, Math.round(v))) : fallback;
const bool = (v: unknown, fallback: boolean) => (typeof v === 'boolean' ? v : fallback);
const strings = (v: unknown) => (Array.isArray(v) ? v.filter((s): s is string => typeof s === 'string') : undefined);
/** A number held to its limits, or nothing where none was stored. */
const optNum = (v: unknown, lo: number, hi: number) =>
  typeof v === 'number' && Number.isFinite(v) ? Math.min(hi, Math.max(lo, Math.round(v))) : undefined;

/** The fields a profile may lack, each only where it was stored: a missing
 *  one is left out, never filled with a default. */
function optional(r: Record<string, unknown>): Partial<CrawlProfile> {
  const out: Partial<CrawlProfile> = {};
  const sweep = strings(r.sweep);
  if (sweep) out.sweep = sweep;
  const loginKinds = strings(r.loginKinds);
  if (loginKinds) out.loginKinds = loginKinds;
  if (r.engine === 'collector' || r.engine === 'classic') out.engine = r.engine;
  if (typeof r.forbidOlderSsh === 'boolean') out.forbidOlderSsh = r.forbidOlderSsh;
  // Held to what the form offers, as the remembered pace is.
  const pace: ['sessionRetries' | 'loginGapSecs' | 'jumpGapSecs' | 'commandPauseMs', number][] = [
    ['sessionRetries', 3], ['loginGapSecs', 60], ['jumpGapSecs', 60], ['commandPauseMs', 5000],
  ];
  for (const [key, hi] of pace) {
    const n = optNum(r[key], 0, hi);
    if (n !== undefined) out[key] = n;
  }
  return out;
}

/** A stored profile, rebuilt from known fields only. `null` if it has no id or name. */
export function readProfile(raw: unknown): CrawlProfile | null {
  const r = (raw ?? {}) as Record<string, unknown>;
  const id = str(r.id);
  const name = str(r.name).trim();
  if (!id || !name) return null;
  const d = (r.details ?? {}) as Record<string, unknown>;
  const snmp = typeof r.snmp === 'string' ? stripSnmpSecrets(r.snmp) : null;
  return {
    id,
    name,
    seed: str(r.seed),
    subnets: Array.isArray(r.subnets) ? r.subnets.filter((s): s is string => typeof s === 'string') : [],
    maxHops: num(r.maxHops, 4, 0, 32),
    preference: r.preference === 'management' || r.preference === 'first' ? r.preference : 'loopback',
    port: num(r.port, 22, 1, 65535),
    transport: r.transport === 'telnet' || r.transport === 'sshThenTelnet' ? r.transport : 'ssh',
    credentialId: typeof r.credentialId === 'string' && r.credentialId ? r.credentialId : null,
    snmp,
    details: {
      routes: bool(d.routes, true),
      spanningTree: bool(d.spanningTree, true),
      vlans: bool(d.vlans, true),
      vrfs: bool(d.vrfs, false),
      overlay: bool(d.overlay, false),
    },
    reverseDns: bool(r.reverseDns, true),
    concurrency: num(r.concurrency, 4, 1, 32),
    perHostTimeoutSecs: num(r.perHostTimeoutSecs, 300, 30, 1800),
    retries: num(r.retries, 1, 0, 3),
    secondFactor: bool(r.secondFactor, false),
    hopThrough: bool(r.hopThrough, false),
    followAnywhere: bool(r.followAnywhere, false),
    ...optional(r),
  };
}

/** Keeps only the non-secret fields of each stored SNMP row. */
function stripSnmpSecrets(text: string): string | null {
  try {
    const rows = JSON.parse(text) as unknown;
    if (!Array.isArray(rows)) return null;
    return JSON.stringify(
      rows.map((raw) => {
        const r = (raw ?? {}) as Record<string, unknown>;
        return {
          version: r.version === 'v3' ? 'v3' : 'v2c',
          user: str(r.user),
          auth: str(r.auth, 'sha'),
          priv: str(r.priv, 'aes 256'),
          credentialId: typeof r.credentialId === 'string' ? r.credentialId : null,
        };
      }),
    );
  } catch {
    return null;
  }
}

/** Adds a profile, or replaces the one with the same name (case-insensitive). */
export function withProfile(list: readonly CrawlProfile[], profile: CrawlProfile): CrawlProfile[] {
  const at = list.findIndex((p) => p.name.toLowerCase() === profile.name.toLowerCase());
  if (at < 0) return [...list, profile];
  const next = [...list];
  next[at] = { ...profile, id: list[at]!.id };
  return next;
}
