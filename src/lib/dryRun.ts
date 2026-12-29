/**
 * A crawl's dry run: what a run with these settings would do, worked
 * out here, with nothing sent to the network — no ping, no DNS lookup, no port
 * check, no login.
 *
 * So it says what it can know without a packet: each seed and whether the
 * subnet limit lets it in, how big a range is before it is narrowed, which
 * saved credentials each address would be tried with and in what order, the
 * limits, and the commands a device would be asked. What only the network can
 * answer — which names resolve, which addresses in a range listen, who the
 * neighbours are — it says it does not know. Nor does it know which login a
 * device accepted on an earlier run, which a run offers first: the order it
 * lists is the one for a device met for the first time, and it says so.
 *
 * Under the collector it says what the collector would do: a range swept
 * whole for the login port, each seed's logins in the order the collector
 * offers them, its pace, and no command list, since the commands are each
 * device's catalog's and known only once the device is recognised.
 */
import { withPort, type BindingInput } from './credentialBindings';
import type { CrawlInput } from './ipc';
import { isPublicRange } from './subnetReach';
import { t } from '../i18n';

export type DrySeed =
  | { kind: 'address'; seed: string; allowed: boolean; credentials: string[]; note?: string }
  | { kind: 'range'; seed: string; addresses: number; allowed: number; credentials: string[]; swept?: true; note?: string }
  | { kind: 'hostname'; seed: string }
  | { kind: 'invalid'; seed: string; reason: string };

export interface DryRunPlan {
  seeds: DrySeed[];
  limits: string[];
  commands: string[];
  /** What a UniFi switch is asked instead, which has none of `commands`.
   *  The classic crawler's own list; absent under the collector. */
  unifiCommands?: string[];
  /** Said in place of the commands when they are not known before the run. */
  commandsNote?: string;
  /** What the logins listed per seed cannot know. */
  loginsNote: string;
  /** Worked out for the collector rather than the classic crawler. */
  collector?: true;
  snmp: string;
}

const MAX_RANGE_HOSTS = 4094;

export function ipToInt(ip: string): number | null {
  const parts = ip.split('.');
  if (parts.length !== 4) return null;
  let n = 0;
  for (const p of parts) {
    if (!/^\d{1,3}$/.test(p) || Number(p) > 255) return null;
    n = n * 256 + Number(p);
  }
  return n;
}

function intToIp(n: number): string {
  return [n >>> 24, (n >>> 16) & 255, (n >>> 8) & 255, n & 255].join('.');
}

export function parseCidr(text: string): { network: number; prefix: number } | null {
  const [addr, len] = text.split('/');
  const ip = addr ? ipToInt(addr) : null;
  const prefix = Number(len);
  if (ip === null || !/^\d{1,2}$/.test(len ?? '') || prefix > 32) return null;
  const size = 2 ** (32 - prefix);
  return { network: Math.floor(ip / size) * size, prefix };
}

export function inCidr(ip: number, c: { network: number; prefix: number }): boolean {
  const size = 2 ** (32 - c.prefix);
  return ip >= c.network && ip < c.network + size;
}

function hostsOf(c: { network: number; prefix: number }): number {
  if (c.prefix >= 31) return 2 ** (32 - c.prefix);
  return 2 ** (32 - c.prefix) - 2;
}

const HOSTNAME = /^(?=.{1,253}$)(?!-)[a-z0-9-]{1,63}(?<!-)(\.(?!-)[a-z0-9-]{1,63}(?<!-))*$/i;

/** The credentials an address would be tried with, most specific first — the
 *  same order the crawl uses in Rust — then the run's own login. Vendor
 *  bindings need a neighbour's word first, so they are listed as conditional. */
export function credentialOrder(
  address: string,
  bindings: readonly BindingInput[],
  label: (id: string) => string,
  runLogin: string,
  port = 22,
): string[] {
  const ip = ipToInt(address);
  const ranked: { rank: number; index: number; text: string }[] = [];
  bindings.forEach((b, index) => {
    const on = withPort(b.value);
    if (on.port !== null && on.port !== port) return;
    const named = on.port === null ? 0 : 1;
    if (b.scope === 'device' && on.value.toLowerCase() === address.toLowerCase()) {
      ranked.push({ rank: 1000 + named, index, text: label(b.credentialId) });
    } else if (b.scope === 'subnet' && ip !== null) {
      const c = parseCidr(on.value);
      if (c && inCidr(ip, c)) ranked.push({ rank: 100 + 2 * c.prefix + named, index, text: `${label(b.credentialId)} (${b.value})` });
    } else if (b.scope === 'vendor') {
      ranked.push({ rank: 10, index, text: `${label(b.credentialId)} (if a neighbour reports ${b.value})` });
    }
  });
  ranked.sort((a, b) => b.rank - a.rank || a.index - b.index);
  return [...ranked.map((r) => r.text), runLogin];
}

