/**
 * Parallel links folded into one line: three or more links between the same
 * two devices drawn as one, labelled "N links", in the colour of the worst of
 * them. A view of the page and nothing more: the links themselves are kept,
 * laid out and exported one by one.
 *
 * It must never pass for a port-channel, which is one logical link drawn as a
 * double line; a fold is a single line with a count. Port-channels are never
 * folded, nor is a link with an end placed by hand or on a named port (each
 * of those says where it goes), nor are links of different kinds folded
 * together.
 */
import { kindOf } from './linkStyle';
import { portCountOf, portFromLabel, portedOf } from './portPoints';
import { portNumber } from './rackCables';
import type { DeviceNodeData, HealthStatus, LinkData } from '../types/domain';

/** The fewest parallel links that are folded. */
export const FOLD_AT = 3;

export interface FoldLink {
  id: string;
  source: string;
  target: string;
  data?: unknown;
}
export interface FoldNode {
  id: string;
  type?: string;
  data: unknown;
}

/** Parallel links drawn as one. */
export interface Fold {
  /** `fold:a|b`, the two device ids in order. */
  id: string;
  a: string;
  b: string;
  /** The links folded, in the page's order. */
  members: string[];
  /** The one whose route the folded line is drawn along. */
  middle: string;
}

export const isFoldId = (id: string) => id.startsWith('fold:');

/** Whether a link may be folded at all, and with which others: the kind of
 *  link it is, or null when it may not. */
function foldKind(e: FoldLink, nodes: ReadonlyMap<string, FoldNode>): string | null {
  const d = (e.data ?? {}) as Partial<LinkData>;
  if (d.kind === 'leader') return null;
  if (d.sourceAnchor || d.targetAnchor) return null;
  const kind = kindOf(d);
  if (kind === 'bundle') return null;
  // On a named port: a port the device has, or, on a device given no port
  // count (as a crawl leaves it), a label that names a port by its number,
  // which is how a crawl labels the interfaces it found. A label with no
  // number in it (`uplink`) is only a label.
  const onPort = (nodeId: string, label: string | undefined) => {
    if (!label?.trim()) return false;
    const n = nodes.get(nodeId);
    if (!n || n.type !== 'device') return false;
    const ported = portedOf(n.data as DeviceNodeData);
    if (portCountOf(ported) === 0) return portNumber(label) !== null;
    return portFromLabel(ported, label) !== null;
  };
  if (onPort(e.source, d.sourcePortLabel) || onPort(e.target, d.targetPortLabel)) return null;
  return kind;
}

/**
 * The folds of a page's links: every group of `FOLD_AT` or more links of one
 * kind between one pair of devices, in either direction, none of them
 * excluded. Groups named in `open` (by fold id) are left drawn one by one, and
 * so is any group with a member in `opening` — selected, or on a diagnosis
 * being shown. Deterministic: the same links give the same folds.
 */
export function foldsOf(
  edges: readonly FoldLink[],
  nodes: ReadonlyMap<string, FoldNode>,
  open: ReadonlySet<string> = new Set(),
  opening: ReadonlySet<string> = new Set(),
): Fold[] {
  const groups = new Map<string, { a: string; b: string; members: string[] }>();
  for (const e of edges) {
    if (e.source === e.target) continue;
    const kind = foldKind(e, nodes);
    if (kind === null) continue;
    const [a, b] = e.source < e.target ? [e.source, e.target] : [e.target, e.source];
    const key = `${a}|${b}|${kind}`;
    let g = groups.get(key);
    if (!g) {
      g = { a, b, members: [] };
      groups.set(key, g);
    }
    g.members.push(e.id);
  }
  const out: Fold[] = [];
  const taken = new Set<string>();
  for (const [key, g] of groups) {
    if (g.members.length < FOLD_AT) continue;
    // One fold per pair: where two kinds both reach the count, the first
    // keeps the pair's id and the next is told apart by its kind.
    const pair = `${g.a}|${g.b}`;
    const id = taken.has(pair) ? `fold:${key}` : `fold:${pair}`;
    taken.add(pair);
    if (open.has(id) || g.members.some((m) => opening.has(m))) continue;
    out.push({ id, a: g.a, b: g.b, members: g.members, middle: g.members[Math.floor((g.members.length - 1) / 2)]! });
  }
  return out;
}

const SEVERITY: Record<HealthStatus, number> = {
  down: 6,
  warning: 5,
  unknown: 3,
  maintenance: 2,
  disabled: 1,
  healthy: 4,
};

/** The worst status among the folded links: down, then warning, then
 *  healthy over unknown, so a fold with one link down reads as down. */
export function worstStatus(statuses: readonly HealthStatus[]): HealthStatus {
  let worst: HealthStatus = 'unknown';
  let rank = -1;
  for (const s of statuses) {
    const r = SEVERITY[s] ?? 0;
    if (r > rank) {
      worst = s;
      rank = r;
    }
  }
  return worst;
}
