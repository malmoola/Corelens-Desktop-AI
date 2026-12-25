/**
 * What earlier draws of a crawl left on a page, folded when a result is
 * drawn onto it again.
 *
 * A draw used to make a fresh "Unmanaged switch" for a crowded port every
 * time, on top of the one the draw before had made, and cable every host
 * behind the port to the new copy as well. A page drawn three times holds
 * three such switches stacked on one spot, three cables up from them and
 * three to every host. A draw could also write a link it had already
 * written, between the same two devices with the same labels. A draw now
 * reuses what is there, but it removes nothing, so those pages keep their
 * copies until they are folded here.
 *
 * Only what discovery made and nobody touched:
 *
 * - **Copies of one inferred switch.** Devices tagged `inferred` that carry
 *   the same label and the same `switchPort` are one deduction made several
 *   times. One is kept: the first a person has changed, else the oldest.
 *   The copies nobody changed go, and their links are moved to the one
 *   kept. A copy a person changed is never removed, so two changed copies
 *   both stay.
 * - **A discovered link written again.** Two links between the same two
 *   devices that say exactly the same thing: the same port labels, label,
 *   notes, kind and style, with no end, corner or label placed by hand on
 *   one and not the other. The oldest is kept. A link a person drew, or a
 *   copy a person restyled, differs from the others and stays.
 *
 * A device or a link with a check on it counts as changed by a person.
 * Pure: it reads a page and returns the page folded and what was folded.
 */
import { t } from '../i18n';
import type { TopoEdge, TopoNode } from '../state/store';
import type { DeviceNodeData, LinkData } from '../types/domain';

export interface Folded {
  nodes: TopoNode[];
  edges: TopoEdge[];
  /** Copies of an inferred switch removed. */
  devices: number;
  /** Links removed: copies of a discovered link, and the links of a
   *  removed copy that the one kept already had. */
  links: number;
}

/** The fields a draw writes on an inferred switch. Anything else on one
 *  was put there afterwards. */
const WRITTEN = new Set(['label', 'switchPort', 'deviceType', 'tags', 'addresses', 'locked', 'maintenance', 'discoveredVia', 'notes']);
/** The note a draw writes on it, whole, whose count differs from draw to
 *  draw. A note with anything added or changed is a person's. */
const writtenNote = (notes: string, where: string): boolean => {
  const tail =
    ' and nothing on that port answered LLDP or CDP. Something is bridging them — a switch, ' +
    'a hub or a virtual bridge. What it is was not discovered; that it is there was.';
  const m = /^(\d+) addresses are learned on /.exec(notes);
  return m !== null && notes === `${m[1]} addresses are learned on ${where}${tail}`;
};

const empty = (v: unknown): boolean =>
  v === undefined || v === null || v === '' || v === false || (Array.isArray(v) && v.length === 0) || (typeof v === 'object' && Object.keys(v as object).length === 0);

/** A value as text that reads the same whatever order its keys were written in. */
function stable(v: unknown): string {
  if (Array.isArray(v)) return `[${v.map(stable).join(',')}]`;
  if (v && typeof v === 'object') {
    const o = v as Record<string, unknown>;
    return `{${Object.keys(o).filter((k) => o[k] !== undefined).sort().map((k) => `${JSON.stringify(k)}:${stable(o[k])}`).join(',')}}`;
  }
  return JSON.stringify(v) ?? 'null';
}

const tagsOf = (n: TopoNode | undefined): string[] => (n?.type === 'device' ? ((n.data as DeviceNodeData).tags ?? []) : []);

/** Whether a copy is as a draw left it: only what a draw writes, with the
 *  values a draw writes, and nothing besides that the other copies of the
 *  same switch do not carry too. */
function untouched(n: TopoNode, copies: readonly TopoNode[], checked: ReadonlySet<string>): boolean {
  if (checked.has(n.id) || (n as { parentId?: string }).parentId) return false;
  const d = n.data as DeviceNodeData;
  const tags = d.tags ?? [];
  if (d.deviceType !== 'access-switch' || d.locked || d.maintenance) return false;
  if (tags.length !== 2 || !tags.includes('inferred') || !tags.includes('attached')) return false;
  if ((d.addresses ?? []).length > 0) return false;
  if (d.discoveredVia !== 'Inferred from the MAC table') return false;
  if (d.notes !== undefined && d.notes !== '' && !writtenNote(d.notes, d.switchPort ?? '')) return false;
  for (const [k, v] of Object.entries(d)) {
    if (WRITTEN.has(k) || empty(v)) continue;
    // Something the application itself gave every copy is no person's change.
    if (!copies.every((c) => stable((c.data as Record<string, unknown>)[k]) === stable(v))) return false;
  }
  return true;
}

/** What a link says, as text: two links with the same text between the
 *  same two devices are one link written twice. Which end is the source
 *  does not matter, so a link written the other way round is turned first.
 *  The lane a link is drawn in is worked out on every render and is not
 *  part of it. */
