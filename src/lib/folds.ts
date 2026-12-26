/**
 * What is folded away on a page, and behind what.
 *
 * A fan folds into a chip under the device that carries it, by hand or
 * because the view is far out; a site or a group folds into one box. None
 * of it changes the document, so what is done to a selection must not
 * change with it either: what stands behind a chip is selected with the
 * chip, goes where the device that carries it goes, and is counted. This is
 * the one answer the canvas and the store both read for that.
 */
import { branchFolder } from './collapseBranch';
import { foldKeyOf, isCollapsed, COLLAPSED_PREFIX, type CollapsedView } from './collapse';
import { isDevice } from './deviceKind';
import { isEditable, layersOf, type Layer } from './layers';
import { openPage, pageView } from './pageView';
import { t } from '../i18n';
import type { ProjectPage, TopoEdge, TopoNode } from '../state/store';

/** What the window has folded: fans by hand, fans by the zoom, and sites
 *  and groups. */
export interface FoldedNow {
  collapsed: readonly string[];
  autoCollapsed: readonly string[];
  foldedGroups: readonly string[];
  printing: boolean;
}

export interface PageFolds {
  /** The page with every site and group open, on the views in sight. */
  open: CollapsedView;
  /** What hangs below a device, folded or not. */
  folder: (id: string) => Set<string>;
  /** The devices whose fan is folded and which are themselves drawn. */
  holders: readonly string[];
  /** What of the page as looked at is not drawn for a folded fan: devices,
   *  and boxes that stand behind one. */
  hidden: ReadonlySet<string>;
  /** The objects of the document folded away behind each device that holds
   *  a fan and each box, by its id. Each is behind one: the nearest. */
  behind: ReadonlyMap<string, readonly string[]>;
  /** The same the other way: what each object folded away is behind. */
  holderOf: ReadonlyMap<string, string>;
  /** Where each box of a folded site or group stands. */
  boxes: ReadonlyMap<string, { x: number; y: number; w: number; h: number }>;
}

/**
 * The folds of a page as it is looked at.
 *
 * A fan the zoom folded that hangs inside a branch folded by hand is part
 * of that branch: its holder stays folded away with the rest, where it used
 * to come back onto the page as the view went out.
 */
export function foldsOfView(view: CollapsedView, open: CollapsedView, now: FoldedNow): PageFolds {
  let real: ((id: string) => Set<string>) | null = null;
  const folder = (id: string) => (real ??= branchFolder(view.nodes, view.edges))(id);
  const behind = new Map<string, string[]>();
  const holderOf = new Map<string, string>();
  const boxes = new Map<string, { x: number; y: number; w: number; h: number }>();
  const hidden = new Set<string>();

  // What each box holds.
  const members = new Map<string, string[]>();
  if (now.foldedGroups.length > 0) {
    const keys = new Set(now.foldedGroups);
    for (const n of open.nodes) {
      const key = foldKeyOf(n, keys);
      if (!key) continue;
      const id = `${COLLAPSED_PREFIX}${key}`;
      const list = members.get(id);
      if (list) list.push(n.id);
      else members.set(id, [n.id]);
    }
    for (const n of view.nodes) if (isCollapsed(n.id)) boxes.set(n.id, { x: n.position.x, y: n.position.y, w: n.width ?? 0, h: n.height ?? 0 });
  }

  let holders: string[] = [];
  if (now.collapsed.length + now.autoCollapsed.length > 0) {
    const there = new Set(view.nodes.map((n) => n.id));
    const byHand = new Set(now.collapsed.filter((id) => there.has(id)));
    const inside = new Set<string>();
    for (const id of byHand) for (const h of folder(id)) if (!byHand.has(h)) inside.add(h);
    holders = [...byHand, ...now.autoCollapsed.filter((id) => there.has(id) && !byHand.has(id) && !inside.has(id))];
    const holds = new Set(holders);
    // The nearest first, so what hangs below two of them is the nearer one's.
    const nearest = holders.map((id) => ({ id, held: folder(id) })).sort((a, b) => a.held.size - b.held.size);
    const put = (id: string, holder: string) => {
      holderOf.set(id, holder);
      const list = behind.get(holder);
      if (list) list.push(id);
      else behind.set(holder, [id]);
    };
    for (const { id, held } of nearest) {
      for (const h of held) {
        if (holds.has(h) || hidden.has(h)) continue;
        hidden.add(h);
        if (isCollapsed(h)) for (const m of members.get(h) ?? []) put(m, id);
        else put(h, id);
      }
    }
  }
  for (const [box, ids] of members) {
    if (hidden.has(box)) continue;
    behind.set(box, ids);
    for (const id of ids) holderOf.set(id, box);
  }
  return { open, folder, holders, hidden, behind, holderOf, boxes };
}

type Canvas = Pick<ProjectPage['canvas'], 'layers' | 'hideManagement' | 'hideLogical'>;
let last: { nodes: TopoNode[]; edges: TopoEdge[]; canvas: Canvas; now: FoldedNow; folds: PageFolds } | null = null;

