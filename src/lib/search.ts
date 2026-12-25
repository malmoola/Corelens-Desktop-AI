/**
 * One search over everything in a project: devices on every
 * page and what is known about them — addresses, MACs, hostnames, serials,
 * ports, VLANs, subnets — and probes, notes and shapes, for the command palette.
 *
 * Matching is fuzzy the way a palette should be: every typed character in
 * order, words and starts of words counting most, so `csw1` finds `CORE-SW1`
 * and `10.2` finds `192.0.2.10`. Exact and prefix matches rank first; an
 * address or MAC is matched with its punctuation ignored, so `5e0053` finds
 * `00:00:5e:00:53:01`.
 */
import type { ProjectDocument } from '../state/store';
import type { DeviceNodeData, NoteNodeData } from '../types/domain';
import { deviceSerials } from './findNodes';
import { matchesQuery, plainText, splitQuery } from './queryGrammar';

export type SearchKind = 'device' | 'address' | 'mac' | 'hostname' | 'serial' | 'port' | 'vlan' | 'subnet' | 'probe' | 'note' | 'shape';

export interface SearchItem {
  kind: SearchKind;
  /** What is shown and matched. */
  text: string;
  /** Where it is, shown beside it. */
  detail: string;
  /** The object to go to, and the page it is on. */
  nodeId?: string;
  pageId?: string;
  /** For a shape: its device type. */
  shape?: string;
  /** What a device is found by besides its name: what `detail` says of it
   *  that is no entry of its own. */
  also?: readonly string[];
  /** For a device: its type and tags, for `type:` and `tag:`. */
  type?: string;
  tags?: readonly string[];
}

/** The fields the palette's search understands, in the shared grammar. */
const SEARCH_FIELDS: Record<string, string> = { kind: 'kind', type: 'type', tag: 'tag', is: 'kind' };

/** What a text scores that is the query itself. */
const EXACT = 1000;
/** The least a text scores that holds the query, punctuation aside. */
const HOLDS_MIN = 400;
/** What the letters of a query can score at most, found in order but not
 *  together: under every text that holds the query itself. */
const SCATTERED_MAX = 390;

/** Scores `text` against `query`: higher is better, `null` for no match.
 *  Each way of matching has a band of its own, whatever the lengths: the
 *  text itself (1000), one that starts with the query (610 to 800), one that
 *  holds it (505 to 600), one that holds it but for the punctuation (400 to
 *  500), and one that has only its letters in order (up to 390). */
export function fuzzyScore(query: string, text: string): number | null {
  const q = query.trim().toLowerCase();
  const t = text.toLowerCase();
  if (!q) return 0;
  if (t === q) return EXACT;
  if (t.startsWith(q)) return Math.max(610, 800 - t.length);
  const at = t.indexOf(q);
  if (at >= 0) return Math.max(505, 600 - at - t.length / 10);
  // Punctuation-blind, for addresses and MACs.
  const bare = (s: string) => s.replace(/[\s.:\-_/]/g, '');
  if (bare(q).length >= 3 && bare(t).includes(bare(q))) return Math.max(HOLDS_MIN, 500 - t.length / 10);
  // Every character, in order.
  let score = 0;
  let most = 0;
  let from = 0;
  let run = 0;
  // A space typed between words matches anything, so `br rtr` finds `BRANCH-RTR`.
  for (const [n, ch] of [...q.replace(/\s+/g, '')].entries()) {
    const i = t.indexOf(ch, from);
    if (i < 0) return null;
    const startOfWord = i === 0 || /[\s.\-_/:]/.test(t[i - 1]!);
    run = i === from ? run + 1 : 0;
    score += 10 + (startOfWord ? 15 : 0) + run * 5 - Math.min(i - from, 10);
    most += 25 + (n + 1) * 5;
    from = i + 1;
  }
  // Against the best the query could do. Left as a sum, a long query's
  // letters found in one run but for the last few came to more than the
  // query found whole, and a name that differs from the one typed was
  // listed above the one typed.
  return Math.max(1, Math.min(1, (score - t.length / 5) / most) * SCATTERED_MAX);
}