function saying(e: TopoEdge): string {
  const data = { ...((e.data ?? {}) as Partial<LinkData>) };
  delete data.lane;
  let [a, b] = [e.source, e.target];
  if (a > b) {
    [a, b] = [b, a];
    [data.sourcePortLabel, data.targetPortLabel] = [data.targetPortLabel ?? '', data.sourcePortLabel ?? ''];
    if (data.direction === 'forward') data.direction = 'reverse';
    else if (data.direction === 'reverse') data.direction = 'forward';
    if (data.bundle) data.bundle = { source: data.bundle.target, target: data.bundle.source };
    [data.sourceAnchor, data.targetAnchor] = [data.targetAnchor, data.sourceAnchor];
    [data.sourcePortAt, data.targetPortAt] = [data.targetPortAt, data.sourcePortAt];
    [data.startCap, data.endCap] = [data.endCap, data.startCap];
  }
  // The sides a link leaves by are chosen at each draw from where the
  // devices stand, unless a person pinned them.
  const sides = data.pinnedSides ? [e.sourceHandle, e.targetHandle] : [];
  return stable([e.type, a, b, data, sides]);
}

/**
 * The page with the copies earlier draws left folded away.
 *
 * `checked` holds the ids of the devices and links that have a check on
 * them: a check is a person's work, and nothing that carries one is removed.
 */
export function foldEarlierDraws(page: { nodes: readonly TopoNode[]; edges: readonly TopoEdge[] }, checked: ReadonlySet<string> = new Set()): Folded {
  // Copies of one inferred switch, oldest first as the page holds them.
  const groups = new Map<string, TopoNode[]>();
  for (const n of page.nodes) {
    if (!tagsOf(n).includes('inferred')) continue;
    const d = n.data as DeviceNodeData;
    const where = d.switchPort?.trim();
    if (!where) continue;
    const key = stable([d.label?.trim() ?? '', where]);
    groups.set(key, [...(groups.get(key) ?? []), n]);
  }
  /** Each removed copy, and the one that stands for it. */
  const foldedInto = new Map<string, string>();
  for (const copies of groups.values()) {
    if (copies.length < 2) continue;
    const plain = new Set(copies.filter((n) => untouched(n, copies, checked)).map((n) => n.id));
    const kept = copies.find((n) => !plain.has(n.id)) ?? copies[0]!;
    for (const n of copies) if (n.id !== kept.id && plain.has(n.id)) foldedInto.set(n.id, kept.id);
  }

  const byId = new Map(page.nodes.map((n) => [n.id, n]));
  /** Whether discovery wrote a link: it says so in its notes, it is one
   *  of the two relations only a draw makes, it hung off a copy that was
   *  folded, or it is the plain cable a draw hangs a silent device by,
   *  which follows the health of the device it hangs off as no link drawn
   *  by hand does. */
  const discovered = (e: TopoEdge, moved: boolean): boolean => {
    const d = (e.data ?? {}) as Partial<LinkData>;
    if (moved || d.relation === 'managed' || d.relation === 'wayOut') return true;
    if ((d.notes ?? '').startsWith('Discovered:')) return true;
    return !d.notes && !d.label && !d.layer3 && !d.overlay && d.kind !== 'leader' && d.healthRule?.type === 'follow-source' && tagsOf(byId.get(e.target)).includes('attached');
  };

  let links = 0;
  const said = new Map<string, TopoEdge>();
  const gone = new Set<string>();
  const edges: TopoEdge[] = [];
  for (const raw of page.edges) {
    const source = foldedInto.get(raw.source) ?? raw.source;
    const target = foldedInto.get(raw.target) ?? raw.target;
    const moved = source !== raw.source || target !== raw.target;
    const e = moved ? ({ ...raw, source, target } as TopoEdge) : raw;
    // A link between two copies of one switch joins it to itself.
    if (moved && source === target && !checked.has(e.id)) {
      links += 1;
      continue;
    }
    if (discovered(e, moved)) {
      const key = saying(e);
      const first = said.get(key);
      if (first && !checked.has(e.id)) {
        links += 1;
        continue;
      }
      // The copy with a check on it is the one to keep.
      if (first && !checked.has(first.id)) {
        gone.add(first.id);
        links += 1;
      }
      if (!first || !checked.has(first.id)) said.set(key, e);
    }
    edges.push(e);
  }

  return {
    nodes: foldedInto.size ? page.nodes.filter((n) => !foldedInto.has(n.id)) : [...page.nodes],
    edges: gone.size ? edges.filter((e) => !gone.has(e.id)) : edges,
    devices: foldedInto.size,
    links,
  };
}

/** What was folded, for the status line; nothing where nothing was. */
export function foldedMessage(f: Pick<Folded, 'devices' | 'links'>): string | null {
  const what = [
    ...(f.devices ? [t('reconcile.tidiedDevices', { count: f.devices })] : []),
    ...(f.links ? [t('reconcile.tidiedLinks', { count: f.links })] : []),
  ];
  return what.length ? t('reconcile.tidied', { what: what.join(t('reconcile.tidiedAnd')) }) : null;
}