/** The logins the collector offers a seed, in its order: the saved-login
 *  rules that cover it, a device's before a narrower subnet's before a
 *  wider one's, each saved login once; then the run's own login and the
 *  run's others. A vendor rule needs a neighbour's word, which a seed has
 *  not had, so it is not offered to one. */
export function collectorLoginOrder(
  address: string,
  bindings: readonly BindingInput[],
  label: (id: string) => string,
  runLogin: string,
  more: readonly string[],
  port = 22,
): string[] {
  const ip = ipToInt(address);
  const ranked: { rank: number; index: number; id: string; text: string }[] = [];
  bindings.forEach((b, index) => {
    const on = withPort(b.value);
    if (on.port !== null && on.port !== port) return;
    const named = on.port === null ? 0 : 1;
    if (b.scope === 'device' && on.value.toLowerCase() === address.trim().toLowerCase()) {
      ranked.push({ rank: 1000 + named, index, id: b.credentialId, text: label(b.credentialId) });
    } else if (b.scope === 'subnet' && ip !== null) {
      const c = parseCidr(on.value);
      if (c && inCidr(ip, c)) ranked.push({ rank: 100 + 2 * c.prefix + named, index, id: b.credentialId, text: `${label(b.credentialId)} (${b.value.trim()})` });
    }
  });
  ranked.sort((a, b) => b.rank - a.rank || a.index - b.index);
  const seen = new Set<string>();
  const out: string[] = [];
  for (const r of ranked) {
    if (seen.has(r.id)) continue;
    seen.add(r.id);
    out.push(r.text);
  }
  for (const login of [runLogin, ...more]) if (!out.includes(login)) out.push(login);
  return out;
}