/** What a device scores by its model or its role: found by them, it comes
 *  after those whose own words hold what was typed. */
const ALSO = 400;

/** What an item scores: by its text, or, for a device, by its model or its
 *  role where they hold what was typed. The letters alone, scattered over a
 *  model, say nothing. */
function scoreOf(words: string, item: SearchItem): number | null {
  const own = fuzzyScore(words, item.text);
  if (own !== null && own >= HOLDS_MIN) return own;
  const also = (item.also ?? []).some((x) => (fuzzyScore(words, x) ?? 0) >= HOLDS_MIN);
  return also ? ALSO : own;
}

/** Everything in the project worth finding. */
export function searchIndex(doc: ProjectDocument, shapes: readonly { type: string; label: string }[] = []): SearchItem[] {
  const out: SearchItem[] = [];
  const seen = new Set<string>();
  const add = (item: SearchItem) => {
    const key = `${item.kind}|${item.text.toLowerCase()}|${item.nodeId ?? item.shape ?? ''}`;
    if (seen.has(key) || !item.text.trim()) return;
    seen.add(key);
    out.push(item);
  };
  // Every device's name first, so a link can be named from either page.
  const labels = new Map<string, string>();
  for (const page of doc.pages) for (const n of page.nodes) if (n.type === 'device') labels.set(n.id, (n.data as DeviceNodeData).label);
  for (const page of doc.pages) {
    const where = doc.pages.length > 1 ? ` · ${page.name}` : '';
    for (const n of page.nodes) {
      if (n.type === 'note') {
        const d = n.data as NoteNodeData;
        const first = (d.body ?? '').split('\n').find((l) => l.trim()) ?? '';
        add({ kind: 'note', text: d.title?.trim() || first.slice(0, 60) || 'Note', detail: `Note${where}`, nodeId: n.id, pageId: page.id });
        continue;
      }
      const d = n.data as DeviceNodeData;
      const at = { nodeId: n.id, pageId: page.id };
      add({ kind: 'device', text: d.label, detail: [d.role, d.model, d.addresses?.[0]?.address].filter(Boolean).join(' · ') + where, also: [d.model, d.role].filter((x): x is string => Boolean(x)), type: d.deviceType, tags: d.tags ?? [], ...at });
      for (const a of d.addresses ?? []) if (a.address) add({ kind: 'address', text: a.address, detail: `${d.label} ${a.label}${where}`, ...at });
      if (d.mac) add({ kind: 'mac', text: d.mac, detail: `${d.label}${where}`, ...at });
      for (const h of [d.hostname, d.dnsName]) if (h && h !== d.label) add({ kind: 'hostname', text: h, detail: `${d.label}${where}`, ...at });
      // A stack is one device and several serials: each member's is findable.
      for (const serial of deviceSerials(d)) add({ kind: 'serial', text: serial, detail: `${d.label}${where}`, ...at });
      const inv = d.inventory;
      for (const p of inv?.ports ?? []) {
        add({ kind: 'port', text: `${d.label} ${p.port}`, detail: [p.description, p.status, p.mode === 'trunk' ? 'trunk' : p.vlan !== undefined ? `VLAN ${p.vlan}` : ''].filter(Boolean).join(' · '), ...at });
      }
      for (const v of inv?.vlans ?? []) add({ kind: 'vlan', text: `VLAN ${v.id} ${v.name}`, detail: `${d.label}${where}`, ...at });
      if (d.vlan) add({ kind: 'vlan', text: `VLAN ${d.vlan}`, detail: `${d.label}${where}`, ...at });
      for (const r of inv?.routes ?? []) {
        // A route to one host is the device's own address, listed above.
        if (r.protocol === 'connected' && !r.prefix.endsWith(r.family === 6 ? '/128' : '/32')) add({ kind: 'subnet', text: r.prefix, detail: `${d.label} ${r.interface ?? ''}${where}`.trim(), ...at });
      }
    }
    for (const e of page.edges) {
      const l = e.data as { sourcePortLabel?: string; targetPortLabel?: string } | undefined;
      if (l?.sourcePortLabel) add({ kind: 'port', text: `${labels.get(e.source) ?? ''} ${l.sourcePortLabel}`, detail: `to ${labels.get(e.target) ?? ''}${where}`, nodeId: e.source, pageId: page.id });
      if (l?.targetPortLabel) add({ kind: 'port', text: `${labels.get(e.target) ?? ''} ${l.targetPortLabel}`, detail: `to ${labels.get(e.source) ?? ''}${where}`, nodeId: e.target, pageId: page.id });
    }
  }
  const pageOf = new Map(doc.pages.flatMap((p) => p.nodes.map((n) => [n.id, p.id] as const)));
  for (const p of doc.probes) {
    add({ kind: 'probe', text: `${labels.get(p.objectId) ?? 'Link'} — ${p.name}`, detail: `${p.kind.toUpperCase()} ${p.target}`, nodeId: pageOf.has(p.objectId) ? p.objectId : undefined, pageId: pageOf.get(p.objectId) });
  }
  for (const s of shapes) add({ kind: 'shape', text: s.label, detail: 'Add to the page', shape: s.type });
  return out;
}