const same = (canvas: Canvas, now: FoldedNow) =>
  last !== null &&
  last.canvas.layers === canvas.layers &&
  last.canvas.hideManagement === canvas.hideManagement &&
  last.canvas.hideLogical === canvas.hideLogical &&
  last.now.collapsed === now.collapsed &&
  last.now.autoCollapsed === now.autoCollapsed &&
  last.now.foldedGroups === now.foldedGroups &&
  last.now.printing === now.printing;

/** Kept for whoever asks next about the same page with the same folds: the
 *  canvas works it out to draw, and an edit then reads it. */
export function keepFolds(page: Pick<ProjectPage, 'nodes' | 'edges' | 'canvas'>, now: FoldedNow, folds: PageFolds): PageFolds {
  last = { nodes: page.nodes, edges: page.edges, canvas: page.canvas, now, folds };
  return folds;
}

const NONE: ReadonlyMap<string, never> = new Map<string, never>();
const NOTHING_FOLDED: PageFolds = { open: { nodes: [], edges: [] }, folder: () => new Set(), holders: [], hidden: new Set(), behind: NONE, holderOf: NONE, boxes: NONE };

/** The folds of a page of the document, worked out once for as long as the
 *  page and what is folded are the same. */
export function foldsOfPage(page: Pick<ProjectPage, 'nodes' | 'edges' | 'canvas'>, now: FoldedNow): PageFolds {
  if (now.collapsed.length + now.autoCollapsed.length + now.foldedGroups.length === 0) return NOTHING_FOLDED;
  if (last && last.nodes === page.nodes && last.edges === page.edges && same(page.canvas, now)) return last.folds;
  const open = openPage(page.nodes, page.edges, page.canvas, now.printing);
  const view = pageView(page.nodes, page.edges, page.canvas, new Set(now.foldedGroups), now.printing);
  return keepFolds(page, now, foldsOfView(view, open, now));
}

/**
 * What can be selected on the page as it is drawn: what is drawn, and what
 * is folded away behind it. `lit`, given while a filter hides what does not
 * match, is what of the page with every site open matches: of a fan and of a
 * site alike, the rest is left out. A site's box passes a filter by the name
 * of any one device in it, and is no answer for the others.
 */
export function withinReach(drawn: ReadonlySet<string>, folds: PageFolds, lit: ReadonlySet<string> | null): ReadonlySet<string> {
  if (folds.behind.size === 0) return drawn;
  const out = new Set(drawn);
  for (const [holder, ids] of folds.behind) {
    if (!drawn.has(holder)) continue;
    for (const id of ids) if (!lit || lit.has(id)) out.add(id);
  }
  return out;
}

const fixed = (n: TopoNode, layers: Layer[]) =>
  Boolean((n.data as { locked?: boolean }).locked) || !isEditable((n.data as { layers?: string[] }).layers, layers);

/**
 * What is folded away goes where what carries it went.
 *
 * `after` is the page with the devices moved; each fan whose device moved is
 * moved by as much, less what was moved already (with its section, with its
 * group) and what is locked. `selection`: the whole selection was moved by
 * one distance, as a drag and the arrow keys move it, and what is selected
 * and folded away behind a device that is not goes along. `not` are the ids
 * whose new place is no move: a corner pulled.
 */
export function carryFolded(
  before: readonly TopoNode[],
  after: TopoNode[],
  folds: PageFolds,
  opts: { layers?: Layer[]; selection?: boolean; not?: ReadonlySet<string>; stay?: ReadonlySet<string> } = {},
): TopoNode[] {
  if (folds.holderOf.size === 0) return after;
  const was = new Map(before.map((n) => [n.id, n]));
  const moved = new Map<string, { dx: number; dy: number }>();
  let together: { dx: number; dy: number } | null = null;
  for (const n of after) {
    const from = was.get(n.id);
    if (!from || from.position === n.position || opts.not?.has(n.id)) continue;
    const by = { dx: n.position.x - from.position.x, dy: n.position.y - from.position.y };
    if (by.dx === 0 && by.dy === 0) continue;
    moved.set(n.id, by);
    if (opts.selection && n.selected) together ??= by;
  }
  if (moved.size === 0) return after;
  const layers = layersOf(opts.layers);
  let any = false;
  const out = after.map((n) => {
    const holder = folds.holderOf.get(n.id);
    if (holder === undefined || moved.has(n.id) || opts.stay?.has(n.id)) return n;
    const by = moved.get(holder) ?? (n.selected ? together : null);
    if (!by || fixed(n, layers)) return n;
    any = true;
    return { ...n, position: { x: n.position.x + by.dx, y: n.position.y + by.dy } };
  });
  return any ? out : after;
}

/** How many of these are folded away. */
export function foldedAmong(ids: Iterable<string>, folds: PageFolds): number {
  let n = 0;
  for (const id of ids) if (folds.holderOf.has(id)) n += 1;
  return n;
}

/** Objects counted in words: devices where they are all devices. */
export function counted(nodes: readonly TopoNode[]): string {
  return t(nodes.every(isDevice) ? 'plural.device' : 'plural.object', { count: nodes.length });
}

/** A count with how much of it is folded away, where any of it is. */
export function withFolded(what: string, folded: number): string {
  return folded > 0 ? t('fold.ofThem', { what, count: folded }) : what;
}
