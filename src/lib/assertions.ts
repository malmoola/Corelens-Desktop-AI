/**
 * Assertions about collection runs: what the network should be, kept in
 * the project document under `assertions` as versioned JSON and judged in
 * Rust (`corelens-intent`, `intent_evaluate`) over a run, with no model and
 * no device. They are apart from the crawl's intent rules
 * (intentChecks.ts), which keep judging crawls here in the page.
 *
 * The shapes mirror the Rust ones exactly: an assertion is its kind with
 * typed fields, and an end of a path is `{ device }`, `{ address }`,
 * `{ prefix }` or `{ vlan }`. An assertion is always shown by
 * `renderAssertion`, a fixed sentence made from its fields, so a draft an
 * assistant offered reads as what it is, never as the assistant's words.
 */
import { t } from '../i18n';
import type { Cite, CiteAtKind, Coverage } from './ipc';

export const ASSERTIONS_VERSION = 1;

export type Endpoint = { device: string } | { address: string } | { prefix: string } | { vlan: number };
export type Via = { device: string } | { zone: string };
export type Match = 'eq' | 'ne' | 'contains' | 'present' | 'absent';
export type Compare = 'eq' | 'ne' | 'lt' | 'le' | 'gt' | 'ge';
export type Condition = { column: string; op: Match; value?: string };

export const CONSISTENCY_KINDS = ['vlan_defined_where_carried', 'trunk_ends_agree', 'native_vlan_agrees', 'no_half_duplex', 'link_ends_agree'] as const;
export const PATH_KINDS = ['reachable', 'isolated', 'only_through'] as const;
export const KINDS = [...CONSISTENCY_KINDS, 'fact', ...PATH_KINDS] as const;
export type ConsistencyKind = (typeof CONSISTENCY_KINDS)[number];
export type AssertionKind = (typeof KINDS)[number];

type Flow = { from: Endpoint; to: Endpoint; vrf?: string; protocol?: string; port?: number };
export type Check =
  | { kind: ConsistencyKind; devices?: string[] }
  | { kind: 'fact'; table: string; devices?: string[]; where?: Condition[]; count: { op: Compare; n: number } }
  | ({ kind: 'reachable' | 'isolated' } & Flow)
  | ({ kind: 'only_through'; via: Via } & Flow);
export type Assertion = Check & { id: string; name?: string };
export type AssertionSet = { version: number; assertions: Assertion[] };

/** A cite as the checks give it: the device's id and its name. */
export type IntentCite = Omit<Cite, 'runSource' | 'handle'> & { runSource: 'live' | 'import'; name: string; handle?: string };
export type IntentGap = { device: string; name: string; table: string; coverage: Coverage };
export type IntentFailure = { device: string; says: string; cites: IntentCite[] };
export type Representative = { target: string; standsFor: string; what: string; device?: string; interface?: string };
/** One assertion judged over one run, as `intent_evaluate` returns it. */
export type Evaluated = {
  id: string;
  name?: string;
  kind: string;
  run: string;
  notJudged?: IntentGap[];
  representatives?: Representative[];
  notes?: string[];
  /** Set where the result looked as if it held a secret and was not shown. */
  withheld?: boolean;
} & (
  | { verdict: 'pass'; says: string; evidence: IntentCite[] }
  | { verdict: 'fail'; failures: IntentFailure[] }
  | { verdict: 'unjudged'; reason: string; gaps: IntentGap[] }
);
export type Transition = { id: string; from: 'pass' | 'fail' | 'unjudged'; to: 'pass' | 'fail' | 'unjudged' };
export type Judged = { run: string; source: string; startedMs: number; times: string; results: Evaluated[]; against?: string; transitions?: Transition[] };
/** An assertion an assistant drafted, kept in memory until added or discarded. */
export type IntentDraft = { id: string; projectId: string; assertion: Assertion; evaluated: Evaluated; run: string; draftedBy: string; atMs: number };

export function emptySet(): AssertionSet {
  return { version: ASSERTIONS_VERSION, assertions: [] };
}

/** The document's assertions, or none; a set written by a newer build is
 *  returned as it is, for Rust to refuse with its reason. */
export function readSet(v: unknown): AssertionSet {
  if (!v || typeof v !== 'object') return emptySet();
  const o = v as { version?: unknown; assertions?: unknown };
  const version = typeof o.version === 'number' ? o.version : ASSERTIONS_VERSION;
  const assertions = Array.isArray(o.assertions) ? (o.assertions.filter((a) => a && typeof a === 'object' && typeof (a as { id?: unknown }).id === 'string' && typeof (a as { kind?: unknown }).kind === 'string') as Assertion[]) : [];
  return { version, assertions };
}

/** An id no assertion of `set` has. */
export function freshId(set: AssertionSet, now = Date.now()): string {
  let n = 0;
  let id = `a${now.toString(36)}`;
  while (set.assertions.some((a) => a.id === id)) id = `a${now.toString(36)}-${++n}`;
  return id;
}