/** The shapes to add that a full list keeps room for. */
const SHAPES_KEPT = 5;

/**
 * The best matches, best first: texts that hold what was typed, then those
 * that only have its letters in order. In each of the two, what is on the
 * diagram comes before the shapes to add to it: Enter takes the first, and
 * adding a second switch is not what somebody looking for the one drawn
 * meant by it. Nor is a device whose name happens to have the letters of
 * "ups" what somebody typing the name of that shape meant. The words are
 * matched fuzzily as above; the shared grammar narrows on top:
 * `kind:address`, `type:router`, `tag:lab`, and `-word` to leave something
 * out.
 *
 * Of what holds the words, the text that is them comes first, then the
 * devices whose names hold them, then the rest: a check or a port is called
 * by its device's name, and listed among the devices they took the places
 * of those that matched as well.
 */
export function search(index: readonly SearchItem[], query: string, limit = 40): SearchItem[] {
  return searchAll(index, query, limit).items;
}

/** The best matches as [`search`] gives them, and how many match in all. */
export function searchAll(index: readonly SearchItem[], query: string, limit = 40): { items: SearchItem[]; total: number } {
  if (!query.trim()) return { items: [], total: 0 };
  const terms = splitQuery(query, (name) => SEARCH_FIELDS[name] ?? null);
  const narrowing = terms.filter((t) => t.field !== null || t.negated);
  const words = narrowing.length === 0 ? query : plainText(terms);
  const found = index
    .filter((item) => matchesQuery(narrowing, {
      text: `${item.text} ${item.detail}`,
      values: (field) => (field === 'kind' ? [item.kind] : field === 'type' ? (item.type ? [item.type] : []) : field === 'tag' ? [...(item.tags ?? [])] : []),
      exact: (field) => field === 'kind' || field === 'tag',
    }))
    .map((item) => ({ item, score: words.trim() ? scoreOf(words, item) : 0 }))
    .filter((x): x is { item: SearchItem; score: number } => x.score !== null)
    .map((x) => ({ ...x, shape: x.item.kind === 'shape', holds: x.score >= HOLDS_MIN }))
    .map((x) => ({ ...x, first: !x.holds || x.shape || x.score >= EXACT ? 0 : x.item.kind === 'device' ? 1 : 2 }))
    .sort((a, b) => Number(b.holds) - Number(a.holds) || Number(a.shape) - Number(b.shape) || a.first - b.first || b.score - a.score || a.item.text.localeCompare(b.item.text));
  const shapes = found.filter((x) => x.shape).length;
  let drawnLeft = Math.max(limit - Math.min(shapes, SHAPES_KEPT), 0);
  let shapesLeft = limit - Math.min(found.length - shapes, drawnLeft);
  return { items: found.filter((x) => (x.shape ? shapesLeft-- > 0 : drawnLeft-- > 0)).map((x) => x.item), total: found.length };
}
