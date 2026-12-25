/**
 * Where every link wants its port chips, so they can be pushed apart.
 *
 * A link only knows its own chips, and the overlaps worth fixing are
 * between links: two cables leaving neighbouring ports, or one device's chip
 * reaching the next one's. Each link registers where it would put its chips
 * left alone, and reads back where they go once all of them have been pushed
 * apart in one pass, off the devices, the labels written on the middle of
 * the links and the lines of the links that are not their own. What is
 * registered is never the pushed position, so a chip moving cannot set the
 * others moving.
 *
 * As with the paths, subscribers hear after a short quiet period, and the
 * pass is worked out once per settled version, by whichever link asks first.
 */
import { pushChips, type ChipBox, type ChipLine } from '../../lib/portLabels';
import { allPaths, subscribePaths } from './pathRegistry';

const chips = new Map<string, ChipBox>();
/** The devices on the page, which chips keep off. */
let obstacles: readonly { x: number; y: number; w: number; h: number }[] = [];

/** The devices chips keep off, by their middle and size; given by the
 *  canvas when the page's shape changes. The same boxes handed again, as a
 *  selection hands them, change nothing. Boxes that did change are pushed
 *  round once the register settles, as a chip that moved is: the frame that
 *  moved a device does not also work out every chip on the page. */
export function setChipObstacles(next: readonly { x: number; y: number; w: number; h: number }[]): void {
  if (next === obstacles) return;
  const unchanged =
    next.length === obstacles.length &&
    next.every((b, i) => {
      const o = obstacles[i]!;
      return b.x === o.x && b.y === o.y && b.w === o.w && b.h === o.h;
    });
  obstacles = next;
  if (unchanged) return;
  scheduleNotify();
}
/** The labels written on the middle of the links, which chips keep off as
 *  well. */
let labels: readonly { x: number; y: number; w: number; h: number }[] = [];

/** Those labels, as they are placed; given by the canvas when it places
 *  them again. */
export function setChipLabels(next: readonly { x: number; y: number; w: number; h: number }[]): void {
  if (next.length === 0 && labels.length === 0) return;
  labels = next;
  scheduleNotify();
}
const listeners = new Set<() => void>();
let timer: ReturnType<typeof setTimeout> | null = null;
let version = 0;
let pushedAt = -1;
let pushed = new Map<string, Pushed>();
/** How many links of those drawn have a port label and no room for it. */
let crowded = 0;

const QUIET_MS = 90;

function scheduleNotify(): void {
  if (timer) clearTimeout(timer);
  timer = setTimeout(() => {
    timer = null;
    version += 1;
    for (const l of listeners) l();
  }, QUIET_MS);
}

// The same track is told from what it was worked out from where a chip
// says (`from`): reading the tracks to compare them would work each out.
const sameTrack = (a: ChipBox, b: ChipBox) => (a.from || b.from ? a.from === b.from : a.track === b.track);
const same = (a: ChipBox | undefined, b: ChipBox) =>
  !!a && a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h && a.ux === b.ux && a.uy === b.uy && a.fixed === b.fixed && a.at === b.at && a.len === b.len && a.away?.x === b.away?.x && a.away?.y === b.away?.y && sameTrack(a, b);

/** How far a chip is moved from where it would rest, and whether it found
 *  no free place on its link and is not drawn: then the move is to where it
 *  is drawn while its link is selected. */
export interface Pushed {
  dx: number;
  dy: number;
  hidden?: true;
}

export function registerChip(c: ChipBox): void {
  if (same(chips.get(c.key), c)) return;
  chips.set(c.key, c);
  scheduleNotify();
}

export function forgetChip(key: string): void {
  if (!chips.delete(key)) return;
  scheduleNotify();
}

// A link that moved may now run where another's chip is, whether or not it
// has chips of its own. The paths settle first: with chips about to settle
// too, the one pass is theirs.
subscribePaths(() => {
  if (timer || chips.size === 0) return;
  version += 1;
  for (const l of listeners) l();
});

/** The lines drawn, as the pass takes them. */
function* lines(): Iterable<ChipLine> {
  for (const [id, path] of allPaths()) yield { id, path };
}

export function chipVersion(): number {
  return version;
}

/** Whether chips have moved since the links were last told where they go. */
export function chipsPending(): boolean {
  return timer !== null;
}

export function subscribeChips(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** How far a chip is pushed to clear the others, as of the last settled
 *  register. An offset rather than a place, so a chip whose device is
 *  being dragged follows it at once instead of waiting for the register to
 *  settle; the offset itself catches up when it does. */
export function chipPush(key: string): Pushed {
  settle();
  return pushed.get(key) ?? NONE;
}

/** How many links are drawn without their port labels for want of room, as
 *  of the last settled register. */
export function crowdedLinks(): number {
  settle();
  return crowded;
}

/** Works out the pushes of the register as it has settled, once. */
function settle(): void {
  if (pushedAt !== version) {
    pushed = new Map();
    const without = new Set<string>();
    for (const [k, at] of pushChips([...chips.values()], labels.length ? [...obstacles, ...labels] : obstacles, lines())) {
      const c = chips.get(k)!;
      if (at.hidden) {
        pushed.set(k, { dx: at.x - c.x, dy: at.y - c.y, hidden: true });
        without.add(c.link ?? k);
      }
      else if (at.x !== c.x || at.y !== c.y) pushed.set(k, { dx: at.x - c.x, dy: at.y - c.y });
    }
    crowded = without.size;
    pushedAt = version;
  }
}

const NONE: Pushed = { dx: 0, dy: 0 };

/** Both of a link's chip offsets as one string — something a link can
 *  subscribe to and hear about only when its own chips are pushed somewhere
 *  new. */
export function chipPushKey(edgeId: string): string {
  const s = chipPush(`${edgeId}:s`);
  const t = chipPush(`${edgeId}:t`);
  return s === NONE && t === NONE ? '' : `${s.dx},${s.dy},${s.hidden ?? ''};${t.dx},${t.dy},${t.hidden ?? ''}`;
}

/** Test seam: the register is module state. */
export function resetChips(): void {
  chips.clear();
  obstacles = [];
  labels = [];
  pushed = new Map();
  pushedAt = -1;
  crowded = 0;
  if (timer) clearTimeout(timer);
  timer = null;
  version = 0;
}