export function dryRun(
  input: Pick<CrawlInput, 'seed' | 'subnets' | 'followAnywhere' | 'maxHops' | 'maxDevices' | 'port' | 'details' | 'reverseDns' | 'concurrency' | 'perHostTimeoutSecs' | 'retries' | 'secondFactor'> & {
    bindings?: BindingInput[];
    snmpCount?: number;
    transport?: CrawlInput['transport'];
    /** Which engine would run it; the classic crawler unless said. */
    engine?: 'collector' | 'classic';
    /** The collector's logins after the run's own: the project's other
     *  saved ones, then the second login typed, by how each is called. */
    moreLogins?: string[];
    /** The collector hops through the device that found the next. */
    hopThrough?: boolean;
    /** The vault is locked and the login typed: how many logins the project
     *  keeps the run would leave out. They are not among those given here. */
    keptLeftOut?: number;
    /** The vault is locked and a login chosen for the run is in it. */
    vaultWaits?: boolean;
    /** The collector has one saved SNMP login for a device that refuses SSH. */
    snmpSaved?: boolean;
  },
  label: (id: string) => string,
  runLogin: string,
): DryRunPlan {
  const subnets = input.subnets.map(parseCidr).filter((c): c is NonNullable<typeof c> => c !== null);
  const allowed = (ip: number) => subnets.length === 0 || subnets.some((c) => inCidr(ip, c));
  const bindings = input.bindings ?? [];
  const collector = input.engine === 'collector';
  const more = input.moreLogins ?? [];
  // The port the logins are offered on first, telnet's own where only that
  // is tried: a login kept for the box on another port is not one of them.
  const port = input.transport === 'telnet' && input.port === 22 ? 23 : input.port;
  // A public range among the limits is permission to log in to neighbours
  // there, and even then not to the provider's router a default route
  // names: said in so many words, since the list otherwise reads as a
  // boundary like any other.
  // What only answered a scan of such a range is another matter: the
  // collector lists it and logs in to nothing there, the classic crawler
  // logs in to whatever answers its scan.
  const open = input.subnets.filter(isPublicRange);
  const publicRanges = open.length
    ? [
        t('dryRun.publicRanges', { count: open.length, ranges: open.join(', ') }),
        t(collector ? 'dryRun.collectorPublicScan' : 'dryRun.classicPublicScan', { count: open.length, ranges: open.join(', ') }),
      ]
    : [];
  const loginsNote = [
    ...(input.vaultWaits ? [t('dryRun.vaultWaits')] : []),
    ...(input.keptLeftOut ? [t('dryRun.keptLeftOut', { count: input.keptLeftOut })] : []),
    t('dryRun.rememberedLogin'),
  ].join(' ');
  const seeds: DrySeed[] = [];
  for (const raw of input.seed.split(/[\s,;]+/)) {
    const seed = raw.trim();
    if (!seed) continue;
    if (seed.includes('/')) {
      const c = parseCidr(seed);
      if (!c) {
        seeds.push({ kind: 'invalid', seed, reason: collector ? t('dryRun.collectorRangeInvalid') : 'not a range like 192.0.2.0/24' });
      } else if (hostsOf(c) > MAX_RANGE_HOSTS) {
        // The classic crawler skips it; the collector refuses the run.
        seeds.push({ kind: 'invalid', seed, reason: collector ? t('dryRun.collectorRangeTooLarge') : 'larger than a /20; sweep it first' });
      } else if (collector) {
        // A range is named, so the collector sweeps all of it whatever the
        // subnet limit says. What answers is offered the logins of the
        // subnet rules that cover the whole range; a device rule or a
        // narrower subnet rule inside it applies to some addresses only,
        // which is said rather than listed as if it held for all.
        const covering = bindings.filter((b) => {
          const r = b.scope === 'subnet' ? parseCidr(withPort(b.value).value) : null;
          return r !== null && r.prefix <= c.prefix && inCidr(c.network, r);
        });
        const partly = bindings.some((b) => {
          if (b.scope === 'device') {
            const ip = ipToInt(withPort(b.value).value);
            return ip !== null && inCidr(ip, c);
          }
          const r = b.scope === 'subnet' ? parseCidr(withPort(b.value).value) : null;
          return r !== null && r.prefix > c.prefix && inCidr(r.network, c);
        });
        const credentials = collectorLoginOrder(intToIp(c.network), covering, label, runLogin, more, port);
        seeds.push({
          kind: 'range', seed, addresses: hostsOf(c), allowed: hostsOf(c), swept: true, credentials,
          ...(partly ? { note: t('dryRun.collectorRangeOwnLogins', { logins: credentials.join(', then ') }) } : {}),
        });
      } else {
        const first = c.prefix >= 31 ? c.network : c.network + 1;
        let inside = 0;
        for (let i = 0; i < hostsOf(c); i++) if (allowed(first + i)) inside++;
        const sample = `${[first >>> 24, (first >>> 16) & 255, (first >>> 8) & 255, first & 255].join('.')}`;
        seeds.push({ kind: 'range', seed, addresses: hostsOf(c), allowed: inside, credentials: credentialOrder(sample, bindings.filter((b) => b.scope !== 'device'), label, runLogin, port) });
      }
    } else if (ipToInt(seed) !== null) {
      // A typed seed is always dialled; `allowed` now says only
      // whether it sits inside the limit, so the panel can point out a seed
      // that is outside one without claiming it will be skipped.
      const inside = allowed(ipToInt(seed)!);
      seeds.push({
        kind: 'address', seed, allowed: inside,
        credentials: collector ? collectorLoginOrder(seed, bindings, label, runLogin, more, port) : credentialOrder(seed, bindings, label, runLogin, port),
        // The collector judges each neighbour against the limit, not the
        // device that named it, so a seed outside the limit still leads to
        // its neighbours inside it.
        ...(collector && !inside ? { note: t('dryRun.collectorOutsideSeed') } : {}),
      });
    } else if (HOSTNAME.test(seed) && /[a-z]/i.test(seed)) {
      seeds.push({ kind: 'hostname', seed });
    } else {
      seeds.push({ kind: 'invalid', seed, reason: 'not an address, a range or a hostname' });
    }
  }

  if (collector) {
    const atOnce = input.concurrency ?? 4;
    const secs = Math.min(1800, Math.max(30, input.perHostTimeoutSecs ?? 300));
    const retries = Math.min(3, input.retries ?? 0);
    const subnetList = input.subnets.join(', ');
    // Telnet goes to the port named, unless it is SSH's own.
    const telnet = input.port === 22 ? 23 : input.port;
    const limits = [
      t('dryRun.collectorReach', { hops: t('plural.hop', { count: input.maxHops }), devices: t('plural.device', { count: input.maxDevices }) }),
      input.subnets.length
        ? t(input.followAnywhere ? 'dryRun.collectorInsideAnywhere' : 'dryRun.collectorInside', { subnets: subnetList })
        : t(input.followAnywhere ? 'dryRun.collectorNoLimit' : 'dryRun.targetsOnly'),
      ...publicRanges,
      t('dryRun.collectorAtOnce', { count: atOnce }),
      ...(input.secondFactor ? [t('dryRun.collectorPush')] : []),
      t('dryRun.collectorGiveUp', { minutes: Math.round(secs / 60), count: retries }),
      input.transport === 'telnet'
        ? t('dryRun.collectorTelnet', { port: telnet })
        : input.transport === 'sshThenTelnet' && telnet !== input.port
          ? t('dryRun.collectorSshThenTelnet', { port: input.port, telnet })
          : t('dryRun.collectorSsh', { port: input.port }),
      ...(input.hopThrough && input.maxHops > 0 ? [t('dryRun.collectorHop')] : []),
      t('dryRun.collectorRemembered'),
    ];
    const snmp = t(input.snmpSaved ? 'dryRun.collectorSnmp' : 'dryRun.collectorNoSnmp');
    return { seeds, limits, commands: [], commandsNote: t('dryRun.collectorCommands'), loginsNote, snmp, collector: true };
  }

  const limits = [
    `Up to ${t('plural.hop', { count: input.maxHops })} from a seed and ${t('plural.device', { count: input.maxDevices })}`,
    input.subnets.length
      ? input.followAnywhere
        ? `Inside ${input.subnets.join(', ')}, and any neighbour of a ticked kind on a private address beyond them — Discover everything is on`
        : `Only inside ${input.subnets.join(', ')} — a neighbour outside is drawn from what its neighbour said and never logged in to`
      : t(input.followAnywhere ? 'dryRun.classicNoLimit' : 'dryRun.targetsOnly'),
    ...publicRanges,
    `${input.concurrency ?? 4} at once${input.secondFactor ? ', logging in one at a time for the push factor' : ''}`,
    t('dryRun.classicGiveUp', { minutes: Math.round((input.perHostTimeoutSecs ?? 300) / 60), count: input.retries ?? 1 }),
    `${input.transport === 'telnet' ? 'Telnet' : input.transport === 'sshThenTelnet' ? 'SSH, then telnet' : 'SSH'} on port ${input.port}`,
  ];

  const d = input.details ?? { routes: true, spanningTree: true, vlans: true };
  const commands = [
    'show cdp neighbors detail',
    'show lldp neighbors detail',
    'show ip interface brief',
    'show version',
    'show ip arp',
    'show mac address-table',
    'show etherchannel summary',
    'show ip route 0.0.0.0',
    'show switch, show stackwise-virtual, show switch virtual',
    ...(d.routes ? ['show ip route', 'show ipv6 route'] : []),
    ...(d.spanningTree ? ['show spanning-tree'] : []),
    ...(d.vlans ? ['show vlan brief', 'show interfaces trunk', 'show interfaces status'] : []),
  ];

  // A UniFi switch answers none of those. It is recognised by the first of
  // these and asked the rest; its ports and VLANs are one more command, sent
  // with the VLANs as on every other family. The crawler's own constants,
  // which a test holds this list to.
  const unifiCommands = [
    'mca-cli-op info',
    'mca-dump',
    'swctrl lldp show',
    'swctrl mac show',
    ...(d.vlans ? ['grep -e ^switch.port. -e ^switch.vlan. /tmp/system.cfg'] : []),
  ];

  const snmp = input.snmpCount
    ? t('dryRun.classicSnmp', { count: input.snmpCount })
    : 'No SNMP: a device that refuses SSH is reported as failed';

  return { seeds, limits, commands, unifiCommands, loginsNote, snmp };
}