/** `set` with `a` added under an id of its own. */
export function withAssertion(set: AssertionSet, a: Check & { name?: string }, now = Date.now()): AssertionSet {
  const named = a.name?.trim();
  const { name: _drop, ...check } = a;
  void _drop;
  const added = { ...(check as Check), id: freshId(set, now), ...(named ? { name: named } : {}) } as Assertion;
  return { version: ASSERTIONS_VERSION, assertions: [...set.assertions, added] };
}

/**
 * A draft an assistant offered, added as the engineer saw it: its typed
 * check only. The draft's id is its own, and a name it carries is the
 * assistant's words, which the draft row never shows: carried in, it would
 * label the assertion and announce its verdicts from then on.
 */
export function withDraft(set: AssertionSet, drafted: Assertion, now = Date.now()): AssertionSet {
  const { id: _id, name: _name, ...check } = drafted;
  void _id;
  void _name;
  return withAssertion(set, check as Check, now);
}

export function withoutAssertion(set: AssertionSet, id: string): AssertionSet {
  return { version: ASSERTIONS_VERSION, assertions: set.assertions.filter((a) => a.id !== id) };
}

/** An end of a path in words. */
export function endpointWords(e: Endpoint): string {
  if ('device' in e) return e.device;
  if ('address' in e) return e.address;
  if ('prefix' in e) return e.prefix;
  return t('intents.vlan', { vlan: e.vlan });
}

function viaWords(v: Via): string {
  return 'device' in v ? v.device : t('intents.zone', { zone: v.zone });
}

function on(devices: string[] | undefined): string {
  return devices && devices.length > 0 ? t('intents.onDevices', { devices: devices.join(', ') }) : t('intents.onEvery');
}

function conditionWords(c: Condition): string {
  return t(`intents.match.${c.op}`, { column: c.column, value: c.value ?? '' });
}

function flowWords(f: Flow): string {
  const parts = [t('intents.flow', { from: endpointWords(f.from), to: endpointWords(f.to) })];
  if (f.protocol) parts.push(f.port !== undefined ? t('intents.protocolPort', { protocol: f.protocol, port: f.port }) : t('intents.protocol', { protocol: f.protocol }));
  if (f.vrf) parts.push(t('intents.inVrf', { vrf: f.vrf }));
  return parts.join(' ');
}

/**
 * What an assertion says, as a fixed sentence made from its typed fields
 * only. A draft is shown this way, whatever an assistant called it.
 */
export function renderAssertion(a: Check): string {
  switch (a.kind) {
    case 'vlan_defined_where_carried':
    case 'trunk_ends_agree':
    case 'native_vlan_agrees':
    case 'no_half_duplex':
    case 'link_ends_agree':
      return t(`intents.say.${a.kind}`, { on: on(a.devices) });
    case 'fact': {
      const where = (a.where ?? []).map(conditionWords);
      return t('intents.say.fact', {
        compare: t(`intents.compare.${a.count.op}`, { n: a.count.n, count: a.count.n }),
        table: a.table,
        on: on(a.devices),
        where: where.length ? t('intents.where', { conditions: where.join(t('intents.and')) }) : '',
      }).trim();
    }
    case 'reachable':
      return t('intents.say.reachable', { flow: flowWords(a) });
    case 'isolated':
      return t('intents.say.isolated', { flow: flowWords(a) });
    case 'only_through':
      return t('intents.say.only_through', { flow: flowWords(a), via: viaWords(a.via) });
  }
}

/** A cite of the checks as the shared cite helpers read it, the device by name. */
export function asCite(c: IntentCite): Cite {
  return { run: c.run, runSource: c.runSource, device: c.name || c.device, table: c.table, command: c.command, seq: c.seq, at: c.at, atKind: c.atKind as CiteAtKind, handle: c.handle ?? '' };
}

/** Every cite a verdict rests on. */
export function citesOf(e: Evaluated): IntentCite[] {
  if (e.verdict === 'pass') return e.evidence;
  if (e.verdict === 'fail') return e.failures.flatMap((f) => f.cites);
  return [];
}

/** What an assertion is called where it is listed: its name, or its rendering; its id when the set no longer holds it. */
export function assertionLabel(set: AssertionSet, id: string): string {
  const a = set.assertions.find((x) => x.id === id);
  return a ? (a.name ?? renderAssertion(a)) : id;
}

/** The assertions that passed in the earlier run and fail now. */
export function newlyFailing(transitions: Transition[] | undefined): Transition[] {
  return (transitions ?? []).filter((tr) => tr.from === 'pass' && tr.to === 'fail');
}

/** The instruction the chat is given with the engineer's words. */
export function draftRequest(words: string): string {
  return t('intents.english.prompt', { words: words.trim() });
}
