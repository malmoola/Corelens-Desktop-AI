/**
 * Where every drawn link puts its path so the others can see it.
 *
 * A hop needs to know about links other than the one drawing it, and an edge
 * component only knows its own geometry. Rather than lifting path computation
 * out of the edge — which would mean duplicating React Flow's own handle
 * measurement — each edge registers what it drew, and reads the register when
 * working out where to hop.
 *
 * Three things keep that from thrashing. What is registered is the plain
 * path, never the hopped one, so an edge redrawing itself with hops cannot
 * set the others recomputing. Subscribers are told after a short quiet period
 * rather than on every change, so dragging a node across a diagram does not
 * recompute every crossing on every frame — the hops settle a moment after
 * the drag instead of chasing it. And the hops themselves are found for all
 * links together, away from any drawing and a turn at a time: a layout moves
 * every link at once, and a thousand links each looking at every other, in
 * the middle of being drawn, held the window for seconds.
 */

/** Above this, hops are not drawn at all.
 *
 *  On a diagram past this size the hops have stopped helping: the picture is
 *  dense enough that the reader is using the highlight-on-hover instead. */
export const MAX_EDGES_FOR_JUMPS = 1200;

import { type JumpPass, type Point, MAX_HOPS_PER_PAGE, jumpPass, overPageLimit } from '../../lib/lineJumps';

const paths = new Map<string, string>();
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setTimeout> | null = null;
/** Bumped when the settled set of paths changes, so components can depend on
 *  a primitive rather than on a Map identity. */
let version = 0;

const QUIET_MS = 90;

function scheduleNotify(): void {
  if (timer) clearTimeout(timer);
  // Hops being worked out are for paths that have since moved.
  stopJumps();
  // A page with no link left on it has been left: the next one is told of
  // its own limit.
  if (paths.size === 0) {
    limited = false;
    tooMany = false;
  }
  timer = setTimeout(() => {
    timer = null;
    version += 1;
    for (const l of listeners) l();
    startJumps();
  }, QUIET_MS);
}

export function registerPath(id: string, d: string): void {
  if (paths.get(id) === d) return;
  paths.set(id, d);
  scheduleNotify();
}

export function forgetPath(id: string): void {
  stopAsking(id);
  spacings.delete(id);
  if (!paths.delete(id)) return;
  scheduleNotify();
}

export function pathVersion(): number {
  return version;
}

export function allPaths(): Map<string, string> {
  return paths;
}

/** The first stretch of a path, up to its first straight run — where
 *  parallel cables out of one handle coincide. */
export function pathStart(d: string): string {
  const l = d.indexOf('L');
  return d.slice(0, l > 0 ? l : 24);
}

let startsAt = -1;
let starts = new Map<string, string[]>();

/**
 * How many other links, by id, leave from exactly where this one does — so
 * parallel cables can stagger their port chips.
 *
 * Each link used to count this by walking every registered path, and
 * every link re-counted whenever any path changed. That is quadratic, and
 * dragging one device at a thousand links spent most of each frame in it. The
 * starts are indexed once per settled version of the registry instead.
 */
