/**
 * Finding things in a register that has grown.
 *
 * A register with two hundred addresses is a list nobody reads. Filtering is
 * what turns it back into an answer — and it is also the thing saved views and
 * bulk actions are built on, so it is worth getting the grammar right once.
 *
 * **The grammar is what people already type.** Bare words match the obvious
 * fields; `field:value` narrows to one; a leading `-` excludes. Every term must
 * match, because that is what a person means by typing two of them.
 *
 *     core                 anything mentioning "core"
 *     tag:pci              tagged pci
 *     vlan:14 kind:reserved   both, not either
 *     -tag:decommissioned  everything except those
 *     source:crawled       what a crawl found rather than what was typed
 *     seen:<30d            heard by a kept run in the last thirty days
 *
 * **An unknown field is a word, not an error.** Someone typing `printer:2f`
 * means to search for that text, and refusing the whole query because
 * `printer` is not a field would be the least useful possible response.
 */
import { covers, toValue, writtenAddress, type IpamAddress, type IpamCustomField } from './ipam';
import { fieldKey } from './ipamMeta';
import { matchesQuery, splitQuery, type QueryTerm } from './queryGrammar';

/** A term of the shared grammar (`queryGrammar.ts`), with this register's fields. */
export type FilterTerm = QueryTerm;

/** Fields a `name:value` term may narrow to. Anything else is treated as text. */
const FIELDS = new Set([
  'tag', 'vlan', 'kind', 'source', 'owner', 'purpose', 'hostname', 'fqdn',
  'mac', 'note', 'label', 'address', 'assignment',
  'site', 'tenant', 'device', 'seen',
]);

/** Fields matched whole rather than by substring. `site:hq` must not also
 *  match "HQ Annex", or `-site:hq` would quietly hide it. */
const EXACT = new Set(['tag', 'vlan', 'kind', 'source', 'assignment', 'site', 'tenant']);

/**
 * Splits a query into terms with the shared grammar, honouring quotes so a
 * value may contain a space.
 *
 * Given the register's custom fields, each is a field too, under the
 * name it would be typed as — `Circuit ID` is `circuit-id:`. The term records
 * the field's id rather than its name, so renaming a field does not change
 * what a saved view means halfway through.
 */
export function parseFilter(query: string, customFields: readonly IpamCustomField[] = []): FilterTerm[] {
  const custom = new Map(customFields.map((f) => [fieldKey(f.name), f]));
  return splitQuery(query, (name) => {
    if (FIELDS.has(name)) return name;
    const own = custom.get(name);
    // A choice, number or date is matched whole; free text by substring.
    return own ? `${own.type === 'text' ? 'custom~' : 'custom='}${own.id}` : null;
  });
}

/** The text a bare word searches: everything a person might remember. */
function haystack(a: IpamAddress): string {
  return [
    writtenAddress(a), a.label, a.hostname, a.fqdn, a.owner, a.purpose, a.note, a.mac,
    a.vlan, a.kind, a.assignment, a.source, ...(a.tags ?? []),
    a.site?.name, a.tenant?.name, a.deviceLabel, a.deviceInterface, ...Object.values(a.custom ?? {}),
  ]
    .filter(Boolean)
    .join(' ')
    .toLowerCase();
}

function fieldValue(a: IpamAddress, field: string): string[] {
  switch (field) {
    case 'tag':
      return a.tags ?? [];
    case 'vlan':
      return a.vlan ? [a.vlan] : [];
    case 'kind':
      return a.kind ? [a.kind] : [];
    case 'source':
      return [a.source];
    case 'assignment':
      return a.assignment ? [a.assignment] : [];
    case 'owner':
      return a.owner ? [a.owner] : [];
    case 'purpose':
      return a.purpose ? [a.purpose] : [];
    case 'hostname':
      return a.hostname ? [a.hostname] : [];
    case 'fqdn':
      return a.fqdn ? [a.fqdn] : [];
    case 'mac':
      return a.mac ? [a.mac] : [];
    case 'note':
      return a.note ? [a.note] : [];
    case 'label':
      return [a.label];
    case 'address':
      return [writtenAddress(a)];
    case 'site':
      return a.site ? [a.site.name] : [];
    case 'tenant':
      return a.tenant ? [a.tenant.name] : [];
    case 'device':
      return a.deviceLabel ? [a.deviceLabel] : [];
    default: {
      const id = field.replace(/^custom[~=]/, '');
      if (id === field) return [];
      const v = a.custom?.[id];
      return v ? [v] : [];
    }
  }
}

/**
 * When each address was last heard by a kept run, worked out from the runs
 * when asked (`ipamSightings`) and never stored on the address.
 */
export interface SeenContext {
  /** Epoch milliseconds of the newest sighting, by address. */
  lastSeen: ReadonlyMap<string, number>;
  now: number;
}

const UNIT_MS: Record<string, number> = { h: 3_600_000, d: 86_400_000, w: 7 * 86_400_000 };

/**
 * One `seen:` term. `<30d` is heard in the last thirty days; `>30d` is not
 * heard in them, which includes never heard; `never` is not heard by any
 * kept run. Hours, days and weeks. A value it cannot read matches nothing,
 * so a typo narrows to an empty table rather than hiding nothing.
 */
function seenHits(value: string, at: number | undefined, now: number): boolean {
  if (value === 'never') return at === undefined;
  const m = /^([<>])(\d+)([hdw])$/.exec(value);
  if (!m) return false;
  const since = now - Number(m[2]) * UNIT_MS[m[3]!]!;
  const recent = at !== undefined && at >= since;
  return m[1] === '<' ? recent : !recent;
}

/** Whether a query asks when addresses were seen, so the runs are worth reading. */
export function asksWhenSeen(terms: readonly FilterTerm[]): boolean {
  return terms.some((t) => t.field === 'seen');
}

/** Whether an address satisfies every term. An empty filter matches all.
 *  `tag:` and `vlan:` are exact — a register where `tag:core` also matched
 *  `core-switches` would make an exclusion untrustworthy. The free-text
 *  fields stay substring, because that is how people remember a note. */
export function matchesFilter(a: IpamAddress, terms: readonly FilterTerm[], seen?: SeenContext): boolean {
  if (terms.length === 0) return true;
  for (const term of terms) {
    if (term.field !== 'seen') continue;
    // Not read yet, or not readable: nothing is known about when anything
    // was heard, and a bulk change must not take that as "never".
    if (!seen) return false;
    if (seenHits(term.value, seen.lastSeen.get(a.address), seen.now) === term.negated) return false;
  }
  const rest = terms.filter((term) => term.field !== 'seen');
  // A pool is one row, and is found by any address in it.
  const inside = a.toValue === undefined ? [] : rest.map((term) => term.value).filter((v) => {
    const value = toValue(v);
    return value !== null && covers(a, value);
  });
  return matchesQuery(rest, {
    text: [haystack(a), ...inside].join(' '),
    values: (field) => (field === 'address' ? [...fieldValue(a, field), ...inside] : fieldValue(a, field)),
    exact: (field) => EXACT.has(field) || field.startsWith('custom='),
  });
}