export function rankAtStart(id: string, d: string): number {
  if (startsAt !== version) {
    starts = new Map();
    for (const [otherId, otherPath] of paths) {
      const key = pathStart(otherPath);
      const list = starts.get(key);
      if (list) list.push(otherId);
      else starts.set(key, [otherId]);
    }
    for (const list of starts.values()) list.sort();
    startsAt = version;
  }
  const list = starts.get(pathStart(d));
  if (!list) return 0;
  // Ids ordered before this one, not counting this one.
  let lo = 0;
  let hi = list.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (list[mid]! < id) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** A link's rank among those leaving from where it does, from the path it
 *  last registered. A number, so a link subscribed to it re-renders when its
 *  rank changes and not whenever any path anywhere does. */
export function rankOf(id: string): number {
  const d = paths.get(id);
  return d === undefined ? 0 : rankAtStart(id, d);
}

const NO_JUMPS: readonly Point[] = [];

/** How much of the search one turn does before the window is given back,
 *  in the search's own units (about one pair of runs compared), and how long
 *  it may take over it. A diagram of a couple of hundred links is done in
 *  the first turn; a thousand links take a few dozen, and the window draws
 *  and answers the pointer between them. */
const TURN_WORK = 150_000;
const TURN_MS = 8;
/** How the search is handed its work, so one turn can stop on the clock. */
const WORK_STEP = 15_000;
/** What giving one link its hops costs in those units, and each hop of it. */
const SHARE_WORK = 100;
const HOP_WORK = 20;
/** How many links are told of new hops in one turn. Each redraws its own
 *  path, so telling a thousand at once is one long redraw; a link's hops
 *  count toward the turn as well, as each is cut into its path. */
const TELL_LINKS = 90;
const HOPS_PER_LINK = 60;

/** A link's hops and how far apart it asked for them to be kept. */
interface Hops {
  gap: number;
  points: readonly Point[];
}

/** What each link is drawn with: the hops of the last search that finished. */
let hops = new Map<string, Hops>();
/** The settled version those were found for; behind `version` while a newer
 *  search is wanted or running. */
let hopsAt = -1;
/** The finished search itself, kept for a link that asks again with another
 *  spacing, its line having been made wider, without anything having moved. */
let finished: JumpPass | null = null;
/** The search in hand, the version it is for and its next turn. */
let search: JumpPass | null = null;
let searchFor = -1;
let searchTimer: ReturnType<typeof setTimeout> | null = null;
/** The search's hops being given to the links that asked, part way through. */
let sharing: { ids: string[]; at: number; found: Map<string, Hops> } | null = null;
/** Every link that has asked for its hops, and the spacing it asked with.
 *  Nothing is searched for while no link is asking: a page with hops switched
 *  off pays nothing for them. */
const asked = new Map<string, number>();
/** The spacing each registered link last asked with, asking still or not. */
const spacings = new Map<string, number>();
const hopListeners = new Map<string, Set<() => void>>();
/** How many hops the links are drawn with, of the last search. */
let hopsDrawn = 0;
/** Whether the last search left crossings plain: a link with more than a
 *  link is drawn with, or a page with more than a page is. */
let limited = false;
const limitListeners = new Set<() => void>();
/** Whether the page has more links drawn than hops are found for while
 *  some link draws hops: every one of them is drawn plain. */
let tooMany = false;
const tooManyListeners = new Set<() => void>();
let tooManyTimer: ReturnType<typeof setTimeout> | null = null;
/** Links whose hops changed and have not been told yet. */
const untold = new Set<string>();
let tellTimer: ReturnType<typeof setTimeout> | null = null;

const now = (): number => (typeof performance === 'undefined' ? Date.now() : performance.now());

function stopJumps(): void {
  if (searchTimer) clearTimeout(searchTimer);
  searchTimer = null;
  search = null;
  sharing = null;
}

/** Begins finding the hops of the paths as they have settled. */
function startJumps(): void {
  stopJumps();
  noteTooMany();
  if (asked.size === 0) return;
  searchFor = version;
  // Past the limit there is nothing to find: every link loses its hops.
  search = jumpPass(paths.size <= MAX_EDGES_FOR_JUMPS ? paths : []);
  turn();
}

/** One turn of the search; the last one puts its hops in place. */
function turn(): void {
  searchTimer = null;
  const pass = search;
  if (!pass) return;
  const began = now();
  let work = 0;
  const room = () => work < TURN_WORK && now() - began < TURN_MS;
  while (!pass.done && room()) {
    pass.step(WORK_STEP);
    work += WORK_STEP;
  }
  // Then each asking link's own hops, kept apart as it asked: on a crowded
  // diagram that is hundreds of thousands of crossings to go through, so it
  // takes its turns like the search.
  if (pass.done && !sharing) sharing = { ids: [...paths.keys()].filter((id) => asked.has(id)), at: 0, found: new Map() };
  while (sharing && sharing.at < sharing.ids.length && room()) {
    const id = sharing.ids[sharing.at]!;
    sharing.at += 1;
    const gap = asked.get(id);
    if (gap === undefined) continue;
    const before = hops.get(id);
    const points = settled(pass.jumpsOf(id, gap), before?.points);
    sharing.found.set(id, before && before.gap === gap && before.points === points ? before : { gap, points });
    work += SHARE_WORK + points.length * HOP_WORK;
  }
  if (!sharing || sharing.at < sharing.ids.length) {
    searchTimer = setTimeout(turn, 0);
    return;
  }
  // The page's limit: the links with the most crossings go plain.
  const plain = overPageLimit([...sharing.found].map(([id, has]) => [id, has.points.length] as const));
  hopsDrawn = 0;
  for (const [id, has] of sharing.found) {
    if (plain.has(id)) sharing.found.set(id, { gap: has.gap, points: NO_JUMPS });
    else hopsDrawn += has.points.length;
  }
  const was = hops;
  hops = sharing.found;
  search = null;
  sharing = null;
  finished = pass;
  hopsAt = searchFor;
  setLimited(pass.cut || plain.size > 0);
  for (const [id, has] of hops) if (has.points !== (was.get(id)?.points ?? NO_JUMPS)) untold.add(id);
  tell();
}

/** Says so, once, when a page goes from every crossing hopped to some left
 *  plain; a page that stays over its limit is not said again each time it
 *  is searched. */
function setLimited(now: boolean): void {
  if (now === limited) return;
  limited = now;
  if (now) for (const l of limitListeners) l();
}

/** Whether some crossings of the page are drawn plain because a link, or the
 *  page, has more than are drawn with hops. */
export function hopsLimited(): boolean {
  return limited;
}

/** Tells `listener` when the page first has crossings left plain. */
export function subscribeHopLimit(listener: () => void): () => void {
  limitListeners.add(listener);
  return () => limitListeners.delete(listener);
}

/** Says so, once, when a page whose links draw hops has more links than
 *  hops are found for: when it grows past that many, and when hops are
 *  switched on for a page that already has. */
function noteTooMany(): void {
  if (tooManyTimer) clearTimeout(tooManyTimer);
  tooManyTimer = null;
  const now = asked.size > 0 && paths.size > MAX_EDGES_FOR_JUMPS;
  if (now === tooMany) return;
  tooMany = now;
  if (now) for (const l of tooManyListeners) l();
}

/** A link asks for its hops. The first to ask on a page is hops being
 *  switched on, or the page being opened: whether the page is too large for
 *  them is looked at in a turn of its own, once every link has asked and
 *  away from the drawing this is called from. */
function ask(id: string, spacing: number): void {
  if (asked.size === 0 && !tooManyTimer) tooManyTimer = setTimeout(noteTooMany, 0);
  asked.set(id, spacing);
}

/** A link no longer draws hops. With the last of them hops are off, and a
 *  page too large for them has nothing to say until they are on again. */
function stopAsking(id: string): void {
  if (asked.delete(id) && asked.size === 0) tooMany = false;
}

/** Whether every link of the page is drawn plain because the page has more
 *  links than hops are found for. False while hops are switched off. */
export function tooManyForHops(): boolean {
  return tooMany;
}

/** Tells `listener` when a page drawing hops first has too many links for
 *  them. */
export function subscribeTooManyForHops(listener: () => void): () => void {
  tooManyListeners.add(listener);
  return () => tooManyListeners.delete(listener);
}

/** The array a link already has when its hops have not moved, so that only a
 *  link whose own crossings changed is drawn again. */
function settled(points: Point[], before: readonly Point[] | undefined): readonly Point[] {
  if (points.length === 0) return NO_JUMPS;
  const same = before && before.length === points.length && before.every((p, i) => p.x === points[i]!.x && p.y === points[i]!.y);
  return same ? before : points;
}

/** Tells the links whose hops changed, a turn's worth at a time. */
function tell(): void {
  if (tellTimer) clearTimeout(tellTimer);
  tellTimer = null;
  let room = TELL_LINKS;
  for (const id of untold) {
    if (room <= 0) {
      tellTimer = setTimeout(tell, 0);
      return;
    }
    untold.delete(id);
    const listening = hopListeners.get(id);
    if (!listening) continue;
    room -= 1 + (hops.get(id)?.points.length ?? 0) / HOPS_PER_LINK;
    for (const l of listening) l();
  }
}

/**
 * Where a link hops over the links it crosses, as of the last search of the
 * settled register.
 *
 * Every link's hops are found together, once per settled set of paths and
 * away from any drawing: asking is a lookup. While a search is under way a
 * link keeps the hops it had, and the array it was given last time is handed
 * back when its hops have not moved, so a link subscribed to this is drawn
 * again when its own crossings change and at no other time.
 */
export function jumpPointsOf(id: string, minGap: number): readonly Point[] {
  ask(id, minGap);
  spacings.set(id, minGap);
  // The paths settled while nobody was asking, so nothing was found for
  // them: begin now, in a turn of its own.
  if (hopsAt !== version && !search && !timer && !searchTimer && paths.size > 0) {
    searchTimer = setTimeout(startJumps, 0);
  }
  const hit = hops.get(id);
  if (hit && hit.gap === minGap) return hit.points;
  // A link that had not asked when the search finished, or that asks for its
  // hops a different distance apart because its line was made wider: nothing
  // has moved, so the finished search still holds its crossings.
  if (hopsAt !== version || !finished) return hit ? hit.points : NO_JUMPS;
  const found = finished.jumpsOf(id, minGap);
  let points = settled(found, hit?.points);
  // Within what the page has left of its limit, or drawn plain.
  const had = hit?.points.length ?? 0;
  if (hopsDrawn - had + points.length > MAX_HOPS_PER_PAGE) points = NO_JUMPS;
  hopsDrawn += points.length - had;
  if (finished.cut || points.length < found.length) setLimited(true);
  hops.set(id, { gap: minGap, points });
  return points;
}

/** Tells `listener` when this link's hops have changed. */
export function subscribeJumps(id: string, listener: () => void): () => void {
  let listening = hopListeners.get(id);
  if (!listening) hopListeners.set(id, (listening = new Set()));
  listening.add(listener);
  // A link that stops listening and starts again without being drawn in
  // between is asking still, as it last did.
  const spacing = spacings.get(id);
  if (spacing !== undefined && !asked.has(id)) ask(id, spacing);
  return () => {
    const set = hopListeners.get(id);
    if (!set) return;
    set.delete(listener);
    if (set.size > 0) return;
    hopListeners.delete(id);
    // Nothing draws this link's hops any more.
    stopAsking(id);
  };
}

/** Whether hops are still being found, or links still being told of theirs. */
export function jumpsPending(): boolean {
  return Boolean(timer || search || searchTimer || tellTimer);
}

export function subscribePaths(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Test seam: the register is module state and would otherwise leak between
 *  cases. */
export function resetPaths(): void {
  paths.clear();
  startsAt = -1;
  starts = new Map();
  if (timer) clearTimeout(timer);
  timer = null;
  version = 0;
  stopJumps();
  if (tellTimer) clearTimeout(tellTimer);
  tellTimer = null;
  hops = new Map();
  hopsAt = -1;
  finished = null;
  searchFor = -1;
  asked.clear();
  spacings.clear();
  hopListeners.clear();
  untold.clear();
  hopsDrawn = 0;
  limited = false;
  tooMany = false;
  if (tooManyTimer) clearTimeout(tooManyTimer);
  tooManyTimer = null;
}
